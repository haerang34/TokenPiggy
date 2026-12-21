use super::api::{self, ApiClient, ApiResult};
use crate::model::{ProviderId, RateLimit};
use crate::provider::{PollError, PollResult, Provider, API_INTERVAL};
use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::Deserialize;
use std::time::Duration;

const USAGE: &str = "/api/oauth/usage";

pub struct ClaudePlan {
    api: ApiClient,
}

impl ClaudePlan {
    pub fn new() -> Self {
        Self {
            api: ApiClient::new(api::ANTHROPIC),
        }
    }

    async fn fetch(&self, token: &str) -> ApiResult<PollResult> {
        let request =
            api::bearer(self.api.get(USAGE)?, token)?.header("anthropic-beta", "oauth-2025-04-20");
        let usage: Usage = api::json(request).await?;
        let limits = [
            usage.five_hour.map(|window| window.limit("5h", 300)),
            usage.seven_day.map(|window| window.limit("weekly", 10_080)),
        ]
        .into_iter()
        .flatten()
        .collect();
        Ok(PollResult {
            limits,
            ..PollResult::default()
        })
    }
}

impl Default for ClaudePlan {
    fn default() -> Self {
        Self::new()
    }
}

#[async_trait]
impl Provider for ClaudePlan {
    fn id(&self) -> ProviderId {
        ProviderId::ClaudePlan
    }

    fn min_interval(&self) -> Duration {
        API_INTERVAL
    }

    async fn poll(&mut self, _since: DateTime<Utc>) -> Result<PollResult> {
        self.api.ready()?;
        let token = tokio::task::spawn_blocking(load_token)
            .await
            .ok()
            .flatten()
            .ok_or(PollError::MissingCredentials)?;
        // Only Claude Code refreshes this token, so skip the request once it has expired.
        if token.expired(Utc::now()) {
            return Err(PollError::Authentication.into());
        }
        let result = self.fetch(&token.access_token).await;
        self.api.record(&result);
        Ok(result?)
    }
}

#[derive(Deserialize)]
struct Usage {
    five_hour: Option<Window>,
    seven_day: Option<Window>,
}

#[derive(Deserialize)]
struct Window {
    utilization: f64,
    resets_at: Option<DateTime<Utc>>,
}

impl Window {
    fn limit(self, label: &str, window_minutes: u32) -> RateLimit {
        RateLimit {
            label: label.to_owned(),
            used_percent: self.utilization,
            window_minutes,
            resets_at: self.resets_at,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Credentials {
    claude_ai_oauth: OAuth,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct OAuth {
    access_token: String,
    /// Unix time in milliseconds.
    expires_at: Option<i64>,
}

impl OAuth {
    fn expired(&self, now: DateTime<Utc>) -> bool {
        self.expires_at
            .is_some_and(|expires_at| expires_at <= now.timestamp_millis())
    }
}

fn parse_token(bytes: &[u8]) -> Option<OAuth> {
    let credentials: Credentials = serde_json::from_slice(bytes).ok()?;
    let token = credentials.claude_ai_oauth;
    (!token.access_token.is_empty()).then_some(token)
}

#[cfg(target_os = "macos")]
fn load_token() -> Option<OAuth> {
    use std::process::{Command, Stdio};

    // The service name is stable across account names. Capture the password
    // privately through a pipe, without forwarding the process output.
    let output = Command::new("/usr/bin/security")
        .args([
            "find-generic-password",
            "-s",
            "Claude Code-credentials",
            "-w",
        ])
        .stdin(Stdio::null())
        .stderr(Stdio::null())
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| parse_token(&output.stdout))
        .flatten()
}

#[cfg(not(target_os = "macos"))]
fn load_token() -> Option<OAuth> {
    let path = dirs::home_dir()?.join(".claude").join(".credentials.json");
    parse_token(&std::fs::read(path).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use wiremock::matchers::{bearer_token, header, method, path};
    use wiremock::{Mock, MockServer, ResponseTemplate};

    #[test]
    fn extracts_only_the_access_token_from_credentials() {
        let token =
            parse_token(br#"{"claudeAiOauth":{"accessToken":"test","refreshToken":"unused"}}"#)
                .unwrap();
        assert_eq!(token.access_token, "test");
        assert!(!token.expired(Utc::now()));
        assert!(parse_token(br#"{"claudeAiOauth":{"accessToken":""}}"#).is_none());
        assert!(parse_token(br#"{"claudeAiOauth":null}"#).is_none());
    }

    #[test]
    fn expiry_is_read_in_milliseconds() {
        let token =
            parse_token(br#"{"claudeAiOauth":{"accessToken":"test","expiresAt":1766000000000}}"#)
                .unwrap();
        let at = |seconds| DateTime::from_timestamp(seconds, 0).unwrap();
        assert!(!token.expired(at(1_765_999_999)));
        assert!(token.expired(at(1_766_000_000)));
    }

    #[tokio::test]
    async fn reports_why_the_usage_request_failed() {
        for (status, expected) in [
            (401, "authentication failed"),
            (429, "rate limited"),
            (503, "service unavailable"),
        ] {
            let server = MockServer::start().await;
            Mock::given(path(USAGE))
                .respond_with(ResponseTemplate::new(status))
                .mount(&server)
                .await;
            let provider = ClaudePlan {
                api: ApiClient::new(&server.uri()),
            };
            let error = provider.fetch("test-token").await.unwrap_err();
            assert_eq!(error.to_string(), expected);
        }
    }

    #[tokio::test]
    async fn decodes_five_hour_and_seven_day_windows() {
        let server = MockServer::start().await;
        Mock::given(method("GET"))
            .and(path(USAGE))
            .and(bearer_token("test-token"))
            .and(header("anthropic-beta", "oauth-2025-04-20"))
            .respond_with(ResponseTemplate::new(200).set_body_json(json!({
                "five_hour": {"utilization": 34.5, "resets_at": "2026-12-18T09:30:00Z"},
                "seven_day": {"utilization": 12.0, "resets_at": null}
            })))
            .expect(1)
            .mount(&server)
            .await;
        let provider = ClaudePlan {
            api: ApiClient::new(&server.uri()),
        };
        let result = provider.fetch("test-token").await.unwrap();
        assert_eq!(result.limits.len(), 2);
        assert_eq!(result.limits[0].window_minutes, 300);
        assert_eq!(result.limits[0].used_percent, 34.5);
        assert_eq!(
            result.limits[0].resets_at.unwrap().to_rfc3339(),
            "2026-12-18T09:30:00+00:00"
        );
        assert_eq!(result.limits[1].window_minutes, 10_080);
        assert_eq!(result.limits[1].used_percent, 12.0);
        assert_eq!(result.limits[1].resets_at, None);
        assert!(result.events.is_empty());
    }
}
