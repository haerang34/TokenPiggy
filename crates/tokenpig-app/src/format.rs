use crate::i18n::Strings;
use chrono::{DateTime, Local, Utc};
use tokenpig_core::{
    fullness::FullnessDriver,
    model::{ProviderId, RateLimit, Snapshot, Totals},
};

pub fn compact(value: f64) -> String {
    compact_number(value, false)
}

fn compact_number(value: f64, keep_scaled_fraction: bool) -> String {
    let mut scaled = value;
    let mut suffix = "";
    for unit in ["k", "M", "B"] {
        if (scaled * 10.0).round() < 10_000.0 {
            break;
        }
        scaled /= 1000.0;
        suffix = unit;
    }
    let number = format!("{scaled:.1}");
    let number = if keep_scaled_fraction && !suffix.is_empty() {
        &number
    } else {
        number.strip_suffix(".0").unwrap_or(&number)
    };
    format!("{number}{suffix}")
}

pub fn remaining_percent(ratio: f64) -> String {
    format!("{:.0}%", (1.0 - ratio).clamp(0.0, 1.0) * 100.0)
}

pub fn fullness(snapshot: &Snapshot, text: &Strings) -> String {
    let percent = remaining_percent(snapshot.fullness.ratio);
    let mut line = format!("🐷 {} {percent}", text.remaining);
    match &snapshot.fullness.driver {
        Some(FullnessDriver::Limit {
            provider,
            label,
            resets_at,
        }) => {
            let provider = match provider {
                ProviderId::ClaudePlan => "Claude",
                id => text.provider(*id),
            };
            let window = if label == "weekly" { text.week } else { label };
            line.push_str(&format!(
                " · {provider} {window} {}{}",
                text.limit, text.limit_basis_suffix
            ));
            if let Some(at) = resets_at {
                line.push_str(&reset_time(*at, text));
            }
        }
        Some(FullnessDriver::Budget {
            daily_budget_tokens,
        }) => line.push_str(&format!(
            " · {} {} / {}",
            text.today,
            compact_number(snapshot.today.tokens as f64, true),
            compact_number(*daily_budget_tokens as f64, true)
        )),
        None => {}
    }
    line
}

pub fn cost(totals: &Totals) -> Option<String> {
    totals.cost_usd.map(|usd| {
        let marker = if totals.estimated_cost { "≈" } else { "" };
        format!("{marker}${usd:.2}")
    })
}

pub fn totals(totals: &Totals) -> String {
    let tokens = compact(totals.tokens as f64);
    match cost(totals) {
        Some(cost) => format!("{tokens} · {cost}"),
        None => tokens,
    }
}

pub fn limit(limit: &RateLimit, now: DateTime<Utc>, text: &Strings) -> String {
    let window = match limit.window_minutes {
        300 => "5h",
        10080 => text.week,
        _ => &limit.label,
    };
    let stale = limit.resets_at.is_some_and(|at| at <= now);
    let percent = if stale { 0.0 } else { limit.used_percent };
    let mut reset = String::new();
    if stale {
        reset = format!(" ({})", text.stale);
    } else if let Some(at) = limit.resets_at {
        reset = reset_time(at, text);
    }
    format!("{window} {} {percent:.0}%{reset}", text.limit)
}

fn reset_time(at: DateTime<Utc>, text: &Strings) -> String {
    format!(
        " ({} {})",
        text.reset,
        at.with_timezone(&Local).format("%H:%M")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn formats_compact_counts_and_rolls_units_after_rounding() {
        assert_eq!(compact(0.0), "0");
        assert_eq!(compact(0.4), "0.4");
        assert_eq!(compact(128.0), "128");
        assert_eq!(compact(1234.0), "1.2k");
        assert_eq!(compact(999_999.0), "1M");
        assert_eq!(compact(3_450_000_000.0), "3.5B");
    }

    #[test]
    fn distinguishes_estimate_from_actual_and_missing_price() {
        let mut counts = Totals {
            tokens: 1200,
            ..Totals::default()
        };
        assert_eq!(totals(&counts), "1.2k");
        counts.cost_usd = Some(4.21);
        assert_eq!(totals(&counts), "1.2k · $4.21");
        counts.estimated_cost = true;
        assert_eq!(totals(&counts), "1.2k · ≈$4.21");
    }

    #[test]
    fn formats_remaining_percent_and_clamps_over_budget() {
        assert_eq!(remaining_percent(0.0), "100%");
        assert_eq!(remaining_percent(0.5), "50%");
        assert_eq!(remaining_percent(1.25), "0%");
    }
}
