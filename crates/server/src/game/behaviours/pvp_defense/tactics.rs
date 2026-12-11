//! PvP Defense's decisions, pure: when to flee, when to finish off instead, when a post-fight
//! hold hands back, which portal to flee through.

use crate::api::{DefenseStyle, PvpDefenseSettings, fraction};

/// The damage race counts only after this much fighting…
pub const RACE_SETTLE_S: f64 = 5.0;
/// …measured over at least this long.
const RACE_MIN_S: f64 = 3.0;
/// Losing the race below this (time to die over time to kill): flee.
pub const FLEE_TTK_RATIO: f64 = 0.45;
/// Winning it by this: the attacker count doesn't make it flee.
pub const FIGHT_ON_TTK_RATIO: f64 = 2.0;
/// Finish off: at most this many attackers, all at or below this HP and shield, ours above
/// this.
const FINISH_MAX_ATTACKERS: usize = 1;
const FINISH_ENEMY: f64 = 0.35;
const FINISH_OWN: f64 = 0.4;
/// A hold hands back with HP (and shield, with any) at this share.
const HOLD_MIN_HP_SHIELD: f64 = 0.5;
/// The base is fled to on our own X-1 and X-8 when it is this near, or nearer than the portal.
const BASE_RANGE: f64 = 6000.0;

/// Time to die over time to kill, from the damage taken and dealt over `secs` of fighting
/// (at least 3): infinite while nothing hits us.
pub fn ttk_ratio(own: f64, taken: f64, enemy: f64, dealt: f64, secs: f64) -> f64 {
    let secs = secs.max(RACE_MIN_S);
    let (taken, dealt) = (taken / secs, dealt / secs);
    if taken <= 0.0 {
        return f64::INFINITY;
    }
    let die = own / taken;
    let kill = if dealt > 0.0 {
        enemy / dealt
    } else {
        f64::INFINITY
    };
    die / kill
}

/// Why to flee now, if at all: Flee always; Fight never; Mixed at Flee below HP, at Flee at this
/// many attackers (unless clearly winning the race), or losing the race. `ratio` is NaN while
/// not yet known.
pub fn flee_reason(
    hp: f64,
    attackers: usize,
    ratio: f64,
    s: &PvpDefenseSettings,
) -> Option<String> {
    match s.style {
        DefenseStyle::Flee => return Some("flee style".into()),
        DefenseStyle::Fight => return None,
        DefenseStyle::Mixed => {}
    }
    if hp <= fraction(s.flee_hp_percent) {
        return Some(format!("hp below {}%", s.flee_hp_percent));
    }
    let known = !ratio.is_nan();
    let many = s.flee_at_attackers > 0 && attackers >= s.flee_at_attackers as usize;
    if many && !(known && ratio >= FIGHT_ON_TTK_RATIO) {
        return Some(format!("{attackers} attackers"));
    }
    (known && ratio < FLEE_TTK_RATIO).then(|| format!("losing the damage race ({ratio:.2})"))
}

/// Fight on instead of fleeing: Finish off instead of fleeing on, one attacker near at most
/// 35% HP and shield, ours above 40%.
pub fn finish_off(attackers: usize, enemy: f64, own: f64, s: &PvpDefenseSettings) -> bool {
    s.finish_off
        && (1..=FINISH_MAX_ATTACKERS).contains(&attackers)
        && enemy <= FINISH_ENEMY
        && own >= FINISH_OWN
}

/// A post-fight hold's next step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldStep {
    Wait,
    Resume,
    Release,
}

/// Back to the fight when a hostile came back; handed back once quiet for Hold after a fight for
/// with no hostile near and HP (and the shield, with any) at half; else waiting.
pub fn hold_step(
    reengage: bool,
    quiet_s: f64,
    hp: f64,
    shield: Option<f64>,
    hostile_near: bool,
    s: &PvpDefenseSettings,
) -> HoldStep {
    if reengage {
        HoldStep::Resume
    } else if quiet_s < f64::from(s.post_fight_hold_s) || hostile_near {
        HoldStep::Wait
    } else if hp >= HOLD_MIN_HP_SHIELD && shield.is_none_or(|s| s >= HOLD_MIN_HP_SHIELD) {
        HoldStep::Release
    } else {
        HoldStep::Wait
    }
}

/// A portal to flee through.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Gate {
    pub at: (i32, i32),
    /// It leads nearer our company's home map.
    pub toward_home: bool,
}

/// The portal to flee through: the nearest toward home, else the one nearest us for its
/// distance from the chaser.
pub fn pick_gate(gates: &[Gate], here: (i32, i32), chaser: Option<(i32, i32)>) -> Option<Gate> {
    let d = |a: (i32, i32), b: (i32, i32)| f64::from(a.0 - b.0).hypot(f64::from(a.1 - b.1));
    let by = |f: &dyn Fn(&Gate) -> f64, g: &mut dyn Iterator<Item = Gate>| {
        g.min_by(|a, b| f(a).total_cmp(&f(b)))
    };
    by(
        &|g| d(g.at, here),
        &mut gates.iter().copied().filter(|g| g.toward_home),
    )
    .or_else(|| {
        let lead = |g: &Gate| d(g.at, here) - chaser.map_or(0.0, |c| d(g.at, c));
        by(&lead, &mut gates.iter().copied())
    })
}

