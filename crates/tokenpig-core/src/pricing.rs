use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::LazyLock};

#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Price {
    pub input: f64,
    pub output: f64,
    pub cache_read: f64,
    pub cache_write: f64,
}

impl Price {
    pub(crate) fn is_valid(self) -> bool {
        [self.input, self.output, self.cache_read, self.cache_write]
            .into_iter()
            .all(|price| price.is_finite() && price >= 0.0)
    }

    pub fn estimate(self, input: u64, output: u64, cache_read: u64, cache_write: u64) -> f64 {
        (input as f64 * self.input
            + output as f64 * self.output
            + cache_read as f64 * self.cache_read
            + cache_write as f64 * self.cache_write)
            / 1_000_000.0
    }
}

static BUILTIN: LazyLock<BTreeMap<String, Price>> = LazyLock::new(|| {
    toml::from_str(include_str!("../assets/pricing.toml")).expect("valid bundled pricing table")
});

pub fn price_for(model: &str, overrides: &BTreeMap<String, Price>) -> Option<Price> {
    longest_match(model, overrides).or_else(|| longest_match(model, &BUILTIN))
}

fn longest_match(model: &str, prices: &BTreeMap<String, Price>) -> Option<Price> {
    prices
        .iter()
        .filter(|(prefix, _)| model.starts_with(prefix.as_str()))
        .max_by_key(|(prefix, _)| prefix.len())
        .map(|(_, price)| *price)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn longest_prefix_and_user_overrides_take_precedence() {
        let mut overrides = BTreeMap::new();
        assert_eq!(
            price_for("gpt-5.4-mini-2026-03-17", &overrides)
                .unwrap()
                .input,
            0.75
        );
        assert!(price_for("unsupported", &overrides).is_none());

        overrides.insert(
            "gpt".into(),
            Price {
                input: 8.,
                output: 9.,
                cache_read: 1.,
                cache_write: 2.,
            },
        );
        overrides.insert(
            "gpt-5.4".into(),
            Price {
                input: 7.,
                output: 9.,
                cache_read: 1.,
                cache_write: 2.,
            },
        );
        assert_eq!(
            price_for("gpt-5.4-mini-2026-03-17", &overrides)
                .unwrap()
                .input,
            7.
        );
        assert_eq!(price_for("gpt-6.2-sol", &overrides).unwrap().input, 8.);
    }

    #[test]
    fn pricing_uses_all_four_token_categories() {
        let price = price_for("claude-opus-5-5", &BTreeMap::new()).unwrap();
        let cost = price.estimate(1_000_000, 1_000_000, 1_000_000, 1_000_000);
        assert!((cost - 29.2).abs() < 1e-9);
    }
}
