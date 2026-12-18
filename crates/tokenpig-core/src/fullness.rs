use crate::{
    config::{Config, FullnessSource},
    model::{ProviderId, ProviderSummary},
};
use chrono::{DateTime, Utc};
use serde::{Deserialize, Serialize};

const STAGE_BOUNDARIES: [f64; 5] = [0.20, 0.40, 0.60, 0.80, 1.00];
const HYSTERESIS: f64 = 0.03;

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct Fullness {
    pub ratio: f64,
    pub stage: u8,
    pub driver: Option<FullnessDriver>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum FullnessDriver {
    Limit {
        provider: ProviderId,
        label: String,
        resets_at: Option<DateTime<Utc>>,
    },
    Budget {
        daily_budget_tokens: u64,
    },
}

impl FullnessDriver {
    pub fn label(&self) -> String {
        match self {
            Self::Limit {
                provider, label, ..
            } => {
                let name = match provider {
                    ProviderId::ClaudeCode | ProviderId::AnthropicApi | ProviderId::ClaudePlan => {
                        "Claude"
                    }
                    ProviderId::Codex => "Codex",
                    ProviderId::OpenAiApi => "OpenAI",
                    ProviderId::GeminiCli => "Gemini",
                };
                format!("{name} {label} limit")
            }
            Self::Budget { .. } => "Daily budget".into(),
        }
    }
}

pub fn calculate<'a>(
    config: &Config,
    today_tokens: u64,
    providers: impl IntoIterator<Item = &'a ProviderSummary>,
    now: DateTime<Utc>,
    previous_stage: Option<u8>,
) -> Fullness {
    let budget = (config.daily_budget_tokens > 0).then(|| {
        (
            today_tokens as f64 / config.daily_budget_tokens as f64,
            FullnessDriver::Budget {
                daily_budget_tokens: config.daily_budget_tokens,
            },
        )
    });

    let limit = || {
        providers
            .into_iter()
            .flat_map(|provider| {
                provider
                    .limits
                    .iter()
                    .map(move |limit| (provider.id, limit))
            })
            .filter(|(_, limit)| {
                limit.resets_at.is_none_or(|reset| reset > now)
                    && limit.used_percent.is_finite()
                    && limit.used_percent >= 0.0
            })
            .max_by(|(_, left), (_, right)| left.used_percent.total_cmp(&right.used_percent))
            .map(|(provider, limit)| {
                (
                    limit.used_percent / 100.0,
                    FullnessDriver::Limit {
                        provider,
                        label: limit.label.clone(),
                        resets_at: limit.resets_at,
                    },
                )
            })
    };
    let selected = match config.fullness_source {
        FullnessSource::Auto => limit()
            .filter(|(ratio, _)| budget.as_ref().is_none_or(|(budget, _)| ratio >= budget))
            .or(budget),
        FullnessSource::Limits => limit().or(budget),
        FullnessSource::Budget => budget,
    };

    let (ratio, driver) = selected.map_or((0.0, None), |(ratio, driver)| (ratio, Some(driver)));
    Fullness {
        ratio,
        stage: stage(ratio, previous_stage),
        driver,
    }
}

