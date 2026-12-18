use super::api::{self, ApiClient, ApiResult};
use crate::model::{CostBucket, ProviderId, UsageEvent};
use crate::provider::{PollError, PollResult, Provider, API_INTERVAL};
use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::time::Duration;

const USAGE: &str = "/v1/organization/usage/completions";
const COST: &str = "/v1/organization/costs";
const ID: ProviderId = ProviderId::OpenAiApi;

pub struct OpenAiApi {
    api: ApiClient,
}

impl OpenAiApi {
    pub fn new() -> Self {
        Self {
            api: ApiClient::new(api::OPENAI),
        }
    }

    async fn fetch(
        &self,
        since: DateTime<Utc>,
        now: DateTime<Utc>,
        key: &str,
    ) -> ApiResult<PollResult> {
        let usage_start = self.api.usage_start(since).timestamp().to_string();
        let cost_start = self.api.cost_start(since).timestamp().to_string();
        let end = now.timestamp().to_string();
        let request = api::bearer(self.api.get(USAGE)?, key)?.query(&[
            ("start_time", usage_start.as_str()),
            ("end_time", end.as_str()),
            ("bucket_width", "1h"),
            ("group_by", "model"),
            ("limit", "168"),
        ]);
        let usage: Vec<Bucket<Usage>> = api::paginate(request).await?;

        let request = api::bearer(self.api.get(COST)?, key)?.query(&[
            ("start_time", cost_start.as_str()),
            ("end_time", end.as_str()),
            ("bucket_width", "1d"),
            ("limit", "31"),
        ]);
        let costs: Vec<Bucket<Cost>> = api::paginate(request).await?;

        let events = usage
            .into_iter()
            .map(|bucket| {
                let ts = bucket.start()?;
                Ok(bucket
                    .results
                    .into_iter()
                    .map(move |result| result.event(ts)))
            })
            .collect::<ApiResult<Vec<_>>>()?;
        let costs = costs
            .into_iter()
            .map(|bucket| {
                let ts = bucket.start()?;
                Ok(bucket
                    .results
                    .into_iter()
                    .filter_map(move |result| result.bucket(ts)))
            })
            .collect::<ApiResult<Vec<_>>>()?;

        Ok(PollResult {
            events: api::merge_events(events.into_iter().flatten()),
            api_cost_usd: Some(api::merge_costs(costs.into_iter().flatten())),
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

impl Default for OpenAiApi {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Provider for OpenAiApi {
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

#[derive(Deserialize)]
struct Bucket<T> {
    start_time: i64,
    results: Vec<T>,
}

impl<T> Bucket<T> {
    fn start(&self) -> ApiResult<DateTime<Utc>> {
        DateTime::from_timestamp(self.start_time, 0).ok_or(PollError::InvalidResponse)
    }
}

#[derive(Deserialize)]
struct Usage {
    model: Option<String>,
    input_tokens: u64,
    input_cached_tokens: Option<u64>,
    input_cache_write_tokens: Option<u64>,
    input_uncached_tokens: Option<u64>,
    output_tokens: u64,
}

impl Usage {
    fn event(self, ts: DateTime<Utc>) -> UsageEvent {
        let cache_read = self.input_cached_tokens.unwrap_or_default();
        let cache_write = self.input_cache_write_tokens.unwrap_or_default();
        UsageEvent {
            ts,
            provider: ID,
            model: self.model.unwrap_or_else(|| "unknown".to_owned()),
            input: self.input_uncached_tokens.unwrap_or_else(|| {
                self.input_tokens
                    .saturating_sub(cache_read)
                    .saturating_sub(cache_write)
            }),
            output: self.output_tokens,
            cache_read,
            cache_write,
            reasoning_output: 0,
            cost_usd: None,
        }
    }
}

#[derive(Deserialize)]
struct Cost {
    amount: Option<Amount>,
}

#[derive(Deserialize)]
struct Amount {
    currency: Option<String>,
    value: Option<f64>,
}

impl Cost {
    fn bucket(self, ts: DateTime<Utc>) -> Option<CostBucket> {
        let amount = self.amount?;
        if amount
            .currency
            .is_some_and(|currency| !currency.eq_ignore_ascii_case("usd"))
        {
            return None;
        }
        let usd = amount.value?;
        usd.is_finite().then_some(CostBucket { ts, usd })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{bearer_token, method, path, query_param, query_param_is_missing};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[tokio::test]
    async fn consumes_pages_and_separates_cached_input_from_total_input() {
        let server = MockServer::start().await;
        let since = DateTime::from_timestamp(1_764_547_300, 0).unwrap();
        let usage_query = || {
            Mock::given(method("GET"))
                .and(path(USAGE))
                .and(bearer_token("test-key"))
                .and(query_param("start_time", "1764547200"))
                .and(query_param("bucket_width", "1h"))
                .and(query_param("group_by", "model"))
        };
        usage_query()
            .and(query_param_is_missing("page"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{
                    "start_time": 1_764_550_800,
                    "results": [{"model": "gpt-test", "input_tokens": 11,
                                 "input_cached_tokens": 6, "output_tokens": 9}]
                }],
                "has_more": true, "next_page": "next+/="
            })))
            .expect(1)
            .mount(&server)
            .await;
        usage_query()
            .and(query_param("page", "next+/="))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{
                    "start_time": 1_764_554_400,
                    "results": [{"model": "gpt-test", "input_tokens": 11,
                                 "input_cached_tokens": 2, "input_cache_write_tokens": 3,
                                 "input_uncached_tokens": 6, "output_tokens": 9}]
                }],
                "has_more": false
            })))
            .expect(1)
            .mount(&server)
            .await;
        Mock::given(method("GET"))
            .and(path(COST))
            .and(bearer_token("test-key"))
            .and(query_param("start_time", "1764547200"))
            .and(query_param("bucket_width", "1d"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "data": [{
                    "start_time": 1_764_547_200,
                    "results": [{"amount": {"value": 1.75, "currency": "usd"}},
                                {"amount": {"value": 0.25}},
                                {"amount": {"value": 10.0, "currency": "eur"}}]
                }],
                "has_more": false
            })))
            .expect(1)
            .mount(&server)
            .await;

        let mut provider = OpenAiApi {
            api: ApiClient::new(&server.uri()),
        };
        let result = provider.poll_with_key(since, "test-key").await.unwrap();
        assert_eq!(result.events.len(), 2);
        let first = &result.events[0];
        let second = &result.events[1];
        assert_eq!(first.provider, ID);
        assert_eq!(
            (
                first.input,
                first.output,
                first.cache_read,
                first.cache_write
            ),
            (5, 9, 6, 0)
        );
        assert_eq!(
            (
                second.input,
                second.output,
                second.cache_read,
                second.cache_write
            ),
            (6, 9, 2, 3)
        );
        assert_eq!(result.api_cost_usd.unwrap()[0].usd, 2.0);
    }

    #[tokio::test]
    async fn server_error_prevents_a_second_http_request() {
        let server = MockServer::start().await;
        Mock::given(path(USAGE))
            .respond_with(ResponseTemplate::new(503))
            .expect(1)
            .mount(&server)
            .await;
        let mut provider = OpenAiApi {
            api: ApiClient::new(&server.uri()),
        };
        for _ in 0..2 {
            let error = provider
                .poll_with_key(Utc::now(), "test-key")
                .await
                .unwrap_err();
            assert!(matches!(error, PollError::Unavailable));
        }
        assert!(provider.api.last_success.is_none());
    }
}
