use crate::model::{CostBucket, CostBuckets, ProviderId, UsageEvent};
use crate::provider::{PollError, API_INTERVAL};
use chrono::{DateTime, TimeDelta, Utc};
use reqwest::header::{HeaderValue, AUTHORIZATION};
use reqwest::{Client, RequestBuilder, StatusCode};
use serde::de::DeserializeOwned;
use serde::Deserialize;
use std::collections::{BTreeMap, HashSet};
use std::time::{Duration, Instant};

pub(super) type ApiResult<T> = Result<T, PollError>;
pub(super) const ANTHROPIC: &str = "https://api.anthropic.com";
pub(super) const OPENAI: &str = "https://api.openai.com";
const MAX_BACKOFF: Duration = Duration::from_secs(30 * 60);

pub(super) struct ApiClient {
    base: String,
    client: Option<Client>,
    retry: Option<Retry>,
    pub last_success: Option<DateTime<Utc>>,
}

#[derive(Clone, Copy)]
struct Retry {
    at: Instant,
    delay: Duration,
    reason: PollError,
}

impl ApiClient {
    pub fn new(base: &str) -> Self {
        Self {
            base: base.to_owned(),
            client: Client::builder()
                .timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .ok(),
            retry: None,
            last_success: None,
        }
    }

    pub fn get(&self, path: &str) -> ApiResult<RequestBuilder> {
        Ok(self
            .client
            .as_ref()
            .ok_or(PollError::Unavailable)?
            .get(format!("{}{path}", self.base)))
    }

    pub fn ready(&self) -> ApiResult<()> {
        if let Some(retry) = self.retry.filter(|retry| Instant::now() < retry.at) {
            return Err(retry.reason);
        }
        Ok(())
    }

    pub fn record<T>(&mut self, result: &ApiResult<T>) {
        self.record_at(result, Instant::now());
    }

    fn record_at<T>(&mut self, result: &ApiResult<T>, now: Instant) {
        match result {
            Err(reason @ (PollError::RateLimited | PollError::Unavailable)) => {
                let delay = self
                    .retry
                    .map_or(API_INTERVAL, |retry| (retry.delay * 2).min(MAX_BACKOFF));
                self.retry = Some(Retry {
                    at: now + delay,
                    delay,
                    reason: *reason,
                });
            }
            _ => self.retry = None,
        }
    }

    pub fn usage_start(&self, since: DateTime<Utc>) -> DateTime<Utc> {
        self.window(since, TimeDelta::hours(6), TimeDelta::hours(1))
    }

    pub fn cost_start(&self, since: DateTime<Utc>) -> DateTime<Utc> {
        self.window(since, TimeDelta::days(3), TimeDelta::days(1))
    }

    // The previous poll time also covers a gap after sleep or prolonged backoff.
    fn window(&self, since: DateTime<Utc>, overlap: TimeDelta, width: TimeDelta) -> DateTime<Utc> {
        let first = self
            .last_success
            .and_then(|time| time.checked_sub_signed(overlap))
            .map_or(since, |recent| recent.max(since));
        let width = width.num_seconds();
        DateTime::from_timestamp(first.timestamp().div_euclid(width) * width, 0).unwrap_or(first)
    }
}

pub(super) async fn admin_key(provider: ProviderId) -> ApiResult<String> {
    tokio::task::spawn_blocking(move || crate::secrets::get(provider))
        .await
        .map_err(|_| PollError::MissingCredentials)?
        .map_err(|_| PollError::MissingCredentials)?
        .filter(|key| !key.is_empty())
        .ok_or(PollError::MissingCredentials)
}

pub(super) fn sensitive_header(value: &str) -> ApiResult<HeaderValue> {
    let mut value = HeaderValue::from_str(value).map_err(|_| PollError::Authentication)?;
    value.set_sensitive(true);
    Ok(value)
}

pub(super) fn bearer(request: RequestBuilder, token: &str) -> ApiResult<RequestBuilder> {
    Ok(request.header(AUTHORIZATION, sensitive_header(&format!("Bearer {token}"))?))
}

