use super::local::{fingerprint, paths, LocalState};
use crate::model::{ProviderId, UsageEvent};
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

pub struct ClaudeCode {
    projects: Vec<PathBuf>,
    state: LocalState<State>,
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    tail: Tail,
    seen: HashMap<u64, DateTime<Utc>>,
}

impl ClaudeCode {
    pub fn new(projects: Vec<PathBuf>) -> Self {
        Self {
            projects,
            state: LocalState::default(),
        }
    }

    pub fn from_environment(home: &Path) -> Self {
        let projects: Vec<_> = std::env::var("CLAUDE_CONFIG_DIR")
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|dir| !dir.is_empty())
            .map(|dir| Path::new(dir).join("projects"))
            .collect();
        if projects.is_empty() {
            Self::new(vec![
                home.join(".claude/projects"),
                home.join(".config/claude/projects"),
            ])
        } else {
            Self::new(projects)
        }
    }
}

#[async_trait]
impl Provider for ClaudeCode {
    fn id(&self) -> ProviderId {
        ProviderId::ClaudeCode
    }

    fn min_interval(&self) -> Duration {
        LOCAL_INTERVAL
    }

    async fn poll(&mut self, since: DateTime<Utc>) -> Result<PollResult> {
        let projects = self.projects.clone();
        self.state
            .poll(move |state| state.scan(&projects, since))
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
    fn scan(&mut self, projects: &[PathBuf], since: DateTime<Utc>) -> PollResult {
        self.tail.prune(since);
        self.seen.retain(|_, ts| *ts >= since);

        let mut result = PollResult::default();
        for path in projects.iter().flat_map(|root| paths(root, "**/*.jsonl")) {
            if let Err(error) = self.tail.read(&path, since, |line| {
                if let Some((key, event)) = parse_line(line, since) {
                    if let std::collections::hash_map::Entry::Vacant(entry) = self.seen.entry(key) {
                        entry.insert(event.ts);
                        result.events.push(event);
                    }
                }
            }) {
                tracing::warn!(kind = ?error.kind(), "Claude Code log could not be read");
            }
        }
        result
    }
}

#[derive(Deserialize)]
struct Row<'a> {
    #[serde(rename = "type", borrow)]
    kind: &'a str,
    timestamp: Option<DateTime<Utc>>,
    #[serde(rename = "requestId")]
    request_id: Option<&'a str>,
    #[serde(borrow)]
    message: Option<Message<'a>>,
}

#[derive(Deserialize)]
struct Message<'a> {
    id: Option<&'a str>,
    model: Option<String>,
    usage: Option<Usage>,
}

#[derive(Deserialize)]
struct Usage {
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cache_read_input_tokens: Option<u64>,
    cache_creation_input_tokens: Option<u64>,
}

fn parse_line(line: &[u8], since: DateTime<Utc>) -> Option<(u64, UsageEvent)> {
    let row: Row<'_> = serde_json::from_slice(line).ok()?;
    if row.kind != "assistant" {
        return None;
    }
    let ts = row.timestamp.filter(|ts| *ts >= since)?;
    let message = row.message?;
    let model = message.model.filter(|model| model != "<synthetic>")?;
    let usage = message.usage?;
    let key = match (message.id, row.request_id) {
        (Some(id), Some(request)) => fingerprint(format!("{id}:{request}").as_bytes()),
        _ => fingerprint(line),
    };
    Some((
        key,
        UsageEvent {
            ts,
            provider: ProviderId::ClaudeCode,
            model,
            input: usage.input_tokens.unwrap_or_default(),
            output: usage.output_tokens.unwrap_or_default(),
            cache_read: usage.cache_read_input_tokens.unwrap_or_default(),
            cache_write: usage.cache_creation_input_tokens.unwrap_or_default(),
            reasoning_output: 0,
            cost_usd: None,
        },
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_dir;
    use std::fs::{self, OpenOptions};
    use std::io::Write;

    const FIXTURE: &[u8] = include_bytes!("../../tests/fixtures/claude_code.jsonl");

    #[tokio::test]
    async fn reads_usage_and_deduplicates_across_paths_and_restarts() -> Result<()> {
        let directory = test_dir();
        let child = directory.path().join("project [test]");
        fs::create_dir(&child)?;
        let log = child.join("one.jsonl");
        fs::write(&log, FIXTURE)?;
        fs::write(child.join("two.jsonl"), FIXTURE)?;
        let since = "2026-11-29T00:00:00Z".parse()?;
        let roots = vec![directory.path().into()];
        let mut provider = ClaudeCode::new(roots.clone());

        let events = provider.poll(since).await?.events;
        assert_eq!(events.len(), 3);
        assert_eq!(events[0].model, "claude-opus-5-5");
        assert_eq!(
            (
                events[0].input,
                events[0].output,
                events[0].cache_read,
                events[0].cache_write
            ),
            (2, 221, 20461, 15265)
        );
        assert_eq!(events[1].output, 5);
        assert_eq!(events[2].output, 10);

        let mut restored = ClaudeCode::new(roots);
        let checkpoint = provider.checkpoint().expect("serializable checkpoint");
        assert!(!checkpoint.to_string().contains("fixture private content"));
        restored.restore_checkpoint(checkpoint)?;
        assert!(restored.poll(since).await?.events.is_empty());

        let mut file = OpenOptions::new().append(true).open(log)?;
        let partial = br#"{"type":"assistant","timestamp":"2026-12-01T01:00:04Z","message":{"model":"claude-opus-5-5","usage":{"output_tokens":11}}}"#;
        file.write_all(partial)?;
        assert!(restored.poll(since).await?.events.is_empty());
        writeln!(file)?;
        let appended = restored.poll(since).await?.events;
        assert_eq!(appended.len(), 1);
        assert_eq!(appended[0].output, 11);
        Ok(())
    }
}