fn stage(ratio: f64, previous_stage: Option<u8>) -> u8 {
    let previous_stage = usize::from(previous_stage.unwrap_or_default());
    STAGE_BOUNDARIES
        .iter()
        .enumerate()
        .take_while(|(index, boundary)| {
            let threshold = if *index < previous_stage {
                **boundary - HYSTERESIS
            } else {
                **boundary
            };
            ratio >= threshold
        })
        .count() as u8
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{ProviderStatus, RateLimit};
    use chrono::TimeDelta;

    const NOW: DateTime<Utc> = DateTime::UNIX_EPOCH;

    fn provider(id: ProviderId, limits: Vec<RateLimit>) -> ProviderSummary {
        ProviderSummary {
            id,
            status: ProviderStatus::Ok,
            limits,
            plan_type: None,
        }
    }

    fn limit(label: &str, used_percent: f64, resets_at: Option<DateTime<Utc>>) -> RateLimit {
        RateLimit {
            label: label.into(),
            used_percent,
            window_minutes: if label == "weekly" { 10_080 } else { 300 },
            resets_at,
        }
    }

    #[test]
    fn all_stage_boundaries_are_inclusive_while_depleting() {
        assert_eq!(stage(0.0, None), 0);
        for (boundary, previous) in [(0.20, 0), (0.40, 1), (0.60, 2), (0.80, 3), (1.0, 4)] {
            for preceding_stage in [None, Some(previous)] {
                assert_eq!(stage(boundary - 0.001, preceding_stage), previous);
                assert_eq!(stage(boundary, preceding_stage), previous + 1);
                assert_eq!(stage(boundary + 0.001, preceding_stage), previous + 1);
            }
        }
        assert_eq!(stage(1.5, None), 5);
    }

    #[test]
    fn recovering_requires_crossing_below_each_lower_threshold() {
        for (threshold, previous) in [(0.17, 1), (0.37, 2), (0.57, 3), (0.77, 4), (0.97, 5)] {
            assert_eq!(stage(threshold - 0.001, Some(previous)), previous - 1);
            assert_eq!(stage(threshold, Some(previous)), previous);
            assert_eq!(stage(threshold + 0.001, Some(previous)), previous);
            assert_eq!(stage(threshold + 0.001, Some(previous - 1)), previous - 1);
        }
        assert_eq!(stage(0.0, Some(5)), 0);
        assert_eq!(stage(0.58, Some(5)), 3);
        assert_eq!(stage(1.0, Some(0)), 5);
    }

    #[test]
    fn auto_picks_largest_ratio_and_uses_limit_as_tie_breaker() {
        let reset = NOW + TimeDelta::hours(5);
        let providers = [
            provider(
                ProviderId::ClaudePlan,
                vec![limit("weekly", 30.0, Some(reset))],
            ),
            provider(
                ProviderId::Codex,
                vec![limit("weekly", 10.0, None), limit("5h", 55.0, Some(reset))],
            ),
        ];
        let config = Config {
            daily_budget_tokens: 100,
            ..Config::default()
        };
        for tokens in [15, 55] {
            let result = calculate(&config, tokens, &providers, NOW, None);
            assert_eq!(result.ratio, 0.55);
            assert_eq!(
                result.driver,
                Some(FullnessDriver::Limit {
                    provider: ProviderId::Codex,
                    label: "5h".into(),
                    resets_at: Some(reset),
                })
            );
            assert_eq!(result.driver.unwrap().label(), "Codex 5h limit");
        }
        let result = calculate(&config, 125, &providers, NOW, None);
        assert_eq!(result.ratio, 1.25);
        assert_eq!(result.stage, 5);
        assert_eq!(
            result.driver,
            Some(FullnessDriver::Budget {
                daily_budget_tokens: 100,
            })
        );
        assert_eq!(result.driver.unwrap().label(), "Daily budget");
    }

    #[test]
    fn limits_mode_uses_the_active_limit_even_if_the_budget_is_more_depleted() {
        let providers = [provider(
            ProviderId::ClaudePlan,
            vec![
                limit("5h", 120.0, Some(NOW)),
                limit("5h", 125.0, Some(NOW - TimeDelta::hours(1))),
                limit("weekly", 25.0, None),
            ],
        )];
        let config = Config {
            fullness_source: FullnessSource::Limits,
            daily_budget_tokens: 100,
            ..Config::default()
        };
        let result = calculate(&config, 90, &providers, NOW, None);
        assert_eq!(result.ratio, 0.25);
        assert_eq!(result.stage, 1);
        assert_eq!(result.driver.unwrap().label(), "Claude weekly limit");
    }

    #[test]
    fn limits_mode_falls_back_to_budget_when_limits_are_missing_or_stale() {
        let providers = [provider(
            ProviderId::Codex,
            vec![limit("5h", 99.0, Some(NOW))],
        )];
        let config = Config {
            fullness_source: FullnessSource::Limits,
            daily_budget_tokens: 100,
            ..Config::default()
        };
        for available in [providers.as_slice(), &[]] {
            let result = calculate(&config, 50, available, NOW, None);
            assert_eq!(result.ratio, 0.5);
            assert_eq!(result.stage, 2);
            assert_eq!(
                result.driver,
                Some(FullnessDriver::Budget {
                    daily_budget_tokens: 100,
                })
            );
        }
    }

    #[test]
    fn budget_mode_ignores_limits_and_zero_disables_the_budget() {
        let providers = [provider(ProviderId::Codex, vec![limit("5h", 99.0, None)])];
        let mut config = Config {
            fullness_source: FullnessSource::Budget,
            daily_budget_tokens: 100,
            ..Config::default()
        };
        let result = calculate(&config, 50, &providers, NOW, None);
        assert_eq!(result.ratio, 0.5);
        assert_eq!(
            result.driver,
            Some(FullnessDriver::Budget {
                daily_budget_tokens: 100,
            })
        );

        config.daily_budget_tokens = 0;
        assert_eq!(
            calculate(&config, 50, &providers, NOW, Some(5)),
            Fullness::default()
        );
        config.fullness_source = FullnessSource::Auto;
        assert_eq!(calculate(&config, 50, &providers, NOW, None).ratio, 0.99);
        assert_eq!(calculate(&config, 50, [], NOW, None), Fullness::default());
    }

    #[test]
    fn invalid_samples_are_ignored_and_zero_is_an_active_limit() {
        let providers = [provider(
            ProviderId::Codex,
            vec![
                limit("5h", f64::INFINITY, None),
                limit("5h", f64::NAN, None),
                limit("5h", -1.0, None),
                limit("weekly", 0.0, None),
            ],
        )];
        let config = Config {
            fullness_source: FullnessSource::Limits,
            daily_budget_tokens: 100,
            ..Config::default()
        };
        let result = calculate(&config, 50, &providers, NOW, None);
        assert_eq!(result.ratio, 0.0);
        assert_eq!(result.driver.unwrap().label(), "Codex weekly limit");
    }
}
