//! The formation race: each formation owned is raced, the time to kill the attacker against the
//! time we last, from the damage measured in the fight and each formation's bonuses, and the
//! best taken when it beats the current one by 10%.

use crate::api::Formation;

/// Shield absorption without bonuses.
const ABSORB: f64 = 0.92;
/// A switch costs this long.
const TRANSITION_S: f64 = 1.5;
/// Lasting longer than this counts as this.
const HORIZON_S: f64 = 300.0;
/// The best must beat the current formation by this share.
pub const SWITCH_GAIN: f64 = 0.1;

/// A formation's bonuses, as shares: laser and rocket damage, shield, HP, shield penetration,
/// absorption, and the shield drained each second.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Mods {
    laser: f64,
    rocket: f64,
    shield: f64,
    hp: f64,
    pen: f64,
    absorb: f64,
    drain: f64,
}

const fn m(
    laser: f64,
    rocket: f64,
    shield: f64,
    hp: f64,
    pen: f64,
    absorb: f64,
    drain: f64,
) -> Mods {
    Mods {
        laser,
        rocket,
        shield,
        hp,
        pen,
        absorb,
        drain,
    }
}

/// The formations raced, with their bonuses; any other is Standard's.
fn mods(f: Formation) -> Option<Mods> {
    use Formation::*;
    Some(match f {
        Standard => m(0.0, 0.0, 0.0, 0.0, 0.0, 0.0, 0.0),
        Turtle => m(-0.075, -0.075, 0.1, 0.0, 0.0, 0.0, 0.0),
        Arrow => m(-0.03, 0.2, 0.0, 0.0, 0.0, 0.0, 0.0),
        Star => m(0.0, 0.25, 0.0, 0.0, 0.0, 0.0, 0.0),
        Pincer => m(0.03, 0.0, 0.0, 0.0, -0.06, 0.0, 0.0),
        DoubleArrow => m(0.0, 0.3, -0.2, 0.0, 0.1, 0.0, 0.0),
        Diamond => m(0.0, 0.0, 0.0, -0.3, 0.0, 0.0, 0.0),
        Chevron => m(0.0, 0.65, 0.0, -0.2, 0.0, 0.0, 0.0),
        Moth => m(0.0, 0.0, 0.0, 0.18, 0.17, 0.0, 0.05),
        Crab => m(0.0, 0.0, 0.0, 0.0, 0.0, 0.2, 0.0),
        Heart => m(-0.05, 0.0, 0.1, 0.19, 0.0, 0.0, 0.0),
        Barrage => m(0.0, 0.0, 0.0, 0.0, 0.0, -0.15, 0.0),
        Ring => m(-0.25, -0.2, 0.57, 0.0, 0.0, 0.0, 0.0),
        Drill => m(0.2, 0.0, -0.25, 0.0, 0.0, 0.0, 0.0),
        Veteran => m(-0.2, 0.0, -0.2, -0.2, 0.0, 0.0, 0.0),
        Dome => m(-0.5, 0.33, 0.3, 0.0, 0.0, 0.0, -0.005),
        Wheel => m(-0.2, 0.0, 0.0, 0.0, 0.0, 0.0, 0.05),
        Lance | Bat | X | Wavy => return None,
    })
}

fn mods_or_standard(f: Option<Formation>) -> Mods {
    f.and_then(mods).unwrap_or_default()
}

/// The fight as measured: ours and the attacker's HP and shield, the damage each second taken
/// (NPCs' too) and dealt (lasers, the rest), in the formations flown now.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Fight {
    pub current: Formation,
    pub hp: f64,
    pub hp_max: f64,
    pub shield: f64,
    pub shield_max: f64,
    pub dps_in: f64,
    pub laser_out: f64,
    pub other_out: f64,
    pub enemy_hp: f64,
    pub enemy_shield: f64,
    pub enemy_shield_max: f64,
    pub enemy_formation: Option<Formation>,
}

