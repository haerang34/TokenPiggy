use super::api::{self, ApiClient, ApiResult};
use crate::model::{CostBucket, ProviderId, UsageEvent};
use crate::provider::{PollResult, Provider, API_INTERVAL};
use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, SecondsFormat, Utc};
use serde::Deserialize;
use std::time::Duration;

const USAGE: &str = "/v1/organizations/usage_report/messages";
const COST: &str = "/v1/organizations/cost_report";
const ID: ProviderId = ProviderId::AnthropicApi;

pub struct AnthropicApi {
    api: ApiClient,
}

impl AnthropicApi {
    pub fn new() -> Self {
        Self {
            api: ApiClient::new(api::ANTHROPIC),
        }
    }

    async fn fetch(
        &self,
        since: DateTime<Utc>,
        now: DateTime<Utc>,
        key: &str,
    ) -> ApiResult<PollResult> {
        let key = api::sensitive_header(key)?;
        let usage_start = format_date(self.api.usage_start(since));
        let cost_start = format_date(self.api.cost_start(since));
        let end = format_date(now);
        let request = self
            .api
            .get(USAGE)?
            .header("x-api-key", key.clone())
            .header("anthropic-version", "2023-06-01")
            .query(&[
                ("starting_at", usage_start.as_str()),
                ("ending_at", end.as_str()),
                ("bucket_width", "1h"),
                ("group_by[]", "model"),
                ("limit", "168"),
            ]);
        let usage: Vec<Bucket<Usage>> = api::paginate(request).await?;

        let request = self
            .api
            .get(COST)?
            .header("x-api-key", key)
            .header("anthropic-version", "2023-06-01")
            .query(&[
                ("starting_at", cost_start.as_str()),
                ("ending_at", end.as_str()),
                ("bucket_width", "1d"),
            ]);
        let costs: Vec<Bucket<Cost>> = api::paginate(request).await?;

        Ok(PollResult {
            events: api::merge_events(usage.into_iter().flat_map(|bucket| {
                let ts = bucket.starting_at;
                bucket
                    .results
                    .into_iter()
                    .map(move |result| result.event(ts))
            })),
            api_cost_usd: Some(api::merge_costs(costs.into_iter().flat_map(|bucket| {
                let ts = bucket.starting_at;
                bucket
                    .results
                    .into_iter()
                    .filter_map(move |result| result.bucket(ts))
            }))),
            ..PollResult::default()
        })
    }

    async fn poll_with_key(&mut self, since: DateTime<Utc>, key: &str) -> ApiResult<PollResult> {
        self.api.ready()?;
        let now = Utc::now();
        let result = self.fetch(since, now, key).await;
        self.api.record(&result);
        if result.is_ok() {
            self.api.last_success = Some(now);
        }
        result
    }
}

impl Default for AnthropicApi {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Provider for AnthropicApi {
    fn id(&self) -> ProviderId {
        ID
    }

    fn min_interval(&self) -> Duration {
        API_INTERVAL
    }