pub(super) async fn json<T: DeserializeOwned>(request: RequestBuilder) -> ApiResult<T> {
    // Discard response bodies on errors and discard underlying HTTP and JSON errors.
    // URLs, headers and server-controlled strings can contain confidential values.
    let response = request.send().await.map_err(|_| PollError::Unavailable)?;
    match response.status() {
        StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => Err(PollError::Authentication),
        StatusCode::TOO_MANY_REQUESTS => Err(PollError::RateLimited),
        status if status.is_server_error() => Err(PollError::Unavailable),
        status if status.is_success() => response
            .json()
            .await
            .map_err(|_| PollError::InvalidResponse),
        _ => Err(PollError::InvalidResponse),
    }
}

#[derive(Deserialize)]
struct Page<T> {
    data: Vec<T>,
    has_more: bool,
    next_page: Option<String>,
}

pub(super) async fn paginate<T: DeserializeOwned>(request: RequestBuilder) -> ApiResult<Vec<T>> {
    let mut results = Vec::new();
    let mut seen = HashSet::new();
    let mut cursor: Option<String> = None;
    loop {
        let mut next_request = request.try_clone().ok_or(PollError::InvalidResponse)?;
        if let Some(cursor) = &cursor {
            next_request = next_request.query(&[("page", cursor)]);
        }
        let page: Page<T> = json(next_request).await?;
        results.extend(page.data);
        if !page.has_more {
            return Ok(results);
        }
        let next = page
            .next_page
            .filter(|value| !value.is_empty() && seen.insert(value.clone()))
            .ok_or(PollError::InvalidResponse)?;
        cursor = Some(next);
    }
}

pub(super) fn merge_events(events: impl Iterator<Item = UsageEvent>) -> Vec<UsageEvent> {
    let mut grouped = BTreeMap::new();
    for event in events {
        grouped
            .entry((event.ts, event.model.clone()))
            .and_modify(|existing: &mut UsageEvent| {
                existing.input = existing.input.saturating_add(event.input);
                existing.output = existing.output.saturating_add(event.output);
                existing.cache_read = existing.cache_read.saturating_add(event.cache_read);
                existing.cache_write = existing.cache_write.saturating_add(event.cache_write);
            })
            .or_insert(event);
    }
    grouped.into_values().collect()
}

pub(super) fn merge_costs(costs: impl Iterator<Item = CostBucket>) -> CostBuckets {
    let mut grouped = BTreeMap::new();
    for cost in costs {
        *grouped.entry(cost.ts).or_insert(0.0) += cost.usd;
    }
    grouped
        .into_iter()
        .filter(|(_, usd)| f64::is_finite(*usd))
        .map(|(ts, usd)| CostBucket { ts, usd })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn backoff_grows_to_thirty_minutes_and_resets_on_success() {
        let mut client = ApiClient::new(ANTHROPIC);
        for (index, minutes) in [5, 10, 20, 30, 30].into_iter().enumerate() {
            let now = Instant::now() + Duration::from_secs(index as u64);
            client.record_at(&Err::<(), _>(PollError::RateLimited), now);
            assert_eq!(
                client.retry.unwrap().at,
                now + Duration::from_secs(minutes * 60)
            );
        }
        client.record(&Ok(()));
        assert!(client.ready().is_ok());
        client.record(&Err::<(), _>(PollError::Unavailable));
        assert_eq!(client.retry.unwrap().delay, API_INTERVAL);
    }

    #[test]
    fn overlapping_window_has_stable_boundaries_and_covers_gaps() {
        let mut client = ApiClient::new(ANTHROPIC);
        let since = DateTime::from_timestamp(1_700_000_012, 0).unwrap();
        let hour = TimeDelta::hours(1).num_seconds();
        let day = TimeDelta::days(1).num_seconds();
        let first = client.usage_start(since);
        assert!(first <= since);
        assert_eq!(first.timestamp() % hour, 0);
        let last_success = since + TimeDelta::hours(36);
        client.last_success = Some(last_success);
        let next = client.usage_start(since);
        assert_eq!((first + TimeDelta::hours(30)), next);
        assert_eq!(client.cost_start(since).timestamp() % day, 0);
    }
}
