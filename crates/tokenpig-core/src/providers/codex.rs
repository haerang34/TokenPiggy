use super::local::{fingerprint, paths, LocalState};
use crate::model::{ProviderId, RateLimit, UsageEvent};
use crate::provider::{PollResult, Provider, LOCAL_INTERVAL};
use crate::tail::Tail;
use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct Codex {
    sessions: PathBuf,
    state: LocalState<State>,
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    tail: Tail,
    streams: HashMap<PathBuf, StreamState>,
    latest_limits: Option<LimitSnapshot>,
}

#[derive(Default, Serialize, Deserialize)]
struct StreamState {
    model: Option<String>,
    totals: HashMap<u64, DateTime<Utc>>,
    seen: HashMap<u64, DateTime<Utc>>,
}

#[derive(Serialize, Deserialize)]
struct LimitSnapshot {
    ts: DateTime<Utc>,
    limits: Vec<RateLimit>,
    plan_type: Option<String>,
}

impl Codex {
    pub fn new(sessions: PathBuf) -> Self {
        Self {
            sessions,
            state: LocalState::default(),
        }
    }

    pub fn from_environment(home: &Path) -> Self {
        let root = std::env::var_os("CODEX_HOME")
            .filter(|path| !path.is_empty())
            .map_or_else(|| home.join(".codex"), PathBuf::from);
        Self::new(root.join("sessions"))
    }
}

#[async_trait]
impl Provider for Codex {
    fn id(&self) -> ProviderId {
        ProviderId::Codex
    }

    fn min_interval(&self) -> Duration {
        LOCAL_INTERVAL
    }

    async fn poll(&mut self, since: DateTime<Utc>) -> Result<PollResult> {
        let sessions = self.sessions.clone();
        self.state
            .poll(move |state| state.scan(&sessions, since))
            .await
    }

    fn checkpoint(&self) -> Option<Value> {
        self.state.checkpoint()
    }

    fn restore_checkpoint(&mut self, value: Value) -> Result<()> {
        self.state.restore(value)
    }
}

impl State {
    fn scan(&mut self, sessions: &Path, since: DateTime<Utc>) -> PollResult {
        self.tail.prune(since);
        self.streams.retain(|path, stream| {
            stream.totals.retain(|_, ts| *ts >= since);
            stream.seen.retain(|_, ts| *ts >= since);
            self.tail.contains(path)
        });
        if self
            .latest_limits
            .as_ref()
            .is_some_and(|limits| limits.ts < since)
        {
            self.latest_limits = None;
        }

        let mut result = PollResult::default();
        for path in paths(
            sessions,
            "[0-9][0-9][0-9][0-9]/[0-9][0-9]/[0-9][0-9]/rollout-*.jsonl",
        ) {
            let stream = self.streams.entry(path.clone()).or_default();
            let read = self.tail.read_with_reset(&path, since, |reset, line| {
                if reset {
                    stream.model = None;
                    stream.totals.clear();
                }
                stream.read_line(line, since, &mut self.latest_limits, &mut result.events);
            });
            if let Err(error) = read {
                tracing::warn!(kind = ?error.kind(), "Codex session could not be read");
            }
            if !self.tail.contains(&path) {
                self.streams.remove(&path);
            }
        }
        if let Some(snapshot) = &self.latest_limits {
            result.limits = snapshot.limits.clone();
            result.plan_type = snapshot.plan_type.clone();
        }
        result
    }
}

impl StreamState {
    fn read_line(
        &mut self,
        line: &[u8],
        since: DateTime<Utc>,
        latest_limits: &mut Option<LimitSnapshot>,
        events: &mut Vec<UsageEvent>,
    ) {
        let Ok(row) = serde_json::from_slice::<Row<'_>>(line) else {
            return;
        };
        let payload = row.payload;
        if row.kind == "turn_context" {
            if let Some(model) = payload.model {
                self.model = Some(model);
            }
            return;
        }
        if row.kind != "event_msg" || payload.kind != Some("token_count") {
            return;
        }

        if let (Some(ts), Some(limits)) = (row.timestamp, payload.rate_limits) {
            if ts >= since && latest_limits.as_ref().is_none_or(|latest| ts >= latest.ts) {
                *latest_limits = Some(limits.into_snapshot(ts));
            }
        }

        let Some(info) = payload.info else {
            return;
        };
        let (Some(ts), Some(usage)) = (
            row.timestamp.filter(|ts| *ts >= since),
            info.last_token_usage,
        ) else {
            return;
        };
        if let Some(total) = info.total_token_usage.and_then(|usage| usage.total_tokens) {
            let std::collections::hash_map::Entry::Vacant(entry) = self.totals.entry(total) else {
                return;
            };
            entry.insert(ts);
        }
        let key = fingerprint(line);
        let std::collections::hash_map::Entry::Vacant(entry) = self.seen.entry(key) else {
            return;
        };
        entry.insert(ts);
        events.push(UsageEvent {
            ts,
            provider: ProviderId::Codex,
            model: self.model.as_deref().unwrap_or("unknown").into(),
            input: usage
                .input_tokens
                .unwrap_or_default()
                .saturating_sub(usage.cached_input_tokens.unwrap_or_default()),
            output: usage.output_tokens.unwrap_or_default(),
            cache_read: usage.cached_input_tokens.unwrap_or_default(),
            cache_write: usage.cache_write_input_tokens.unwrap_or_default(),
            reasoning_output: usage.reasoning_output_tokens.unwrap_or_default(),
            cost_usd: None,
        });
    }
}

