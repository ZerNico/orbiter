//! The field gates of Behemoth and Invoke: a field flooded with Impulse or Attend is cleared before
//! the boss, and the Impulse to shoot while it is.

use super::{ATTEND, Blacklight, Boss, IMPULSE, drop_range};
use crate::api::{BlSettings, Profile};
use crate::game::geometry::{Nearest, distance};
use crate::game::modules::quest::bare;
use crate::game::pathfinder::Area;
use crate::game::world::{Ms, Ship, World, due, secs};

/// An Impulse held is given up for the nearest only when that one is this much nearer.
const REPICK_CLOSER_BY: f64 = 100.0;
/// A field gate given up isn't started again for this long.
const REARM: Ms = 60_000;

/// What the field gate clears first.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) enum Clearing {
    Impulse,
    Attend,
}

impl Clearing {
    /// Its NPCs' name in the log.
    fn name(self) -> &'static str {
        match self {
            Clearing::Impulse => "Impulse",
            Clearing::Attend => "Attend",
        }
    }
}

/// A field gate's settings: clearing starts above `above` NPCs and ends at `target`, unless
/// `help` players are around; a stint past `stint` (0: none) is given up.
struct Limits {
    above: u32,
    target: u32,
    help: u32,
    stint: Ms,
}

/// One field gate: clearing since; given up at, after which it won't start again for a minute.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Gate {
    since: Option<Ms>,
    gave_up_at: Option<Ms>,
}

impl Gate {
    /// `update`: enough players around ends it; while clearing, down to the target or past the
    /// longest stint (0: none) ends it, the latter given up for a minute; else above the limit
    /// starts it.
    fn update(
        &mut self,
        label: &str,
        what: Clearing,
        count: usize,
        players: u32,
        limits: Limits,
        now: Ms,
    ) -> bool {
        let Limits {
            above,
            target,
            help,
            stint,
        } = limits;
        let what = what.name();
        if players >= help {
            if self.since.take().is_some() {
                tracing::info!(
                    "black light: {label}: enough players around ({players}) - boss priority restored."
                );
            }
            return false;
        }
        if let Some(since) = self.since {
            if count <= target as usize {
                tracing::info!(
                    "black light: {label}: {what} field back under control ({count}) - boss priority restored."
                );
                self.since = None;
            } else if stint > 0 && now.saturating_sub(since) >= stint {
                tracing::info!(
                    "black light: {label}: still {count} {what} after {}s - giving up on clearing and returning to the boss. Raise the clear-down-to setting if this repeats.",
                    stint / 1000
                );
                self.since = None;
                self.gave_up_at = Some(now);
            }
            return self.since.is_some();
        }
        if count <= above as usize || !due(self.gave_up_at, REARM, now) {
            return false;
        }
        tracing::info!(
            "black light: {label}: {what} field flooded ({count}, {players} players) - clearing before the boss."
        );
        self.since = Some(now);
        true
    }
}

/// The field gates (Impulse, Attend), what they clear this tick, and the Impulse finished before
/// the Attend.
#[derive(Debug, Default)]
pub(super) struct Field {
    impulse: Gate,
    attend: Gate,
    pub(super) clearing: Option<Clearing>,
    finishing: bool,
}

impl Blacklight {
    /// The field gates: Behemoth's Impulse gate, then its Attend gate; Invoke's Impulse gate. With
    /// Finish Impulse before Attend, the Impulse left once their gate is down to its target are
    /// finished while the Attend are cleared or Behemoth is up.
    pub(super) fn field_gate(
        &mut self,
        world: &World,
        s: &BlSettings,
        map: u32,
        now: Ms,
    ) -> Option<Clearing> {
        let impulse = self.in_field(world, s, map, &[IMPULSE], now).len();
        let attend = self.in_field(world, s, map, &[ATTEND], now).len();
        let players = self.players(world, s, map, now);
        let label = self.boss.label();
        let gate = match self.boss {
            Boss::Strokelight => None,
            Boss::Invoke => {
                let i = &s.invoke;
                let limits = Limits {
                    above: i.max_impulse_in_field,
                    target: i.impulse_clear_target,
                    help: i.players_to_share_clearing,
                    stint: 0,
                };
                let gate = &mut self.field.impulse;
                (gate.update(label, Clearing::Impulse, impulse, players, limits, now))
                    .then_some(Clearing::Impulse)
            }
            Boss::Behemoth => {
                let b = &s.behemoth;
                let stint = secs(b.max_clearing_s);
                let help = b.players_to_share_clearing;
                let was = self.field.impulse.since.is_some();
                let limits = Limits {
                    above: b.max_impulse_in_field,
                    target: b.impulse_clear_target,
                    help,
                    stint,
                };
                let gate = &mut self.field.impulse;
                if gate.update(label, Clearing::Impulse, impulse, players, limits, now) {
                    self.field.finishing = false;
                    return self.set_clearing(Some(Clearing::Impulse));
                }
                if was {
                    self.field.finishing = b.finish_impulse_before_attend
                        && impulse <= b.impulse_clear_target as usize
                        && players < help;
                    if self.field.finishing {
                        tracing::info!(
                            "black light: {label}: Impulse down to {impulse} - finishing them before the Attend"
                        );
                    }
                }
                let limits = Limits {
                    above: b.max_attend_in_field,
                    target: b.attend_clear_target,
                    help,
                    stint,
                };
                let gate = &mut self.field.attend;
                let attend_gate =
                    gate.update(label, Clearing::Attend, attend, players, limits, now);
                if self.field.finishing {
                    if !b.finish_impulse_before_attend || players >= help {
                        self.field.finishing = false;
                    } else if impulse == 0 {
                        self.field.finishing = false;
                        tracing::info!(
                            "black light: {label}: Impulse finished - the Attend are next"
                        );
                    } else if attend_gate || self.boss_ship(world, now).is_some() {
                        return self.set_clearing(Some(Clearing::Impulse));
                    }
                }
                attend_gate.then_some(Clearing::Attend)
            }
        };
        self.set_clearing(gate)
    }

