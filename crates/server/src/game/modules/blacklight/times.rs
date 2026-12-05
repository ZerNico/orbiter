//! What the BL modules learn, kept per account across restarts: when each boss is next due per map,
//! the kill per map and the trips between the maps.

use std::collections::BTreeMap;

use super::Boss;
use crate::game::world::{Ms, World};

/// Trips and kills learnt only within these.
const TRAVEL_MAX: Ms = 300_000;
const KILL_MIN: Ms = 3000;
const KILL_MAX: Ms = 900_000;

/// What the BL modules learn, kept per account across restarts: times as epoch ms, per boss by its
/// label.
#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BlTimes {
    pub bosses: BTreeMap<String, BossTimes>,
    /// The average trip between two BL maps, "from-to".
    pub travel: BTreeMap<String, Ms>,
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct BossTimes {
    /// When the boss is next due per map; Invoke's queued respawns.
    pub next_spawn: BTreeMap<u32, i64>,
    pub respawns: BTreeMap<u32, Vec<i64>>,
    /// The average time from its spawn seen to its kill, per map.
    pub kill: BTreeMap<u32, Ms>,
}

/// A learnt average (`record`): 70% the old, 30% the new.
fn average(old: Option<Ms>, new: Ms) -> Ms {
    old.map_or(new, |o| (o as f64 * 0.7 + new as f64 * 0.3).round() as Ms)
}

/// The times as learnt, in ms since the connection started, and as kept.
#[derive(Debug, Default)]
pub(super) struct Learnt {
    /// When the boss is next due, per map; Invoke's queue of respawns.
    pub(super) next_spawn: BTreeMap<u32, Ms>,
    pub(super) respawns: BTreeMap<u32, Vec<Ms>>,
    /// The kill per map, the trips "from-to"; the trip under way (from, since); the boss seen
    /// since.
    pub(super) kill: BTreeMap<u32, Ms>,
    pub(super) travel: BTreeMap<(u32, u32), Ms>,
    pub(super) travel_from: Option<(u32, Ms)>,
    pub(super) spawn_seen: Option<Ms>,
    /// The times as kept (`None`: not read from the world yet), the clock's epoch ms at 0, and
    /// the times to save, taken by the fleet.
    stored: Option<BlTimes>,
    wall_zero: i64,
    pub(super) to_save: Option<BlTimes>,
}

impl Learnt {
    /// The times kept for the account, read once: the clock's 0 as the world has it; spawns already
    /// past dropped.
    pub(super) fn load(&mut self, world: &World, boss: Boss) {
        if self.stored.is_some() {
            return;
        }
        self.wall_zero = world.chat.wall_zero;
        let kept = world.bl_times.clone();
        let zero = self.wall_zero;
        let ms = |wall: i64| Ms::try_from(wall - zero).ok().filter(|&t| t > 0);
        if let Some(b) = kept.bosses.get(boss.label()) {
            for (&map, &wall) in &b.next_spawn {
                if let Some(t) = ms(wall) {
                    self.next_spawn.entry(map).or_insert(t);
                }
            }
            for (&map, queue) in &b.respawns {
                let queue: Vec<Ms> = queue.iter().filter_map(|&w| ms(w)).collect();
                if !queue.is_empty() {
                    self.respawns.entry(map).or_insert(queue);
                }
            }
            for (&map, &took) in &b.kill {
                self.kill.entry(map).or_insert(took);
            }
        }
        for (route, &took) in &kept.travel {
            if let Some((from, to)) = route.split_once('-')
                && let (Ok(from), Ok(to)) = (from.parse(), to.parse())
            {
                self.travel.entry((from, to)).or_insert(took);
            }
        }
        self.stored = Some(kept);
    }

    /// The times to keep, when they changed: this boss's over what was read, the other bosses' as
    /// they were.
    pub(super) fn persist(&mut self, boss: Boss) {
        let Some(stored) = &self.stored else {
            return;
        };
        let wall = |t: Ms| self.wall_zero + t as i64;
        let mut times = stored.clone();
        times.bosses.insert(
            boss.label().to_owned(),
            BossTimes {
                next_spawn: self
                    .next_spawn
                    .iter()
                    .map(|(&m, &t)| (m, wall(t)))
                    .collect(),
                respawns: (self.respawns.iter())
                    .filter(|(_, q)| !q.is_empty())
                    .map(|(&m, q)| (m, q.iter().map(|&t| wall(t)).collect()))
                    .collect(),
                kill: self.kill.clone(),
            },
        );
        for (&(from, to), &took) in &self.travel {
            times.travel.insert(format!("{from}-{to}"), took);
        }
        if times != *stored {
            self.stored = Some(times.clone());
            self.to_save = Some(times);
        }
    }

    /// The trip under way over on `map`.
    pub(super) fn trip_over(&mut self, map: u32, now: Ms) {
        if let Some((from, since)) = self.travel_from.take() {
            let took = now.saturating_sub(since);
            if from != map && took > 0 && took <= TRAVEL_MAX {
                let old = self.travel.get(&(from, map)).copied();
                self.travel.insert((from, map), average(old, took));
            }
        }
    }

    /// The boss killed on `map`, due again at `respawn`.
    pub(super) fn killed(&mut self, map: u32, respawn: Ms, now: Ms) {
        if let Some(seen) = self.spawn_seen {
            let took = now.saturating_sub(seen);
            if (KILL_MIN..=KILL_MAX).contains(&took) {
                let old = self.kill.get(&map).copied();
                self.kill.insert(map, average(old, took));
            }
        }
        self.next_spawn.insert(map, respawn);
        self.respawns.entry(map).or_default().push(respawn);
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::super::*;
    use super::*;
    use crate::game::testing::orders_of;

    #[test]
    fn times_are_kept_across_a_restart() {
        let profile = Profile::default();
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, 9000, 6000);
        w.chat.wall_zero = 1_000_000;
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(&mut w, 50, "-=[ Mindfire Behemoth ]=-", true, 9500, 6200);
        orders_of(&mut module, &w, &profile, 0);
        destroy(&mut w, 50);
        orders_of(&mut module, &w, &profile, 60_000);
        let saved = module.bl_times().expect("saved");
        let b = &saved.bosses["Behemoth"];
        assert_eq!(b.next_spawn[&306], 1_000_000 + 60_000 + RESPAWN as i64);
        assert_eq!(b.kill[&306], 60_000);
        assert!(module.bl_times().is_none(), "saved once until it changes");
        // A new run, its clock's 0 later: the spawn read back on it.
        let mut w = world(306, 1, 9000, 6000);
        w.chat.wall_zero = 1_500_000;
        w.bl_times = saved;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        orders_of(&mut module, &w, &profile, 0);
        assert_eq!(module.due(306), 60_000 + RESPAWN - 500_000);
        assert_eq!(module.learnt.kill[&306], 60_000);
        assert_eq!(average(Some(1000), 2000), 1300);
    }
}