#[derive(Deserialize)]
struct Row<'a> {
    #[serde(rename = "type", borrow)]
    kind: &'a str,
    timestamp: Option<DateTime<Utc>>,
    #[serde(borrow)]
    payload: Payload<'a>,
}

#[derive(Deserialize)]
struct Payload<'a> {
    #[serde(rename = "type")]
    kind: Option<&'a str>,
    model: Option<String>,
    info: Option<TokenInfo>,
    rate_limits: Option<Limits>,
}

#[derive(Deserialize)]
struct TokenInfo {
    last_token_usage: Option<TokenUsage>,
    total_token_usage: Option<TokenTotal>,
}

#[derive(Deserialize)]
struct TokenTotal {
    total_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct TokenUsage {
    input_tokens: Option<u64>,
    cached_input_tokens: Option<u64>,
    cache_write_input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    reasoning_output_tokens: Option<u64>,
}

#[derive(Deserialize)]
struct Limits {
    primary: Option<Limit>,
    secondary: Option<Limit>,
    plan_type: Option<String>,
}

impl Limits {
    fn into_snapshot(self, ts: DateTime<Utc>) -> LimitSnapshot {
        LimitSnapshot {
            ts,
            limits: [
                self.primary.and_then(|limit| limit.into_rate_limit(300)),
                self.secondary
                    .and_then(|limit| limit.into_rate_limit(10_080)),
            ]
            .into_iter()
            .flatten()
            .collect(),
            plan_type: self.plan_type,
        }
    }
}

#[derive(Deserialize)]
struct Limit {
    used_percent: Option<f64>,
    window_minutes: Option<u32>,
    resets_at: Option<i64>,
}

impl Limit {
    fn into_rate_limit(self, default_window: u32) -> Option<RateLimit> {
        let window_minutes = self.window_minutes.unwrap_or(default_window);
        let label = match window_minutes {
            300 => "5h".into(),
            10_080 => "weekly".into(),
            minutes => format!("{minutes}m"),
        };
        Some(RateLimit {
            label,
            used_percent: self.used_percent?,
            window_minutes,
            resets_at: self
                .resets_at
                .and_then(|timestamp| DateTime::from_timestamp(timestamp, 0)),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_dir;
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    const FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/codex.jsonl");

    #[tokio::test]
    async fn reads_delta_usage_latest_limits_and_resumes_context() -> Result<()> {
        let directory = test_dir();
        let sessions = directory.path().join("sessions[1]");
        let day = sessions.join("2026/12/01");
        fs::create_dir_all(&day)?;
        let path = day.join("rollout-1.jsonl");
        fs::write(&path, FIXTURE)?;

        let since = "2026-11-29T00:00:00Z".parse()?;
        let mut provider = Codex::new(sessions.clone());
        let result = provider.poll(since).await?;
        assert_eq!(result.events.len(), 2);
        assert_eq!(result.events[0].model, "gpt-5.4");
        assert_eq!(result.events[1].model, "gpt-5.5");
        let event = &result.events[0];
        assert_eq!(
            (
                event.input,
                event.output,
                event.cache_read,
                event.cache_write,
                event.reasoning_output
            ),
            (50, 30, 100, 10, 20)
        );
        assert_eq!(result.limits[0].used_percent, 12.0);
        assert_eq!(result.limits[0].window_minutes, 300);
        assert_eq!(result.limits[1].window_minutes, 10_080);
        assert_eq!(
            result.limits[1].resets_at.unwrap().timestamp(),
            1_797_509_594
        );
        assert_eq!(result.plan_type.as_deref(), Some("plus"));

        let mut restored = Codex::new(sessions);
        let checkpoint = provider.checkpoint().expect("serializable checkpoint");
        assert!(!checkpoint.to_string().contains("fixture private content"));
        restored.restore_checkpoint(checkpoint)?;
        let mut log = OpenOptions::new().append(true).open(&path)?;
        writeln!(log, "{}", token_line(220, 9))?;
        writeln!(log, "{}", token_line(180, 5))?;
        let result = restored.poll(since).await?;
        assert!(result.events.is_empty());
        assert_eq!(result.limits[0].used_percent, 12.0);

        let partial = token_line(229, 9);
        log.write_all(partial.as_bytes())?;
        assert!(restored.poll(since).await?.events.is_empty());
        writeln!(log)?;
        let result = restored.poll(since).await?;
        assert_eq!(result.events.len(), 1);
        assert_eq!(result.events[0].model, "gpt-5.5");
        assert_eq!(result.events[0].output, 9);

        drop(log);
        fs::write(path, format!("{}\n", token_line(6, 6)))?;
        let result = restored.poll(since).await?;
        assert_eq!(result.events.len(), 1);
        assert_eq!(result.events[0].model, "unknown");
        Ok(())
    }

    fn token_line(total: u64, output: u64) -> String {
        format!(
            r#"{{"timestamp":"2026-12-01T01:00:08Z","type":"event_msg","payload":{{"type":"token_count","info":{{"last_token_usage":{{"output_tokens":{output}}},"total_token_usage":{{"total_tokens":{total}}}}}}}}}"#
        )
    }
}
