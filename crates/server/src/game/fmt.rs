//! Numbers, durations and item names as the pages and logs write them.

use super::world::Ms;

/// `1,234,567`.
pub fn thousands(v: i64) -> String {
    let digits = v.unsigned_abs().to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    if v < 0 { format!("-{out}") } else { out }
}

/// Seconds in words: `1d 4h 51m`, `2h 17m`, `8m 41s`, `12s`.
pub fn left(s: i64) -> String {
    let s = s.max(0);
    let (d, h, m, sec) = (s / 86_400, s % 86_400 / 3600, s % 3600 / 60, s % 60);
    if d > 0 {
        format!("{d}d {h}h {m}m")
    } else if h > 0 {
        format!("{h}h {m}m")
    } else if m > 0 {
        format!("{m}m {sec}s")
    } else {
        format!("{sec}s")
    }
}

/// [`left`], with `–` for none left.
pub fn dur(secs: i64) -> String {
    if secs <= 0 { "–".into() } else { left(secs) }
}

/// `–` for nothing.
pub fn dash(v: Option<String>) -> String {
    v.unwrap_or_else(|| "–".into())
}

/// The first letter upper case.
pub fn capital(s: &str) -> String {
    let mut c = s.chars();
    c.next()
        .map_or_else(String::new, |f| f.to_uppercase().chain(c).collect())
}

/// An item's icon (`item/<loot id>`, under `/api/icons/`).
pub fn icon(loot: &str) -> String {
    format!("item/{loot}")
}

/// `UCB-100` for `ammunition_laser_ucb-100`, `1HBOOSTER-CD` for
/// `recipe_blueprint-1hbooster-cd`: the client's item id past its category.
pub fn item_name(loot: &str) -> String {
    let past = loot.rsplit('_').next().unwrap_or(loot);
    past.strip_prefix("blueprint-")
        .unwrap_or(past)
        .to_uppercase()
}

/// `12s ago`, `4m ago`, `3h ago`, `2d ago`: the largest unit.
pub fn ago(at: Ms, now: Ms) -> String {
    let s = (now.saturating_sub(at) / 1000) as i64;
    let (n, unit) = match s {
        ..60 => (s, "s"),
        60..3600 => (s / 60, "m"),
        3600..86_400 => (s / 3600, "h"),
        _ => (s / 86_400, "d"),
    };
    format!("{n}{unit} ago")
}

/// `just now` under a minute, else to the minute: `2m ago`, `1h 5m ago`, as the Events window
/// words it.
pub fn ago_minutes(ms: u64) -> String {
    match (ms / 1000) as i64 {
        s if s < 60 => "just now".into(),
        s => format!("{} ago", dur(s - s % 60).trim_end_matches(" 0s")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_take_commas_and_durations_their_two_largest_units() {
        assert_eq!(thousands(-1_234_567), "-1,234,567");
        assert_eq!(thousands(999), "999");
        assert_eq!(left(97_860), "1d 3h 11m");
        assert_eq!(left(125), "2m 5s");
        assert_eq!(dur(0), "–");
        assert_eq!(capital("élan"), "Élan");
        assert_eq!(item_name("ammunition_laser_ucb-100"), "UCB-100");
        assert_eq!(item_name("recipe_blueprint-1hbooster-cd"), "1HBOOSTER-CD");
        assert_eq!(ago(0, 125_000), "2m ago");
        assert_eq!(ago_minutes(30_000), "just now");
        assert_eq!(ago_minutes(3_930_000), "1h 5m ago");
    }

    #[test]
    fn numbers_and_times_are_worded() {
        assert_eq!(thousands(4_843_345_504), "4,843,345,504");
        assert_eq!(thousands(-1200), "-1,200");
        assert_eq!(thousands(999), "999");
        assert_eq!(left(521), "8m 41s");
        assert_eq!(left(8220), "2h 17m");
        assert_eq!(left(103_860), "1d 4h 51m");
    }
}
