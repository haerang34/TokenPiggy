use crate::config::Config;
use crate::model::{ProviderId, ProviderStatus, Snapshot};
use crate::provider::{PollError, PollResult, Provider};
use crate::providers::{
    anthropic_api::AnthropicApi, claude_code::ClaudeCode, claude_plan::ClaudePlan, codex::Codex,
    gemini_cli::GeminiCli, openai_api::OpenAiApi,
};
use crate::store::Store;
use anyhow::Result;
use chrono::{DateTime, Utc};
use serde_json::Value;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::thread;
use std::time::Duration;
use tokio::sync::{mpsc, watch};
use tokio::task::{JoinHandle, JoinSet};
use tokio::time::Instant;

const DEBOUNCE: Duration = Duration::from_secs(1);
const RATE_TICK: Duration = Duration::from_secs(5);

pub struct Worker {
    commands: mpsc::UnboundedSender<Command>,
    thread: thread::JoinHandle<()>,
}

enum Command {
    Configure(Config),
    Refresh,
    Stop,
}

#[derive(Clone)]
struct Settings {
    config: Config,
    refresh: u64,
}

struct Update {
    id: ProviderId,
    generation: u64,
    result: Result<PollResult>,
    checkpoint: Option<Value>,
}

impl Worker {
    pub fn start(
        config: Config,
        home: PathBuf,
        cache_path: PathBuf,
        publish: impl Fn(Arc<Snapshot>) + Send + 'static,
    ) -> Result<Self> {
        let runtime = tokio::runtime::Runtime::new()?;
        let (commands, rx) = mpsc::unbounded_channel();
        let thread = thread::Builder::new()
            .name("tokenpiggy-store".into())
            .spawn(move || runtime.block_on(run(config, &home, &cache_path, rx, publish)))?;
        Ok(Self { commands, thread })
    }

    pub fn configure(&self, config: Config) {
        let _ = self.commands.send(Command::Configure(config));
    }

    pub fn refresh(&self) {
        let _ = self.commands.send(Command::Refresh);
    }

    pub fn stop(self) {
        let _ = self.commands.send(Command::Stop);
        let _ = self.thread.join();
    }
}

pub async fn dump(config: &Config, home: &Path) -> Snapshot {
    let mut store = Store::default();
    let mut tasks = JoinSet::new();
    for id in ProviderId::ALL.into_iter().filter(|id| config.enabled(*id)) {
        let mut provider = create_provider(id, home);
        let since = cutoff(config);
        tasks.spawn(async move {
            let result = provider.poll(since).await;
            (id, result)
        });
    }
    while let Some(result) = tasks.join_next().await {
        if let Ok((id, result)) = result {
            apply(&mut store, id, result);
        }
    }
    store.snapshot(config, Utc::now())
}

async fn run(
    config: Config,
    home: &Path,
    cache_path: &Path,
    mut commands: mpsc::UnboundedReceiver<Command>,
    publish: impl Fn(Arc<Snapshot>),
) {
    let mut store = Store::load(cache_path);
    store.prepare_lookback(config.lookback_days);
    store.prune(cutoff(&config));
    let (settings, settings_rx) = watch::channel(Settings { config, refresh: 0 });
    let (updates, mut received) = mpsc::unbounded_channel();
    let mut generation = 0;
    let mut tasks = spawn_providers(home, &mut store, generation, &settings_rx, &updates);
    let mut dirty = false;
    let mut scheduled = Some(Instant::now());
    let mut previous: Option<Arc<Snapshot>> = None;
    let mut tick = tokio::time::interval_at(Instant::now() + RATE_TICK, RATE_TICK);
    tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);

    loop {
        let publish_at = async {
            match scheduled {
                Some(at) => tokio::time::sleep_until(at).await,
                None => std::future::pending().await,
            }
        };
        tokio::select! {
            command = commands.recv() => match command {
                Some(Command::Configure(config)) => {
                    let rescan = config.lookback_days > settings.borrow().config.lookback_days;
                    store.prepare_lookback(config.lookback_days);
                    settings.send_modify(|settings| settings.config = config);
                    if rescan {
                        tasks.iter().for_each(JoinHandle::abort);
                        generation += 1;
                        tasks = spawn_providers(home, &mut store, generation, &settings_rx, &updates);
                    }
                    dirty = true;
                    scheduled.get_or_insert(Instant::now() + DEBOUNCE);
                }
                Some(Command::Refresh) => {
                    settings.send_modify(|settings| settings.refresh = settings.refresh.wrapping_add(1));
                }
                Some(Command::Stop) | None => break,
            },
            Some(update) = received.recv() => {
                if update.generation == generation {
                    if update.result.is_ok() {
                        if let Some(checkpoint) = update.checkpoint {
                            dirty |= store.set_checkpoint(update.id, checkpoint);
                        }
                    }
                    dirty |= apply(&mut store, update.id, update.result);
                    scheduled.get_or_insert(Instant::now() + DEBOUNCE);
                }
            }
            _ = tick.tick() => {
                scheduled.get_or_insert(Instant::now());
            }
            _ = publish_at => {
                scheduled = None;
                let config = &settings.borrow().config;
                if dirty {
                    store.prune(cutoff(config));
                    save(&store, cache_path);
                    dirty = false;
                }
                let mut snapshot = store.snapshot_with_stage(
                    config,
                    Utc::now(),
                    previous.as_ref().map(|snapshot| snapshot.fullness.stage),
                );
                let updated_at = snapshot.updated_at;
                if let Some(previous) = &previous {
                    snapshot.updated_at = previous.updated_at;
                }
                let limit_expired = previous.as_ref().is_some_and(|previous| {
                    previous
                        .by_vendor
                        .iter()
                        .flat_map(|vendor| &vendor.providers)
                        .flat_map(|provider| &provider.limits)
                        .filter_map(|limit| limit.resets_at)
                        .any(|reset| previous.updated_at < reset && reset <= updated_at)
                });
                if previous.as_deref() != Some(&snapshot) || limit_expired {
                    snapshot.updated_at = updated_at;
                    let snapshot = Arc::new(snapshot);
                    publish(Arc::clone(&snapshot));
                    previous = Some(snapshot);
                }
            }
        }
    }
    tasks.iter().for_each(JoinHandle::abort);
    if dirty {
        save(&store, cache_path);
    }
}