    fn set_clearing(&mut self, gate: Option<Clearing>) -> Option<Clearing> {
        self.field.clearing = gate;
        gate
    }

    /// The Impulse to shoot while the field is cleared of them: the one held while within its
    /// radius and the drop buffer, else the nearest; after the re-pick seconds on one, the nearest
    /// takes over if it's at least 100 nearer.
    pub(super) fn clearing_impulse(
        &mut self,
        world: &World,
        profile: &Profile,
        areas: &[Area],
        map: u32,
        now: Ms,
    ) -> Option<i32> {
        let s = &profile.blacklight;
        let here = world.hero_at(now)?;
        let ok = |n: &Ship| {
            n.npc
                && bare(&n.name) == IMPULSE
                && !self.strokelight.skipped.contains_key(&n.user_id)
                && self.kill.eligible(world, profile, n, areas, now)
        };
        let away = |n: &Ship| distance(here, n.motion.at(now));
        let nearest = (self.in_field(world, s, map, &[IMPULSE], now).into_iter())
            .filter(|n| ok(n))
            .nearest(here, |n| n.motion.at(now));
        let held = (self.held_impulse)
            .and_then(|(id, since)| world.ships.get(&id).filter(|n| ok(n)).map(|n| (n, since)))
            .filter(|(n, _)| away(n) <= drop_range(profile, n));
        let repick = secs(s.invoke.impulse_repick_s);
        let pick = match (held, nearest) {
            (Some((h, since)), Some(n))
                if repick > 0
                    && n.user_id != h.user_id
                    && now.saturating_sub(since) >= repick
                    && away(h) - away(n) >= REPICK_CLOSER_BY =>
            {
                Some((n.user_id, now))
            }
            (Some((h, since)), _) => Some((h.user_id, since)),
            (None, Some(n)) => Some((n.user_id, now)),
            (None, None) => None,
        };
        self.held_impulse = pick;
        pick.map(|(id, _)| id)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::super::*;
    use super::*;
    use crate::game::testing::orders_of;

    #[test]
    fn a_gate_given_up_rearms_after_a_minute() {
        let mut gate = Gate::default();
        let go = |g: &mut Gate, count, players, now| {
            let limits = Limits {
                above: 15,
                target: 8,
                help: 2,
                stint: 60_000,
            };
            g.update("B", Clearing::Attend, count, players, limits, now)
        };
        assert!(!go(&mut gate, 15, 0, 0));
        assert!(go(&mut gate, 16, 0, 0));
        assert!(go(&mut gate, 12, 0, 59_000));
        // The stint's cap: given up, not again for 60 s.
        assert!(!go(&mut gate, 12, 0, 60_000));
        assert!(!go(&mut gate, 20, 0, 100_000));
        assert!(go(&mut gate, 20, 0, 120_000));
        // Down to the target, or enough players: over.
        assert!(!go(&mut gate, 8, 0, 121_000));
        assert!(go(&mut gate, 20, 0, 122_000));
        assert!(!go(&mut gate, 20, 2, 123_000));
    }

    #[test]
    fn behemoth_finishes_the_impulse_before_the_attend() {
        let mut profile = Profile::default();
        let b = &mut profile.blacklight.behemoth;
        (b.max_impulse_in_field, b.impulse_clear_target) = (3, 1);
        (b.max_attend_in_field, b.attend_clear_target) = (2, 0);
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        for i in 0..4 {
            ship(
                &mut w,
                70 + i,
                "-=[ Impulse II ]=-",
                true,
                CENTRE.0 + 100,
                CENTRE.1,
            );
        }
        for i in 0..3 {
            ship(
                &mut w,
                80 + i,
                "-=[ Attend IX ]=-",
                true,
                CENTRE.0 - 100,
                CENTRE.1,
            );
        }
        orders_of(&mut module, &w, &profile, 0);
        assert_eq!(module.field.clearing, Some(Clearing::Impulse));
        // Down to the target: the one left is finished first, then the Attend.
        for i in 0..3 {
            w.ships.remove(&(70 + i));
        }
        orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(module.field.clearing, Some(Clearing::Impulse));
        orders_of(&mut module, &w, &profile, 2500);
        assert_eq!(module.kill.target(), Some(73));
        w.ships.remove(&73);
        orders_of(&mut module, &w, &profile, 3000);
        assert_eq!(module.field.clearing, Some(Clearing::Attend));
        // Off: the Attend at once.
        profile.blacklight.behemoth.finish_impulse_before_attend = false;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        for i in 0..4 {
            ship(
                &mut w,
                70 + i,
                "-=[ Impulse II ]=-",
                true,
                CENTRE.0 + 100,
                CENTRE.1,
            );
        }
        orders_of(&mut module, &w, &profile, 0);
        for i in 0..3 {
            w.ships.remove(&(70 + i));
        }
        orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(module.field.clearing, Some(Clearing::Attend));
    }

    #[test]
    fn only_players_at_the_spot_share_the_clearing() {
        let profile = Profile::default();
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        for i in 0..16 {
            ship(
                &mut w,
                100 + i,
                "-=[ Attend IX ]=-",
                true,
                CENTRE.0,
                CENTRE.1 + 300,
            );
        }
        ship(&mut w, 900, "Far", false, CENTRE.0 + 3000, CENTRE.1);
        ship(&mut w, 901, "Farther", false, CENTRE.0 - 3000, CENTRE.1);
        orders_of(&mut module, &w, &profile, 0);
        assert_eq!(module.field.clearing, Some(Clearing::Attend));
    }

    #[test]
    fn a_flooded_field_is_cleared_before_behemoth() {
        let profile = Profile::default();
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(
            &mut w,
            50,
            "-=[ Mindfire Behemoth ]=-",
            true,
            CENTRE.0 + 50,
            CENTRE.1,
        );
        for i in 0..16 {
            ship(
                &mut w,
                100 + i,
                "-=[ Attend IX ]=-",
                true,
                CENTRE.0 + 10 * i,
                CENTRE.1 + 300,
            );
        }
        let o = orders_of(&mut module, &w, &profile, 0);
        let target = aimed(&o).expect("fights");
        assert!((100..116).contains(&target));
        // The Attend by Behemoth, the ship in its reach: dragged out.
        assert!(module.status.starts_with("Dragging"));
        assert!(distance(o.move_to.expect("drags"), (CENTRE.0 + 50, CENTRE.1)) > 1300.0);
        // Down to 8: Behemoth again.
        for i in 0..8 {
            w.ships.remove(&(100 + i));
        }
        orders_of(&mut module, &w, &profile, 1000);
        let o = orders_of(&mut module, &w, &profile, 2000);
        assert_eq!(aimed(&o), Some(50));
        assert_eq!(module.field.clearing, None);
        // Two players helping: no clearing.
        for i in 0..8 {
            ship(
                &mut w,
                100 + i,
                "-=[ Attend IX ]=-",
                true,
                CENTRE.0,
                CENTRE.1 + 300,
            );
        }
        ship(&mut w, 900, "Friend", false, CENTRE.0, CENTRE.1);
        ship(&mut w, 901, "Other", false, CENTRE.0, CENTRE.1);
        let o = orders_of(&mut module, &w, &profile, 3000);
        assert_eq!(aimed(&o), Some(50));
        assert_eq!(module.field.clearing, None);
    }

    #[test]
    fn an_impulse_is_held_in_range_and_the_nearest_takes_over_after_the_repick() {
        let mut profile = Profile::default();
        flooded(&mut profile);
        profile.blacklight.invoke.gather_circle_radius = 0;
        let mut module = Blacklight::new(Boss::Invoke, 1);
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(
            &mut w,
            70,
            "-=[ Impulse II ]=-",
            true,
            CENTRE.0 + 200,
            CENTRE.1,
        );
        ship(
            &mut w,
            71,
            "-=[ Impulse II ]=-",
            true,
            CENTRE.0 - 500,
            CENTRE.1,
        );
        assert_eq!(aimed(&orders_of(&mut module, &w, &profile, 0)), Some(70));
        // The other now 300 nearer: held until the re-pick's 2 s are up.
        w.hero.as_mut().unwrap().motion =
            crate::game::world::Motion::still(CENTRE.0 - 300, CENTRE.1);
        assert_eq!(aimed(&orders_of(&mut module, &w, &profile, 1000)), Some(70));
        orders_of(&mut module, &w, &profile, 2500);
        assert_eq!(module.held_impulse, Some((71, 2500)));
        orders_of(&mut module, &w, &profile, 4000);
        assert_eq!(module.kill.target(), Some(71));
        // 0: kept until it leaves its radius and the drop buffer (600 + 120).
        profile.blacklight.invoke.impulse_repick_s = 0;
        let mut module = Blacklight::new(Boss::Invoke, 1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        module.held_impulse = Some((70, 0));
        assert_eq!(aimed(&orders_of(&mut module, &w, &profile, 5000)), Some(70));
        w.ships.get_mut(&70).unwrap().motion =
            crate::game::world::Motion::still(CENTRE.0 + 450, CENTRE.1);
        orders_of(&mut module, &w, &profile, 6000);
        orders_of(&mut module, &w, &profile, 7500);
        assert_eq!(module.kill.target(), Some(71));
    }
}