    async fn poll(&mut self, since: DateTime<Utc>) -> Result<PollResult> {
        self.api.ready()?;
        let key = api::admin_key(ID).await?;
        Ok(self.poll_with_key(since, &key).await?)
    }
}

fn format_date(date: DateTime<Utc>) -> String {
    date.to_rfc3339_opts(SecondsFormat::Secs, true)
}

#[derive(Deserialize)]
struct Bucket<T> {
    starting_at: DateTime<Utc>,
    results: Vec<T>,
}

#[derive(Deserialize)]
struct Usage {
    model: Option<String>,
    uncached_input_tokens: u64,
    cache_read_input_tokens: Option<u64>,
    cache_creation: Option<CacheCreation>,
    output_tokens: u64,
}

#[derive(Deserialize)]
struct CacheCreation {
    ephemeral_5m_input_tokens: Option<u64>,
    ephemeral_1h_input_tokens: Option<u64>,
}

impl Usage {
    fn event(self, ts: DateTime<Utc>) -> UsageEvent {
        let cache_write = self.cache_creation.map_or(0, |cache| {
            cache
                .ephemeral_5m_input_tokens
                .unwrap_or_default()
                .saturating_add(cache.ephemeral_1h_input_tokens.unwrap_or_default())
        });
        UsageEvent {
            ts,
            provider: ID,
            model: self.model.unwrap_or_else(|| "unknown".to_owned()),
            input: self.uncached_input_tokens,
            output: self.output_tokens,
            cache_read: self.cache_read_input_tokens.unwrap_or_default(),
            cache_write,
            reasoning_output: 0,
            cost_usd: None,
        }
    }
}

#[derive(Deserialize)]
struct Cost {
    amount: String,
}

impl Cost {
    fn bucket(self, ts: DateTime<Utc>) -> Option<CostBucket> {
        let usd = self.amount.parse::<f64>().ok()? / 100.0;
        usd.is_finite().then_some(CostBucket { ts, usd })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::provider::PollError;
    use serde_json::json;
    use wiremock::matchers::{header, method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn paginates_usage_and_costs_and_merges_duplicate_model_rows() {
        let server = MockServer::start().await;
        let since = DateTime::parse_from_rfc3339("2026-12-01T00:08:29Z")
            .unwrap()
            .with_timezone(&Utc);
        let usage_query = || {
            Mock::given(method("GET"))
                .and(path(USAGE))
                .and(header("x-api-key", "test-key"))
                .and(header("anthropic-version", "2023-06-01"))
                .and(query_param("starting_at", "2026-12-01T00:00:00Z"))
                .and(query_param("group_by[]", "model"))
                .and(query_param("bucket_width", "1h"))
        };
        usage_query()
            .and(query_param_is_missing("page"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{
                    "starting_at": "2026-12-01T01:00:00Z",
                    "results": [
                        {"model": "claude-test", "uncached_input_tokens": 3,
                         "cache_read_input_tokens": 7, "cache_creation": {
                            "ephemeral_5m_input_tokens": 2, "ephemeral_1h_input_tokens": 3
                         }, "output_tokens": 5},
                        {"model": "claude-test", "uncached_input_tokens": 4, "output_tokens": 8}
                    ]
                }],
                "has_more": true, "next_page": "usage-a+/="
            })))
            .expect(1)
            .mount(&server)
            .await;
        usage_query()
            .and(query_param("page", "usage-a+/="))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{
                    "starting_at": "2026-12-01T02:00:00Z",
                    "results": [{"model": null, "uncached_input_tokens": 1, "output_tokens": 2}]
                }],
                "has_more": false, "next_page": null
            })))
            .expect(1)
            .mount(&server)
            .await;

        let cost_query = || {
            Mock::given(method("GET"))
                .and(path(COST))
                .and(header("x-api-key", "test-key"))
                .and(query_param("starting_at", "2026-12-01T00:00:00Z"))
                .and(query_param("bucket_width", "1d"))
        };
        cost_query()
            .and(query_param_is_missing("page"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{
                    "starting_at": "2026-12-01T00:00:00Z",
                    "results": [{"amount": "123.75"}, {"amount": "76.25"}]
                }],
                "has_more": true, "next_page": "cost-a"
            })))
            .expect(1)
            .mount(&server)
            .await;
        cost_query()
            .and(query_param("page", "cost-a"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{
                    "starting_at": "2026-12-02T00:00:00Z",
                    "results": [{"amount": "100.125"}]
                }],
                "has_more": false, "next_page": null
            })))
            .expect(1)
            .mount(&server)
            .await;

        let mut provider = AnthropicApi {
            api: ApiClient::new(&server.uri()),
        };
        let result = provider.poll_with_key(since, "test-key").await.unwrap();
        assert_eq!(result.events.len(), 2);
        let event = &result.events[0];
        assert_eq!(event.provider, ID);
        assert_eq!(event.model, "claude-test");
        assert_eq!(
            (
                event.input,
                event.output,
                event.cache_read,
                event.cache_write
            ),
            (7, 13, 7, 5)
        );
        assert_eq!(result.events[1].model, "unknown");
        let costs = result.api_cost_usd.unwrap();
        assert_eq!(costs.len(), 2);
        assert_eq!(costs[0].usd, 2.0);
        assert!((costs[1].usd - 1.00125).abs() < 1e-12);
        assert!(provider.api.last_success.is_some());
    }

    #[tokio::test]
    async fn redacts_unauthorized_response() {
        let server = MockServer::start().await;
        Mock::given(path(USAGE))
            .respond_with(ResponseTemplate::new(401).set_body_string("private-response"))
            .expect(1)
            .mount(&server)
            .await;
        let mut provider = AnthropicApi {
            api: ApiClient::new(&server.uri()),
        };
        let error = provider
            .poll_with_key(Utc::now(), "test-key")
            .await
            .unwrap_err();
        assert!(matches!(error, PollError::Authentication));
        assert_eq!(error.to_string(), "authentication failed");
    }

    #[tokio::test]
    async fn rate_limit_prevents_a_second_http_request() {
        let server = MockServer::start().await;
        Mock::given(path(USAGE))
            .respond_with(ResponseTemplate::new(429))
            .expect(1)
            .mount(&server)
            .await;
        let mut provider = AnthropicApi {
            api: ApiClient::new(&server.uri()),
        };
        for _ in 0..2 {
            let error = provider
                .poll_with_key(Utc::now(), "test-key")
                .await
                .unwrap_err();
            assert!(matches!(error, PollError::RateLimited));
        }
        assert!(provider.api.last_success.is_none());
    }
}