/// Fleeing to the base on our own X-1 or X-8: it is within 6000, or nearer than the portal.
pub fn prefer_base(base: f64, portal: f64) -> bool {
    base <= BASE_RANGE.max(portal)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixed() -> PvpDefenseSettings {
        PvpDefenseSettings::default()
    }

    #[test]
    fn the_race_is_time_to_die_over_time_to_kill() {
        // 10,000 taken and 20,000 dealt over 10 s: we die in 100 s, they in 25 s.
        assert_eq!(
            ttk_ratio(100_000.0, 10_000.0, 50_000.0, 20_000.0, 10.0),
            4.0
        );
        // Nothing dealt: a race never won; nothing taken: never lost.
        assert_eq!(ttk_ratio(100_000.0, 10_000.0, 50_000.0, 0.0, 10.0), 0.0);
        assert_eq!(ttk_ratio(1.0, 0.0, 1.0, 1.0, 10.0), f64::INFINITY);
        // A short fight counts as 3 s.
        assert_eq!(
            ttk_ratio(30.0, 10.0, 30.0, 10.0, 1.0),
            ttk_ratio(30.0, 10.0, 30.0, 10.0, 3.0)
        );
    }

    #[test]
    fn mixed_flees_at_low_hp_two_attackers_or_a_lost_race() {
        let s = mixed();
        assert_eq!(flee_reason(0.5, 1, f64::NAN, &s), None);
        assert!(flee_reason(0.1, 1, f64::NAN, &s).is_some());
        assert!(flee_reason(0.5, 2, f64::NAN, &s).is_some());
        // Clearly winning: two attackers are fought.
        assert_eq!(flee_reason(0.5, 2, 2.5, &s), None);
        assert!(flee_reason(0.5, 2, 1.5, &s).is_some());
        // Losing the race alone.
        assert!(flee_reason(0.5, 1, 0.4, &s).is_some());
        assert_eq!(flee_reason(0.5, 1, 0.5, &s), None);
        // 0: never by the count.
        let s = PvpDefenseSettings {
            flee_at_attackers: 0,
            ..mixed()
        };
        assert_eq!(flee_reason(0.5, 5, f64::NAN, &s), None);
    }

    #[test]
    fn flee_flees_at_once_and_fight_never() {
        let flee = PvpDefenseSettings {
            style: DefenseStyle::Flee,
            ..mixed()
        };
        assert!(flee_reason(1.0, 1, 5.0, &flee).is_some());
        let fight = PvpDefenseSettings {
            style: DefenseStyle::Fight,
            ..mixed()
        };
        assert_eq!(flee_reason(0.01, 6, 0.01, &fight), None);
    }

    #[test]
    fn finishes_off_one_weak_attacker_while_healthy() {
        let s = mixed();
        assert!(finish_off(1, 0.3, 0.5, &s));
        assert!(!finish_off(0, 0.3, 0.5, &s));
        assert!(!finish_off(2, 0.3, 0.5, &s));
        assert!(!finish_off(1, 0.4, 0.5, &s));
        assert!(!finish_off(1, 0.3, 0.3, &s));
        let off = PvpDefenseSettings {
            finish_off: false,
            ..mixed()
        };
        assert!(!finish_off(1, 0.3, 0.5, &off));
    }

    #[test]
    fn a_hold_hands_back_once_quiet_and_half_repaired() {
        let s = mixed();
        assert_eq!(hold_step(true, 0.0, 0.1, None, true, &s), HoldStep::Resume);
        assert_eq!(hold_step(false, 19.0, 1.0, None, false, &s), HoldStep::Wait);
        assert_eq!(hold_step(false, 20.0, 1.0, None, true, &s), HoldStep::Wait);
        assert_eq!(
            hold_step(false, 20.0, 1.0, Some(0.4), false, &s),
            HoldStep::Wait
        );
        assert_eq!(
            hold_step(false, 20.0, 0.5, Some(0.5), false, &s),
            HoldStep::Release
        );
        assert_eq!(
            hold_step(false, 20.0, 0.6, None, false, &s),
            HoldStep::Release
        );
    }

    #[test]
    fn flees_toward_home_else_away_from_the_chaser() {
        let gate = |x, toward_home| Gate {
            at: (x, 0),
            toward_home,
        };
        let gates = [gate(-1000, false), gate(3000, true), gate(5000, true)];
        assert_eq!(pick_gate(&gates, (0, 0), Some((-500, 0))), Some(gates[1]));
        // None toward home: the one we lead the chaser to most.
        let gates = [gate(-1000, false), gate(1500, false)];
        assert_eq!(pick_gate(&gates, (0, 0), Some((-500, 0))), Some(gates[1]));
        assert_eq!(pick_gate(&gates, (0, 0), Some((1000, 0))), Some(gates[0]));
        assert_eq!(pick_gate(&[], (0, 0), None), None);
        assert!(prefer_base(5000.0, 1000.0));
        assert!(prefer_base(7000.0, 8000.0));
        assert!(!prefer_base(7000.0, 1000.0));
    }
}
