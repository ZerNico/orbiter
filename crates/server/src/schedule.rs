//! The Scheduler: an account follows its profile's schedule, a week of
//! hours in local time. Each hour's brush runs the bot (maybe on another profile, module or map)
//! or not; a gap doesn't either. It acts only when the hour's brush changes, so starting or
//! stopping by hand lasts until then.

use chrono::{Datelike, Timelike};

use crate::api::{Brush, ModuleKind, Schedule};

/// How often the scheduler looks (`tick`, every 5 s).
pub const EVERY: std::time::Duration = std::time::Duration::from_secs(5);
/// A schedule's hours: a week of them.
pub const WEEK: usize = 7 * 24;

/// This hour of the week in local time, Monday 00:00 the first.
pub fn this_hour() -> usize {
    let now = chrono::Local::now();
    now.weekday().num_days_from_monday() as usize * 24 + now.hour() as usize
}

/// The brush in charge at `hour`: `None` in a gap.
pub fn brush_at(schedule: &Schedule, hour: usize) -> Option<&Brush> {
    let index = (*schedule.week.get(hour)?)?;
    schedule.brushes.get(usize::try_from(index).ok()?)
}

/// Whether two hours are the same slot, so the second doesn't start anew: their
/// brushes alike but for the label, or both gaps.
pub fn same_slot(a: Option<&Brush>, b: Option<&Brush>) -> bool {
    fn key(b: &Brush) -> (bool, Option<&str>, Option<ModuleKind>, Option<u32>) {
        (b.run, b.profile.as_deref(), b.module, b.working_map)
    }
    a.map(key) == b.map(key)
}

/// The week's other hours after `hour`, in order, round past its end.
fn hours_after(hour: usize) -> impl Iterator<Item = usize> {
    (1..WEEK).map(move |h| (hour + h) % WEEK)
}

/// A brush's name: its label, else `Run <module>`, else `Off`.
pub fn name(brush: &Brush, module: ModuleKind) -> String {
    if !brush.label.trim().is_empty() {
        brush.label.trim().to_owned()
    } else if brush.run {
        format!("Run {}", brush.module.unwrap_or(module).name())
    } else {
        "Off".to_owned()
    }
}

/// Where the account is, for the status line.
pub struct Now {
    pub logged_out: bool,
    pub running: bool,
    pub online: bool,
}

/// Monday first.
pub const DAYS: [&str; 7] = ["Mon", "Tue", "Wed", "Thu", "Fri", "Sat", "Sun"];

/// When `at` is, seen from `hour`: `14:00` the same day, else `Thu 08:00`.
fn when(hour: usize, at: usize) -> String {
    let day = if at / 24 == hour / 24 && at > hour {
        String::new()
    } else {
        format!("{} ", DAYS[at / 24 % 7])
    };
    format!("{day}{:02}:00", at % 24)
}

/// The next hour after `hour` whose brush differs, if any does this week.
fn next_change(schedule: &Schedule, hour: usize) -> Option<usize> {
    let now = brush_at(schedule, hour);
    hours_after(hour).find(|&h| !same_slot(brush_at(schedule, h), now))
}

/// The next hour after `hour` that runs the bot, and its brush.
fn next_run(schedule: &Schedule, hour: usize) -> Option<(usize, &Brush)> {
    hours_after(hour).find_map(|h| brush_at(schedule, h).filter(|b| b.run).map(|b| (h, b)))
}

/// The status line (`status()`), in plain words with what comes next: `Running NPC Killer ·
/// until 14:00`, `Logged out · NPC Killer from Thu 08:00`. `applied` is the hour last applied
/// (`None` before the first, `Some(None)` a gap); `module` the profile's own.
pub fn status(
    applied: Option<&Option<Brush>>,
    schedule: &Schedule,
    hour: usize,
    module: ModuleKind,
    now: &Now,
) -> String {
    let Some(applied) = applied else {
        return "Starting…".to_owned();
    };
    if let Some(brush) = applied.as_ref().filter(|b| b.run) {
        let name = name(brush, module);
        let until = next_change(schedule, hour).map(|at| format!(" · until {}", when(hour, at)));
        let until = until.unwrap_or_default();
        return if now.online && !now.running {
            format!("Paused by hand · {name}{until}")
        } else {
            // "Running NPC Killer", not "Running Run NPC Killer".
            let running = name.strip_prefix("Run ").unwrap_or(&name);
            format!("Running {running}{until}")
        };
    }
    let state = if now.logged_out {
        "Logged out"
    } else {
        "Paused"
    };
    match next_run(schedule, hour) {
        Some((at, brush)) => format!("{state} · {} from {}", name(brush, module), when(hour, at)),
        None => format!("{state} · nothing planned"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schedule() -> Schedule {
        let mut schedule = Schedule {
            brushes: vec![
                Brush {
                    run: true,
                    module: Some(ModuleKind::NpcKiller),
                    working_map: Some(8),
                    ..Brush::default()
                },
                Brush {
                    label: "Night".into(),
                    ..Brush::default()
                },
            ],
            ..Schedule::default()
        };
        // Monday 08:00–10:00 runs, 22:00 is off.
        schedule.week[8] = Some(0);
        schedule.week[9] = Some(0);
        schedule.week[22] = Some(1);
        schedule
    }

    #[test]
    fn hours_brushes_and_names() {
        let schedule = schedule();
        assert_eq!(brush_at(&schedule, 7), None);
        let run = brush_at(&schedule, 8).unwrap();
        assert_eq!(name(run, ModuleKind::Collect), "Run NPC Killer");
        assert_eq!(
            name(brush_at(&schedule, 22).unwrap(), ModuleKind::Collect),
            "Night"
        );
        // A label alone doesn't make a new hour.
        let mut relabelled = run.clone();
        relabelled.label = "Morning".into();
        assert!(same_slot(Some(run), Some(&relabelled)));
        assert_eq!(brush_at(&schedule, WEEK), None);
    }

    #[test]
    fn status_lines_say_what_comes_next() {
        let schedule = schedule();
        let at = |logged_out, running, online| Now {
            logged_out,
            running,
            online,
        };
        let module = ModuleKind::Collect;
        let run = brush_at(&schedule, 8).cloned();
        let gap = None;
        assert_eq!(
            status(None, &schedule, 8, module, &at(false, false, false)),
            "Starting…"
        );
        assert_eq!(
            status(Some(&run), &schedule, 8, module, &at(false, true, true)),
            "Running NPC Killer · until 10:00"
        );
        assert_eq!(
            status(Some(&run), &schedule, 9, module, &at(false, false, true)),
            "Paused by hand · Run NPC Killer · until 10:00"
        );
        assert_eq!(
            status(Some(&gap), &schedule, 11, module, &at(true, false, false)),
            "Logged out · Run NPC Killer from Mon 08:00"
        );
        assert_eq!(
            status(Some(&gap), &schedule, 2, module, &at(false, false, true)),
            "Paused · Run NPC Killer from 08:00"
        );
    }
}