/// A formation's race: the seconds to kill and to die, and kill over die (lower is better).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Pick {
    pub formation: Formation,
    pub kill: f64,
    pub die: f64,
    pub score: f64,
}

impl Pick {
    fn new(formation: Formation, kill: f64, die: f64) -> Self {
        Self {
            formation,
            kill,
            die,
            score: kill / die.min(HORIZON_S),
        }
    }
}

/// The race's outcome: the current formation's, the best, whether every formation loses (then
/// the longest life wins), and whether to switch.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Choice {
    pub current: Pick,
    pub best: Pick,
    pub survive: bool,
    pub switch: bool,
}

/// Seconds to take `hp` and `shield` down at `dps`, `absorb` of it on the shield while it lasts,
/// the shield draining `drain` a second besides.
fn time_to_kill(hp: f64, shield: f64, dps: f64, absorb: f64, drain: f64) -> f64 {
    if dps <= 0.0 {
        return f64::INFINITY;
    }
    let absorb = absorb.clamp(0.0, 1.0);
    let hull_rate = (1.0 - absorb) * dps;
    if shield <= 0.0 {
        return hp / dps;
    }
    let shield_rate = absorb * dps + drain;
    if shield_rate <= 0.0 {
        return if hull_rate > 0.0 {
            hp / hull_rate
        } else {
            f64::INFINITY
        };
    }
    let shield_gone = shield / shield_rate;
    if hull_rate * shield_gone >= hp {
        return hp / hull_rate;
    }
    shield_gone + (hp - hull_rate * shield_gone) / dps
}

/// `f`'s race, from what was measured in the current formation.
fn race(fight: &Fight, f: Formation) -> Pick {
    let now = mods_or_standard(Some(fight.current));
    let new = mods_or_standard(Some(f));
    let enemy = mods_or_standard(fight.enemy_formation);
    let out = fight.laser_out * (1.0 + new.laser) / (1.0 + now.laser)
        + fight.other_out * (1.0 + new.rocket) / (1.0 + now.rocket);
    let kill = time_to_kill(
        fight.enemy_hp,
        fight.enemy_shield,
        out,
        ABSORB + enemy.absorb - new.pen,
        enemy.drain * fight.enemy_shield_max,
    );
    let shield = (1.0 + new.shield) / (1.0 + now.shield);
    let hp = (1.0 + new.hp) / (1.0 + now.hp);
    let die = time_to_kill(
        fight.hp.min(fight.hp_max * hp),
        fight.shield.min(fight.shield_max * shield),
        fight.dps_in,
        ABSORB + new.absorb - enemy.pen,
        new.drain * fight.shield_max * shield,
    );
    Pick::new(f, kill, die)
}

/// `a` better than `b`: the lower score; with every formation losing, the longer life, then the
/// bigger shield bonus, then the quicker kill.
fn better(a: &Pick, b: &Pick, survive: bool) -> bool {
    if !survive {
        return a.score < b.score;
    }
    if a.die != b.die {
        return a.die > b.die;
    }
    let shield = |p: &Pick| mods_or_standard(Some(p.formation)).shield;
    if shield(a) != shield(b) {
        return shield(a) > shield(b);
    }
    a.kill < b.kill
}

