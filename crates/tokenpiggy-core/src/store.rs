use crate::{
    config::{atomic_write, Config},
    fullness::{self, Fullness},
    model::{
        ModelSummary, ProviderId, ProviderStatus, ProviderSummary, RateLimit, Snapshot, Totals,
        UsageEvent, Vendor, VendorSummary,
    },
    pricing::price_for,
    provider::PollResult,
};
use anyhow::{Context, Result};
use chrono::{DateTime, Datelike, Days, Local, NaiveDate, TimeDelta, TimeZone, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::{
    cmp::Reverse,
    collections::BTreeMap,
    fs, io,
    path::{Path, PathBuf},
};

const CACHE_VERSION: u32 = 1;
const RATE_WINDOW: TimeDelta = TimeDelta::minutes(5);

#[derive(Debug, Default)]
pub struct Store {
    providers: BTreeMap<ProviderId, ProviderData>,
    lookback_days: Option<u32>,
}

#[derive(Deserialize, Serialize)]
struct Cache<T> {
    version: u32,
    lookback_days: Option<u32>,
    providers: T,
}

type Models = BTreeMap<String, Aggregate>;

#[derive(Debug, Default, Serialize, Deserialize)]
struct ProviderData {
    days: BTreeMap<NaiveDate, Models>,
    hours: BTreeMap<DateTime<Utc>, Models>,
    costs: BTreeMap<DateTime<Utc>, f64>,
    recent: Vec<RecentUsage>,
    limits: Vec<RateLimit>,
    plan_type: Option<String>,
    checkpoint: Option<Value>,
    #[serde(skip)]
    status: Option<ProviderStatus>,
}

#[derive(Debug, Serialize, Deserialize)]
struct RecentUsage {
    ts: DateTime<Utc>,
    tokens: u64,
    cache_read: u64,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct Aggregate {
    counts: TokenCounts,
    unpriced: Option<TokenCounts>,
    cost_usd: Option<f64>,
}

#[derive(Debug, Default, PartialEq, Serialize, Deserialize)]
struct TokenCounts {
    input: u64,
    output: u64,
    cache_read: u64,
    cache_write: u64,
    reasoning_output: u64,
}

impl TokenCounts {
    fn add(&mut self, event: &UsageEvent) {
        self.input = self.input.saturating_add(event.input);
        self.output = self.output.saturating_add(event.output);
        self.cache_read = self.cache_read.saturating_add(event.cache_read);
        self.cache_write = self.cache_write.saturating_add(event.cache_write);
        self.reasoning_output = self.reasoning_output.saturating_add(event.reasoning_output);
    }

    fn tokens(&self, count_cache_reads: bool) -> u64 {
        self.input
            .saturating_add(self.output)
            .saturating_add(self.cache_write)
            .saturating_add(if count_cache_reads {
                self.cache_read
            } else {
                0
            })
    }
}

impl Aggregate {
    fn add(&mut self, event: &UsageEvent) {
        self.counts.add(event);
        match event.cost_usd.filter(|cost| cost.is_finite()) {
            Some(cost) => add_cost(&mut self.cost_usd, cost),
            None => self
                .unpriced
                .get_or_insert_with(TokenCounts::default)
                .add(event),
        }
    }

    fn totals(&self, model: &str, config: &Config, has_cost_report: bool) -> Totals {
        let mut totals = Totals {
            tokens: self.counts.tokens(config.count_cache_reads),
            input: self.counts.input,
            output: self.counts.output,
            cache_read: self.counts.cache_read,
            cache_write: self.counts.cache_write,
            reasoning_output: self.counts.reasoning_output,
            ..Totals::default()
        };
        if has_cost_report {
            return totals;
        }

        totals.cost_usd = self.cost_usd;
        if let (Some(counts), Some(price)) =
            (&self.unpriced, price_for(model, &config.pricing_overrides))
        {
            let estimate = price.estimate(
                counts.input,
                counts.output,
                counts.cache_read,
                counts.cache_write,
            );
            if estimate.is_finite() {
                add_cost(&mut totals.cost_usd, estimate);
                totals.estimated_cost = true;
            }
        }
        totals
    }
}

fn add_cost(total: &mut Option<f64>, cost: f64) {
    let sum = total.unwrap_or_default() + cost;
    if sum.is_finite() {
        *total = Some(sum);
    }
}

fn merge_totals(total: &mut Totals, more: &Totals) {
    total.tokens = total.tokens.saturating_add(more.tokens);
    total.input = total.input.saturating_add(more.input);
    total.output = total.output.saturating_add(more.output);
    total.cache_read = total.cache_read.saturating_add(more.cache_read);
    total.cache_write = total.cache_write.saturating_add(more.cache_write);
    total.reasoning_output = total.reasoning_output.saturating_add(more.reasoning_output);
    if let Some(cost) = more.cost_usd {
        add_cost(&mut total.cost_usd, cost);
    }
    total.estimated_cost |= more.estimated_cost;
}

impl ProviderData {
    fn has_data(&self) -> bool {
        !(self.days.is_empty()
            && self.hours.is_empty()
            && self.costs.is_empty()
            && self.limits.is_empty())
    }

    fn summary(&self, id: ProviderId, enabled: bool, now: DateTime<Utc>) -> ProviderSummary {
        let status = if enabled {
            self.status.clone().unwrap_or_else(|| {
                if self.has_data() {
                    ProviderStatus::Ok
                } else {
                    ProviderStatus::NoData
                }
            })
        } else {
            ProviderStatus::Disabled
        };
        let (limits, plan_type) = if matches!(status, ProviderStatus::Ok) {
            let mut limits = self.limits.clone();
            for limit in &mut limits {
                if limit.resets_at.is_some_and(|reset| reset <= now) {
                    limit.used_percent = 0.0;
                }
            }
            (limits, self.plan_type.clone())
        } else {
            (Vec::new(), None)
        };
        ProviderSummary {
            id,
            status,
            limits,
            plan_type,
        }
    }
}

impl Store {
    pub fn cache_path() -> Result<PathBuf> {
        Ok(dirs::cache_dir()
            .context("cache directory unavailable")?
            .join("tokenpiggy/state.json"))
    }

    pub fn load(path: &Path) -> Self {
        let bytes = match fs::read(path) {
            Ok(bytes) => bytes,
            Err(error) => {
                if error.kind() != io::ErrorKind::NotFound {
                    tracing::warn!("could not read the TokenPiggy state cache");
                }
                return Self::default();
            }
        };
        if let Ok(Cache {
            version: CACHE_VERSION,
            lookback_days,
            providers,
        }) = serde_json::from_slice(&bytes)
        {
            return Self {
                providers,
                lookback_days,
            };
        }
        tracing::warn!("discarding an unreadable or outdated TokenPiggy state cache");
        let _ = fs::remove_file(path);
        Self::default()
    }

    pub fn save(&self, path: &Path) -> Result<()> {
        let cache = Cache {
            version: CACHE_VERSION,
            lookback_days: self.lookback_days,
            providers: &self.providers,
        };
        let bytes = serde_json::to_vec(&cache).context("could not encode state cache")?;
        atomic_write(path, &bytes).context("could not write state cache")
    }

    pub fn prepare_lookback(&mut self, days: u32) {
        if self.lookback_days.is_some_and(|old| days > old) {
            self.providers.clear();
        }
        self.lookback_days = Some(days);
    }

    pub fn checkpoint(&self, id: ProviderId) -> Option<Value> {
        self.providers
            .get(&id)
            .and_then(|data| data.checkpoint.clone())
    }

    pub(crate) fn discard_provider(&mut self, id: ProviderId) {
        self.providers.remove(&id);
    }

    pub fn set_checkpoint(&mut self, id: ProviderId, value: Value) -> bool {
        let checkpoint = &mut self.providers.entry(id).or_default().checkpoint;
        if checkpoint.as_ref() == Some(&value) {
            return false;
        }
        *checkpoint = Some(value);
        true
    }

    pub fn set_status(&mut self, id: ProviderId, status: ProviderStatus) {
        self.providers.entry(id).or_default().status = Some(status);
    }

    pub fn apply(&mut self, id: ProviderId, result: PollResult) -> bool {
        self.apply_in(id, result, Utc::now(), &Local)
    }

    fn apply_in<Tz: TimeZone>(
        &mut self,
        id: ProviderId,
        result: PollResult,
        now: DateTime<Utc>,
        tz: &Tz,
    ) -> bool {
        let data = self.providers.entry(id).or_default();
        let rate_start = now - RATE_WINDOW;
        let recent_count = data.recent.len();
        data.recent.retain(|usage| usage.ts > rate_start);
        let mut changed = data.recent.len() != recent_count;
        for event in result.events {
            if id.is_local() {
                changed = true;
                if event.ts > rate_start {
                    data.recent.push(RecentUsage {
                        ts: event.ts,
                        tokens: event.tokens(false),
                        cache_read: event.cache_read,
                    });
                }
                let day = event.ts.with_timezone(tz).date_naive();
                data.days
                    .entry(day)
                    .or_default()
                    .entry(event.model.clone())
                    .or_default()
                    .add(&event);
            } else {
                let mut aggregate = Aggregate::default();
                aggregate.add(&event);
                let models = data.hours.entry(event.ts).or_default();
                if models.get(&event.model) != Some(&aggregate) {
                    models.insert(event.model, aggregate);
                    changed = true;
                }
            }
        }
        if let Some(costs) = result.api_cost_usd {
            for bucket in costs {
                if bucket.usd.is_finite() {
                    changed |= data.costs.insert(bucket.ts, bucket.usd) != Some(bucket.usd);
                }
            }
        }
        changed |= data.limits != result.limits || data.plan_type != result.plan_type;
        data.limits = result.limits;
        data.plan_type = result.plan_type;
        // Derive the current result from retained data after each successful update.
        data.status = None;
        changed
    }

    pub fn prune(&mut self, since: DateTime<Utc>) {
        let local_day = since.with_timezone(&Local).date_naive();
        let utc_day = since.date_naive();
        let rate_start = Utc::now() - RATE_WINDOW;
        for data in self.providers.values_mut() {
            data.days.retain(|day, _| *day >= local_day);
            data.hours.retain(|ts, _| *ts >= since);
            data.costs.retain(|ts, _| ts.date_naive() >= utc_day);
            data.recent
                .retain(|usage| usage.ts > rate_start && usage.ts >= since);
        }
    }

    pub fn snapshot(&self, config: &Config, now: DateTime<Utc>) -> Snapshot {
        self.snapshot_with_stage(config, now, None)
    }

    pub(crate) fn snapshot_with_stage(
        &self,
        config: &Config,
        now: DateTime<Utc>,
        previous_stage: Option<u8>,
    ) -> Snapshot {
        self.snapshot_in(config, now, &Local, previous_stage)
    }

    fn snapshot_in<Tz: TimeZone>(
        &self,
        config: &Config,
        now: DateTime<Utc>,
        tz: &Tz,
        previous_stage: Option<u8>,
    ) -> Snapshot {
        let window = ReportingWindow::new(now.with_timezone(tz).date_naive());
        let mut snapshot = Snapshot {
            rate_tokens_per_min: 0.0,
            today: Totals::default(),
            last_7d: Totals::default(),
            this_month: Totals::default(),
            by_vendor: Vec::new(),
            fullness: Fullness::default(),
            updated_at: now,
        };
        let mut rate_tokens = 0_u64;
        let rate_start = now - RATE_WINDOW;
        let empty = ProviderData::default();
        for vendor in Vendor::ALL {
            let mut providers = Vec::new();
            let mut periods = PeriodTotals::default();
            let mut models = BTreeMap::<String, u64>::new();
            let mut vendor_rate = 0_u64;
            for id in ProviderId::ALL
                .into_iter()
                .filter(|id| id.vendor() == vendor)
            {
                let data = self.providers.get(&id).unwrap_or(&empty);
                let enabled = config.enabled(id);
                providers.push(data.summary(id, enabled, now));
                if !enabled {
                    continue;
                }
                for usage in &data.recent {
                    if usage.ts > rate_start && usage.ts <= now {
                        vendor_rate = vendor_rate.saturating_add(usage.tokens);
                        if config.count_cache_reads {
                            vendor_rate = vendor_rate.saturating_add(usage.cache_read);
                        }
                    }
                }
                for (day, rows) in data.days.range(window.start()..=window.today) {
                    periods.add_models(&window, *day, rows, config, false, &mut models);
                }
                for (ts, rows) in &data.hours {
                    let utc_midnight = ts.date_naive().and_time(chrono::NaiveTime::MIN).and_utc();
                    let has_cost_report = data.costs.contains_key(&utc_midnight);
                    let day = ts.with_timezone(tz).date_naive();
                    if window.includes(day) {
                        periods.add_models(
                            &window,
                            day,
                            rows,
                            config,
                            has_cost_report,
                            &mut models,
                        );
                    }
                }
                for (ts, cost) in &data.costs {
                    let day = ts.with_timezone(tz).date_naive();
                    if window.includes(day) {
                        periods.add(
                            &window,
                            day,
                            &Totals {
                                cost_usd: Some(*cost),
                                ..Totals::default()
                            },
                        );
                    }
                }
            }
            let mut top_models: Vec<_> = models
                .into_iter()
                .map(|(model, tokens)| ModelSummary { model, tokens })
                .collect();
            top_models.sort_by_key(|row| Reverse(row.tokens));
            top_models.truncate(3);
            rate_tokens = rate_tokens.saturating_add(vendor_rate);
            merge_totals(&mut snapshot.today, &periods.today);
            merge_totals(&mut snapshot.last_7d, &periods.last_7d);
            merge_totals(&mut snapshot.this_month, &periods.this_month);
            snapshot.by_vendor.push(VendorSummary {
                vendor,
                rate_tokens_per_min: vendor_rate as f64 / RATE_WINDOW.num_minutes() as f64,
                today: periods.today,
                this_month: periods.this_month,
                top_models,
                providers,
            });
        }
        snapshot.rate_tokens_per_min = rate_tokens as f64 / RATE_WINDOW.num_minutes() as f64;
        snapshot.fullness = fullness::calculate(
            config,
            snapshot.today.tokens,
            snapshot
                .by_vendor
                .iter()
                .flat_map(|vendor| &vendor.providers),
            now,
            previous_stage,
        );
        snapshot
    }
}

struct ReportingWindow {
    today: NaiveDate,
    week_start: NaiveDate,
    month_start: NaiveDate,
}

impl ReportingWindow {
    fn new(today: NaiveDate) -> Self {
        Self {
            today,
            week_start: today
                .checked_sub_days(Days::new(6))
                .unwrap_or(NaiveDate::MIN),
            month_start: today
                .with_day(1)
                .expect("there is a first day of the month"),
        }
    }

    fn start(&self) -> NaiveDate {
        self.week_start.min(self.month_start)
    }

    fn includes(&self, day: NaiveDate) -> bool {
        (self.start()..=self.today).contains(&day)
    }
}

#[derive(Default)]
struct PeriodTotals {
    today: Totals,
    last_7d: Totals,
    this_month: Totals,
}

impl PeriodTotals {
    fn add(&mut self, window: &ReportingWindow, day: NaiveDate, totals: &Totals) {
        if day == window.today {
            merge_totals(&mut self.today, totals);
        }
        if day >= window.week_start {
            merge_totals(&mut self.last_7d, totals);
        }
        if day >= window.month_start {
            merge_totals(&mut self.this_month, totals);
        }
    }

    fn add_models(
        &mut self,
        window: &ReportingWindow,
        day: NaiveDate,
        rows: &Models,
        config: &Config,
        has_cost_report: bool,
        models: &mut BTreeMap<String, u64>,
    ) {
        for (model, aggregate) in rows {
            let totals = aggregate.totals(model, config, has_cost_report);
            self.add(window, day, &totals);
            if day == window.today && totals.tokens > 0 {
                let count = models.entry(model.clone()).or_default();
                *count = count.saturating_add(totals.tokens);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{config::test_dir, model::CostBucket};
    use chrono::FixedOffset;

    fn timestamp(iso: &str) -> DateTime<Utc> {
        iso.parse().unwrap()
    }

    fn event(ts: DateTime<Utc>, provider: ProviderId, input: u64) -> UsageEvent {
        UsageEvent {
            ts,
            provider,
            model: "claude-opus-5-5".into(),
            input,
            output: 1,
            cache_read: 2,
            cache_write: 3,
            reasoning_output: 1,
            cost_usd: None,
        }
    }

    #[test]
    fn midnight_week_and_month_use_local_calendar_boundaries() {
        let mut store = Store::default();
        let korea = FixedOffset::east_opt(9 * 3600).unwrap();
        let now = timestamp("2026-11-30T15:02:00Z");
        let id = ProviderId::ClaudeCode;
        let events = vec![
            event(timestamp("2026-11-30T14:59:00Z"), id, 10),
            event(timestamp("2026-11-30T15:00:00Z"), id, 20),
            event(timestamp("2026-11-24T15:00:00Z"), id, 30),
            event(timestamp("2026-11-24T14:59:00Z"), id, 100),
        ];
        store.apply_in(
            id,
            PollResult {
                events,
                ..PollResult::default()
            },
            now,
            &korea,
        );
        let snapshot = store.snapshot_in(&Config::default(), now, &korea, None);
        assert_eq!(snapshot.today.tokens, 24);
        assert_eq!(snapshot.this_month.tokens, 24);
        assert_eq!(snapshot.last_7d.tokens, 72);
        assert_eq!(snapshot.by_vendor[0].top_models[0].tokens, 24);
        assert_eq!(snapshot.today.reasoning_output, 1);
    }

    #[test]
    fn recent_rate_expires_and_respects_cache_reads_and_disabled_providers() {
        let mut store = Store::default();
        let id = ProviderId::ClaudeCode;
        let now = timestamp("2026-12-18T06:00:00Z");
        let events = vec![event(now - RATE_WINDOW, id, 100), event(now, id, 6)];
        store.apply_in(
            id,
            PollResult {
                events,
                ..PollResult::default()
            },
            now,
            &Utc,
        );
        let mut config = Config {
            daily_budget_tokens: 200,
            ..Config::default()
        };
        let snapshot = store.snapshot_in(&config, now, &Utc, None);
        assert_eq!(snapshot.rate_tokens_per_min, 2.0);
        assert_eq!(snapshot.today.tokens, 114);
        assert_eq!(snapshot.fullness.ratio, 0.57);
        config.count_cache_reads = true;
        let snapshot = store.snapshot_in(&config, now, &Utc, None);
        assert_eq!(snapshot.rate_tokens_per_min, 2.4);
        assert_eq!(snapshot.today.tokens, 118);
        assert_eq!(snapshot.fullness.ratio, 0.59);
        assert_eq!(
            store
                .snapshot_in(&config, now + RATE_WINDOW, &Utc, None)
                .rate_tokens_per_min,
            0.0
        );
        config.set_enabled(id, false);
        let snapshot = store.snapshot_in(&config, now, &Utc, None);
        assert_eq!(snapshot.rate_tokens_per_min, 0.0);
        assert_eq!(snapshot.today.tokens, 0);
        assert_eq!(snapshot.fullness.ratio, 0.0);
        assert_eq!(
            snapshot.by_vendor[0].providers[0].status,
            ProviderStatus::Disabled
        );
    }

    #[test]
    fn fullness_snapshot_retains_previous_stage_until_limit_resets() {
        let mut store = Store::default();
        let now = timestamp("2026-12-18T06:00:00Z");
        let reset = now + TimeDelta::minutes(5);
        let config = Config::default();
        let mut previous_stage = None;

        for (used_percent, expected_stage) in [(100.0, 5), (98.0, 5), (96.0, 4)] {
            store.apply_in(
                ProviderId::Codex,
                PollResult {
                    limits: vec![RateLimit {
                        label: "5h".into(),
                        used_percent,
                        window_minutes: 300,
                        resets_at: Some(reset),
                    }],
                    ..PollResult::default()
                },
                now,
                &Utc,
            );
            let snapshot = store.snapshot_with_stage(&config, now, previous_stage);
            assert_eq!(snapshot.fullness.stage, expected_stage);
            previous_stage = Some(snapshot.fullness.stage);
        }
        let snapshot = store.snapshot_with_stage(&config, reset, previous_stage);
        assert_eq!(snapshot.fullness.ratio, 0.0);
        assert_eq!(snapshot.fullness.stage, 0);
        assert!(matches!(
            snapshot.fullness.driver,
            Some(fullness::FullnessDriver::Budget { .. })
        ));
    }

    #[test]
    fn overlapping_remote_buckets_replace_usage_and_reported_cost() {
        let mut store = Store::default();
        let id = ProviderId::AnthropicApi;
        let now = timestamp("2026-12-18T02:01:00Z");
        let hour = timestamp("2026-12-18T02:00:00Z");
        let day = timestamp("2026-12-18T00:00:00Z");
        let mut config = Config::default();
        config.set_enabled(id, true);
        for (tokens, cost, changed) in [(6, 0.3, true), (16, 0.4, true), (16, 0.4, false)] {
            assert_eq!(
                store.apply_in(
                    id,
                    PollResult {
                        events: vec![event(hour, id, tokens)],
                        api_cost_usd: Some(vec![CostBucket { ts: day, usd: cost }]),
                        ..PollResult::default()
                    },
                    now,
                    &Utc,
                ),
                changed
            );
        }
        let snapshot = store.snapshot_in(&config, now, &Utc, None);
        assert_eq!(snapshot.today.tokens, 20);
        assert_eq!(snapshot.today.cost_usd, Some(0.4));
        assert!(!snapshot.today.estimated_cost);
        assert_eq!(snapshot.rate_tokens_per_min, 0.0);
    }

    #[test]
    fn cache_round_trip_keeps_aggregates_and_checkpoints_and_discards_corruption() {
        let dir = test_dir();
        let path = dir.path().join("state.json");
        let now = timestamp("2026-12-18T06:00:00Z");
        let id = ProviderId::ClaudeCode;
        let checkpoint = serde_json::json!({"offset": 20});
        let mut store = Store::default();
        store.prepare_lookback(30);
        store.apply_in(
            id,
            PollResult {
                events: vec![event(now, id, 6)],
                ..PollResult::default()
            },
            now,
            &Utc,
        );
        assert!(store.set_checkpoint(id, checkpoint.clone()));
        assert!(!store.set_checkpoint(id, checkpoint.clone()));
        store.save(&path).unwrap();
        let mut restored = Store::load(&path);
        assert_eq!(restored.checkpoint(id), Some(checkpoint));
        assert_eq!(
            restored.snapshot_in(&Config::default(), now, &Utc, None),
            store.snapshot_in(&Config::default(), now, &Utc, None)
        );

        restored.prepare_lookback(60);
        assert!(restored.checkpoint(id).is_none());
        assert_eq!(
            restored
                .snapshot_in(&Config::default(), now, &Utc, None)
                .today
                .tokens,
            0
        );

        fs::write(&path, "{").unwrap();
        assert!(Store::load(&path).checkpoint(id).is_none());
        assert!(!path.exists());
    }

    #[test]
    fn expired_limits_show_zero_without_changing_the_saved_sample() {
        let mut store = Store::default();
        let now = timestamp("2026-12-18T06:00:00Z");
        store.apply_in(
            ProviderId::Codex,
            PollResult {
                limits: vec![RateLimit {
                    label: "5h".into(),
                    used_percent: 55.0,
                    window_minutes: 300,
                    resets_at: Some(now),
                }],
                plan_type: Some("plus".into()),
                ..PollResult::default()
            },
            now,
            &Utc,
        );
        let config = Config::default();
        assert_eq!(
            store.snapshot_in(&config, now, &Utc, None).by_vendor[1].providers[0].limits[0]
                .used_percent,
            0.0
        );
        assert_eq!(
            store
                .snapshot_in(&config, now - TimeDelta::seconds(1), &Utc, None)
                .by_vendor[1]
                .providers[0]
                .limits[0]
                .used_percent,
            55.0
        );
    }
}
