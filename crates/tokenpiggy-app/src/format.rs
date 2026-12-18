use crate::i18n::Strings;
use chrono::{DateTime, Local, Utc};
use tokenpiggy_core::model::{RateLimit, Totals};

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

const BAR_CELLS: usize = 10;

/// A fixed-width bar with one cell per tenth of `fraction`.
pub fn bar(fraction: f64) -> String {
    let filled = (fraction.clamp(0.0, 1.0) * BAR_CELLS as f64).round() as usize;
    format!("{}{}", "█".repeat(filled), "░".repeat(BAR_CELLS - filled))
}

/// The share of a window left, treating a window past its reset as unused.
pub fn left_percent(limit: &RateLimit, now: DateTime<Utc>) -> f64 {
    let stale = limit.resets_at.is_some_and(|at| at <= now);
    let used = if stale { 0.0 } else { limit.used_percent };
    (100.0 - used).clamp(0.0, 100.0)
}

/// Five-hour and weekly percentages on one line, like `5-hour 62% · Weekly 80%`.
#[cfg_attr(not(any(windows, test)), allow(dead_code))]
pub fn windows_summary(left: [Option<f64>; 2], text: &Strings) -> Option<String> {
    let parts: Vec<_> = [text.five_hour, text.week]
        .into_iter()
        .zip(left)
        .filter_map(|(label, left)| Some(format!("{label} {:.0}%", left?)))
        .collect();
    (!parts.is_empty()).then(|| parts.join(" · "))
}

/// One menu row with the share of a subscription window that is left.
pub fn window_remaining(limit: &RateLimit, now: DateTime<Utc>, text: &Strings) -> String {
    let window = match limit.window_minutes {
        300 => text.five_hour,
        10_080 => text.week,
        _ => &limit.label,
    };
    let stale = limit.resets_at.is_some_and(|at| at <= now);
    let left = left_percent(limit, now);
    let mut row = format!(
        "    {window}   {}   {left:.0}% {}",
        bar(left / 100.0),
        text.left
    );
    match limit.resets_at {
        _ if stale => row.push_str(&format!(" ({})", text.stale)),
        Some(at) => {
            let local = at.with_timezone(&Local);
            let time = if local.date_naive() == now.with_timezone(&Local).date_naive() {
                local.format("%H:%M").to_string()
            } else {
                local.format("%-m/%-d %H:%M").to_string()
            };
            row.push_str(&format!(" · {} {time}", text.reset));
        }
        None => {}
    }
    row
}

pub fn cost(totals: &Totals) -> Option<String> {
    totals.cost_usd.map(|usd| {
        let marker = if totals.estimated_cost { "≈" } else { "" };
        format!("{marker}${usd:.2}")
    })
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
    fn draws_fixed_width_remaining_bars() {
        assert_eq!(bar(1.0), "██████████");
        assert_eq!(bar(0.18), "██░░░░░░░░");
        assert_eq!(bar(0.0), "░░░░░░░░░░");
        assert_eq!(bar(1.5), "██████████");
    }

    #[test]
    fn shows_what_is_left_in_each_window() {
        let text = crate::i18n::Strings::english();
        let now: DateTime<Utc> = "2026-12-18T09:00:00Z".parse().unwrap();
        let mut limit = RateLimit {
            label: "5h".into(),
            used_percent: 82.0,
            window_minutes: 300,
            resets_at: None,
        };
        assert_eq!(
            window_remaining(&limit, now, text),
            "    5-hour   ██░░░░░░░░   18% left"
        );
        limit.window_minutes = 10_080;
        limit.resets_at = Some(now - chrono::TimeDelta::minutes(1));
        assert_eq!(
            window_remaining(&limit, now, text),
            "    Weekly   ██████████   100% left (stale)"
        );
    }

    #[test]
    fn summarizes_available_windows() {
        let text = crate::i18n::Strings::english();
        assert_eq!(
            windows_summary([Some(62.0), Some(80.4)], text).as_deref(),
            Some("5-hour 62% · Weekly 80%")
        );
        assert_eq!(
            windows_summary([None, Some(87.0)], text).as_deref(),
            Some("Weekly 87%")
        );
        assert_eq!(windows_summary([None, None], text), None);
    }
}
