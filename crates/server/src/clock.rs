//! Wall-clock helpers: this machine's Unix time, minutes of the day (`HH:MM`, windows that may
//! cross midnight) and the game servers' Central European time.

use chrono::{Datelike, Timelike};

/// Unix milliseconds now.
pub fn unix_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Unix seconds now.
pub fn unix_secs() -> u64 {
    chrono::Utc::now().timestamp().max(0) as u64
}

/// A minute of the day as `HH:MM`.
pub fn hhmm(minute: u32) -> String {
    format!("{:02}:{:02}", minute / 60, minute % 60)
}

/// `HH:MM` as minutes of the day.
pub fn parse_time(text: &str) -> Option<u32> {
    let (h, m) = text.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h <= 23 && m <= 59).then_some(h * 60 + m)
}

/// `minute` is in the window from `start` to `end` (minutes of the day, end exclusive), which
/// may cross midnight.
pub fn in_window(minute: u32, (start, end): (u32, u32)) -> bool {
    if start <= end {
        minute >= start && minute < end
    } else {
        minute >= start || minute < end
    }
}

/// `utc` on Central European time, the game servers' (summer time from the last Sunday of March
/// to that of October).
pub fn central_european(utc: chrono::DateTime<chrono::Utc>) -> Option<chrono::NaiveDateTime> {
    let last_sunday = |month: u32| {
        let next = if month == 12 {
            (utc.year() + 1, 1)
        } else {
            (utc.year(), month + 1)
        };
        let first = chrono::NaiveDate::from_ymd_opt(next.0, next.1, 1)?;
        let last = first.pred_opt()?;
        let back = last.weekday().num_days_from_sunday();
        Some(last - chrono::Duration::days(i64::from(back)))
    };
    let (start, end) = (last_sunday(3)?, last_sunday(10)?);
    let day = utc.date_naive();
    let summer = (day > start || (day == start && utc.hour() >= 1))
        && (day < end || (day == end && utc.hour() < 1));
    Some((utc + chrono::Duration::hours(if summer { 2 } else { 1 })).naive_utc())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_window_may_wrap_midnight() {
        assert!(in_window(18 * 60 + 30, (18 * 60, 21 * 60)));
        assert!(!in_window(21 * 60, (18 * 60, 21 * 60)));
        assert!(in_window(23 * 60, (22 * 60, 2 * 60)));
        assert!(in_window(60, (22 * 60, 2 * 60)));
        assert!(!in_window(3 * 60, (22 * 60, 2 * 60)));
    }
}