fn save(store: &Store, path: &Path) {
    if store.save(path).is_err() {
        tracing::warn!("Unable to save usage cache");
    }
}

fn spawn_providers(
    home: &Path,
    store: &mut Store,
    generation: u64,
    settings: &watch::Receiver<Settings>,
    updates: &mpsc::UnboundedSender<Update>,
) -> Vec<JoinHandle<()>> {
    ProviderId::ALL
        .into_iter()
        .map(|id| {
            let mut provider = create_provider(id, home);
            if let Some(checkpoint) = store.checkpoint(id) {
                if provider.restore_checkpoint(checkpoint).is_err() {
                    store.discard_provider(id);
                    tracing::warn!(provider = %id, "Rescanning after an unreadable provider checkpoint");
                }
            }
            tokio::spawn(poll(provider, generation, settings.clone(), updates.clone()))
        })
        .collect()
}

async fn poll(
    mut provider: Box<dyn Provider>,
    generation: u64,
    mut settings: watch::Receiver<Settings>,
    updates: mpsc::UnboundedSender<Update>,
) {
    let id = provider.id();
    let interval = provider.min_interval();
    let mut next = Instant::now();
    let mut previous = settings.borrow().clone();
    loop {
        let enabled = previous.config.enabled(id);
        tokio::select! {
            biased;
            changed = settings.changed() => {
                if changed.is_err() {
                    break;
                }
                let current = settings.borrow_and_update().clone();
                if id.is_local() && (!enabled || current.refresh != previous.refresh) {
                    next = Instant::now();
                }
                previous = current;
            }
            _ = tokio::time::sleep_until(next), if enabled => {
                let result = provider.poll(cutoff(&previous.config)).await;
                next = Instant::now() + interval;
                let checkpoint = if result.is_ok() { provider.checkpoint() } else { None };
                if updates.send(Update { id, generation, result, checkpoint }).is_err() {
                    break;
                }
            }
        }
    }
}

fn apply(store: &mut Store, id: ProviderId, result: Result<PollResult>) -> bool {
    match result {
        Ok(result) => store.apply(id, result),
        Err(error) => {
            let reason = match error.downcast_ref::<PollError>() {
                Some(PollError::MissingCredentials) => "credentials missing",
                Some(PollError::Authentication) => "authentication failed",
                Some(PollError::RateLimited) => "rate limited",
                Some(PollError::InvalidResponse) => "invalid response",
                Some(PollError::Unavailable) | None => "unavailable",
            };
            if id != ProviderId::ClaudePlan {
                tracing::warn!(provider = %id, reason, "Provider poll failed");
            }
            store.set_status(id, ProviderStatus::Error(reason.into()));
            false
        }
    }
}

fn create_provider(id: ProviderId, home: &Path) -> Box<dyn Provider> {
    match id {
        ProviderId::ClaudeCode => Box::new(ClaudeCode::from_environment(home)),
        ProviderId::Codex => Box::new(Codex::from_environment(home)),
        ProviderId::GeminiCli => Box::new(GeminiCli::from_environment(home)),
        ProviderId::AnthropicApi => Box::new(AnthropicApi::new()),
        ProviderId::OpenAiApi => Box::new(OpenAiApi::new()),
        ProviderId::ClaudePlan => Box::new(ClaudePlan::new()),
    }
}

fn cutoff(config: &Config) -> DateTime<Utc> {
    let earliest = DateTime::<Utc>::MIN_UTC + chrono::Duration::days(1);
    Utc::now()
        .checked_sub_signed(chrono::Duration::days(i64::from(config.lookback_days)))
        .map_or(earliest, |since| since.max(earliest))
}
