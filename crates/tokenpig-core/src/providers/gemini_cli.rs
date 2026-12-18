use super::local::{fingerprint, paths, LocalState};
use crate::model::{ProviderId, UsageEvent};
use crate::provider::{PollResult, Provider, LOCAL_INTERVAL};
use crate::tail::FileStamp;
use anyhow::Result;
use async_trait::async_trait;
use chrono::{DateTime, Utc};
use serde::de::DeserializeOwned;
use serde::{Deserialize, Deserializer, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::fs::File;
use std::io::BufReader;
use std::path::{Path, PathBuf};
use std::time::Duration;

pub struct GeminiCli {
    tmp: PathBuf,
    state: LocalState<State>,
}

#[derive(Default, Serialize, Deserialize)]
struct State {
    files: HashMap<PathBuf, SessionState>,
}

#[derive(Default, Serialize, Deserialize)]
struct SessionState {
    stamp: Option<FileStamp>,
    seen: HashMap<u64, DateTime<Utc>>,
}

impl GeminiCli {
    pub fn new(tmp: PathBuf) -> Self {
        Self {
            tmp,
            state: LocalState::default(),
        }
    }

    pub fn from_environment(home: &Path) -> Self {
        Self::new(home.join(".gemini/tmp"))
    }
}

#[async_trait]
impl Provider for GeminiCli {
    fn id(&self) -> ProviderId {
        ProviderId::GeminiCli
    }

    fn min_interval(&self) -> Duration {
        LOCAL_INTERVAL
    }

    async fn poll(&mut self, since: DateTime<Utc>) -> Result<PollResult> {
        let tmp = self.tmp.clone();
        self.state.poll(move |state| state.scan(&tmp, since)).await
    }

    fn checkpoint(&self) -> Option<Value> {
        self.state.checkpoint()
    }

    fn restore_checkpoint(&mut self, value: Value) -> Result<()> {
        self.state.restore(value)
    }
}

impl State {
    fn scan(&mut self, tmp: &Path, since: DateTime<Utc>) -> PollResult {
        let mut result = PollResult::default();
        let mut files = HashMap::with_capacity(self.files.len());
        for path in paths(tmp, "*/chats/session-*.json") {
            let mut session = self.files.remove(&path).unwrap_or_default();
            session.seen.retain(|_, ts| *ts >= since);
            match FileStamp::read(&path, since) {
                Ok(Some(stamp)) => {
                    if session.stamp.as_ref() != Some(&stamp)
                        && session.read(&path, since, &mut result.events)
                    {
                        session.stamp = Some(stamp);
                    }
                    files.insert(path, session);
                }
                Ok(None) => {}
                Err(error) => {
                    tracing::warn!(kind = ?error.kind(), "Gemini CLI session could not be read");
                    files.insert(path, session);
                }
            }
        }
        self.files = files;
        result
    }
}

impl SessionState {
    fn read(&mut self, path: &Path, since: DateTime<Utc>, events: &mut Vec<UsageEvent>) -> bool {
        let file = match File::open(path) {
            Ok(file) => file,
            Err(error) => {
                tracing::warn!(kind = ?error.kind(), "Gemini CLI session could not be opened");
                return false;
            }
        };
        let session: Session = match serde_json::from_reader(BufReader::new(file)) {
            Ok(session) => session,
            Err(error) => {
                tracing::warn!(kind = ?error.classify(), "Gemini CLI session could not be parsed");
                return !error.is_io();
            }
        };

        for (index, message) in session.messages.into_iter().enumerate() {
            if let Some((key, event)) = message.and_then(|message| message.into_event(index, since))
            {
                if let std::collections::hash_map::Entry::Vacant(entry) = self.seen.entry(key) {
                    entry.insert(event.ts);
                    events.push(event);
                }
            }
        }
        true
    }
}

#[derive(Deserialize)]
struct Session {
    #[serde(default)]
    messages: Vec<Option<Message>>,
}

#[derive(Deserialize)]
struct Message {
    #[serde(rename = "type", default, deserialize_with = "optional_field")]
    kind: Option<String>,
    #[serde(default, deserialize_with = "optional_field")]
    id: Option<String>,
    #[serde(default, deserialize_with = "optional_field")]
    model: Option<String>,
    #[serde(default, deserialize_with = "optional_field")]
    timestamp: Option<DateTime<Utc>>,
    #[serde(default, deserialize_with = "optional_field")]
    tokens: Option<Tokens>,
}

fn optional_field<'de, D: Deserializer<'de>, T: DeserializeOwned>(
    deserializer: D,
) -> std::result::Result<Option<T>, D::Error> {
    let value = Value::deserialize(deserializer)?;
    Ok(serde_json::from_value(value).ok())
}

#[derive(Deserialize)]
struct Tokens {
    input: u64,
    output: u64,
    #[serde(default)]
    cached: Option<u64>,
    #[serde(default)]
    thoughts: Option<u64>,
    #[serde(default)]
    tool: Option<u64>,
}

impl Message {
    fn into_event(self, index: usize, since: DateTime<Utc>) -> Option<(u64, UsageEvent)> {
        if self.kind.as_deref() != Some("gemini") {
            return None;
        }

        let ts = self.timestamp.filter(|ts| *ts >= since)?;
        let model = self.model?;
        let tokens = self.tokens?;
        let key = match self.id {
            Some(id) => fingerprint(id.as_bytes()),
            None => fingerprint(format!("{index}:{ts}:{model}").as_bytes()),
        };
        let cached = tokens.cached.unwrap_or_default();
        let thoughts = tokens.thoughts.unwrap_or_default();
        Some((
            key,
            UsageEvent {
                ts,
                provider: ProviderId::GeminiCli,
                model,
                input: tokens
                    .input
                    .saturating_sub(cached)
                    .saturating_add(tokens.tool.unwrap_or_default()),
                output: tokens.output.saturating_add(thoughts),
                cache_read: cached,
                cache_write: 0,
                reasoning_output: thoughts,
                cost_usd: None,
            },
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::test_dir;
    use std::fs;

    const FIXTURE: &str = include_str!("../../tests/fixtures/gemini_cli.json");

    #[tokio::test]
    async fn reads_valid_messages_and_only_new_entries_after_rewrite() -> Result<()> {
        let directory = test_dir();
        let project = directory.path().join("project");
        let chats = project.join("chats");
        fs::create_dir_all(&chats)?;
        fs::write(project.join("logs.json"), FIXTURE)?;
        fs::write(chats.join("session-broken.json"), "{broken")?;
        let path = chats.join("session-valid.json");
        fs::write(&path, FIXTURE)?;
        let since = "2026-11-29T00:00:00Z".parse()?;
        let mut provider = GeminiCli::new(directory.path().into());

        let events = provider.poll(since).await?.events;
        assert_eq!(events.len(), 2);
        assert_eq!(events[0].model, "gemini-2.5-pro");
        assert_eq!(
            (
                events[0].input,
                events[0].output,
                events[0].cache_read,
                events[0].reasoning_output
            ),
            (55, 22, 50, 10)
        );
        assert_eq!(events[1].input, 6);
        assert_eq!(events[1].output, 7);
        assert!(provider.poll(since).await?.events.is_empty());

        let mut restored = GeminiCli::new(directory.path().into());
        let checkpoint = provider.checkpoint().expect("serializable checkpoint");
        assert!(!checkpoint.to_string().contains("fixture private content"));
        restored.restore_checkpoint(checkpoint)?;
        let mut fixture: Value = serde_json::from_str(FIXTURE)?;
        fixture["messages"]
            .as_array_mut()
            .expect("message array")
            .push(serde_json::json!({
                "id": "new",
                "type": "gemini",
                "timestamp": "2026-12-01T01:01:00Z",
                "model": "gemini-2.5-pro",
                "tokens": {"input": 30, "output": 33}
            }));
        fs::write(path, serde_json::to_vec(&fixture)?)?;
        let appended = restored.poll(since).await?.events;
        assert_eq!(appended.len(), 1);
        assert_eq!(appended[0].output, 33);
        Ok(())
    }
}