/// The race among the formations `owned`; none before any damage either way.
pub fn choose(fight: &Fight, owned: &[Formation], gain: f64) -> Option<Choice> {
    if fight.enemy_hp <= 0.0 || fight.dps_in <= 0.0 || fight.laser_out + fight.other_out <= 0.0 {
        return None;
    }
    let current = race(fight, fight.current);
    let mut survive = current.score > 1.0 && current.die < HORIZON_S;
    let picks: Vec<Pick> = (owned.iter().copied())
        .filter(|&f| f != fight.current && mods(f).is_some())
        .map(|f| {
            let p = race(fight, f);
            // The switch costs its transition, the current formation flown meanwhile.
            let kill = TRANSITION_S + (1.0 - TRANSITION_S / current.kill).max(0.0) * p.kill;
            let die = TRANSITION_S + (1.0 - TRANSITION_S / current.die).max(0.0) * p.die;
            Pick::new(f, kill, die)
        })
        .collect();
    survive &= picks.iter().all(|p| p.score > 1.0);
    let best = (picks.into_iter()).fold(
        current,
        |best, p| {
            if better(&p, &best, survive) { p } else { best }
        },
    );
    let switch = best.formation != current.formation
        && if survive {
            best.die >= current.die * (1.0 + gain)
        } else {
            best.score <= current.score * (1.0 - gain)
        };
    Some(Choice {
        current,
        best,
        survive,
        switch,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fight(current: Formation) -> Fight {
        Fight {
            current,
            hp: 200_000.0,
            hp_max: 200_000.0,
            shield: 200_000.0,
            shield_max: 200_000.0,
            dps_in: 10_000.0,
            laser_out: 10_000.0,
            other_out: 0.0,
            enemy_hp: 200_000.0,
            enemy_shield: 200_000.0,
            enemy_shield_max: 200_000.0,
            enemy_formation: None,
        }
    }

    #[test]
    fn time_to_kill_takes_the_shield_then_the_hull() {
        // No shield: the hull at the full rate.
        assert_eq!(time_to_kill(1000.0, 0.0, 100.0, 0.8, 0.0), 10.0);
        // 80% on a 400 shield: 5 s for it, 100 hull meanwhile, 900 left at 100 a second.
        assert_eq!(time_to_kill(1000.0, 400.0, 100.0, 0.8, 0.0), 14.0);
        // The hull goes first while the shield holds.
        assert_eq!(time_to_kill(100.0, 10_000.0, 100.0, 0.5, 0.0), 2.0);
        assert_eq!(time_to_kill(1.0, 1.0, 0.0, 0.8, 0.0), f64::INFINITY);
    }

    #[test]
    fn nothing_to_race_before_damage_both_ways() {
        let mut f = fight(Formation::Pincer);
        f.dps_in = 0.0;
        assert_eq!(choose(&f, &[Formation::Drill], SWITCH_GAIN), None);
    }

    #[test]
    fn an_empty_shield_takes_the_drill_for_its_damage() {
        // Neither shield left: DRILL's shield cut costs nothing, its 20% damage counts.
        let mut f = fight(Formation::Standard);
        (f.shield, f.shield_max, f.enemy_shield) = (0.0, 0.0, 0.0);
        f.dps_in = 5000.0;
        let owned = [Formation::Standard, Formation::Drill, Formation::Turtle];
        let c = choose(&f, &owned, SWITCH_GAIN).unwrap();
        assert!(!c.survive);
        assert_eq!(c.best.formation, Formation::Drill);
        assert!(c.switch);
        // Already in it: staying.
        f.current = Formation::Drill;
        let c = choose(&f, &owned, SWITCH_GAIN).unwrap();
        assert_eq!(c.best.formation, Formation::Drill);
        assert!(!c.switch);
        // A full shield: the cut costs more than the damage gains, under the 10% asked.
        let c = choose(&fight(Formation::Standard), &owned, SWITCH_GAIN).unwrap();
        assert!(!c.switch);
    }

    #[test]
    fn a_lost_fight_takes_the_longest_life() {
        // WHEEL drains our shield: losing anyway, STANDARD lasts longest.
        let mut f = fight(Formation::Wheel);
        f.dps_in = 30_000.0;
        f.laser_out = 1000.0;
        let owned = [Formation::Wheel, Formation::Standard, Formation::Drill];
        let c = choose(&f, &owned, SWITCH_GAIN).unwrap();
        assert!(c.survive);
        assert_eq!(c.best.formation, Formation::Standard);
        assert!(c.switch);
    }

    #[test]
    fn unknown_formations_are_not_raced() {
        let f = fight(Formation::Standard);
        let c = choose(&f, &[Formation::Lance, Formation::Bat], SWITCH_GAIN).unwrap();
        assert_eq!(c.best.formation, Formation::Standard);
        assert!(!c.switch);
    }
}
