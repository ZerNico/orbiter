//! The Auto Range Detector: the lasers' reach learnt from hits. Each
//! hit of the hero on an NPC (damage, 100 to 1200 away) moves an average of the distance (α 0.15,
//! the first sets it), overall and for the NPC; each hit of an NPC on the hero the NPC's own
//! reach. Confident after 5 hits; the radius it suggests is then the average less 30, at least
//! 200. Kept per account, saved at most once a minute when it learnt something.
//!
//! What it learnt is only shown (the NPC Killer's "Learned ranges"): nothing flies by it. Hits
//! land where the bot circles, so the average less 30 as the radius would creep down to 200.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::game::world::{Ms, World, due};

/// The average's weight for a new hit.
const ALPHA: f64 = 0.15;
/// Hits from nearer or further are not learnt from (`MIN_`/`MAX_RECORDABLE_DISTANCE`).
pub const NEAREST: f64 = 100.0;
pub const FURTHEST: f64 = 1200.0;
/// Hits before the average counts.
const CONFIDENT: u32 = 5;
/// The radius suggested: the average less this…
const MARGIN: i32 = 30;
/// …at least this.
const FLOOR: i32 = 200;
/// At most this often to disk.
const SAVE_EVERY: Ms = 60_000;

/// A hit between the hero and an NPC: the NPC's table name, how far apart, and who hit.
#[derive(Debug, Clone, PartialEq)]
pub struct Hit {
    pub npc: String,
    pub distance: f64,
    /// The hero hit the NPC (else the NPC the hero).
    pub outbound: bool,
}

/// What's learnt of one NPC: the hero's hits on it, and its on the hero.
#[derive(Serialize, Deserialize, Clone, Debug, Default, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct NpcRange {
    pub range_ema: f64,
    pub max_hit: f64,
    pub samples: u32,
    pub npc_range_ema: f64,
    pub npc_max: f64,
    pub npc_samples: u32,
}

/// One more distance into an average and a maximum.
fn learn(ema: &mut f64, max: &mut f64, samples: &mut u32, distance: f64) {
    *samples += 1;
    *ema = if *ema == 0.0 {
        distance
    } else {
        *ema * (1.0 - ALPHA) + distance * ALPHA
    };
    *max = max.max(distance);
}

/// The account's learnt ranges: overall, and by NPC.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ranges {
    pub ema: f64,
    pub max: f64,
    pub samples: u32,
    pub npcs: BTreeMap<String, NpcRange>,
    /// The hits counted when last saved or loaded.
    saved: u32,
}

impl Ranges {
    /// From what was saved: overall, the NPCs' averages weighed by their hits.
    pub fn load(npcs: BTreeMap<String, NpcRange>) -> Self {
        let samples: u32 = npcs.values().map(|n| n.samples).sum();
        let weighed: f64 = npcs
            .values()
            .map(|n| n.range_ema * f64::from(n.samples))
            .sum();
        let mut ranges = Self {
            ema: if samples > 0 {
                weighed / f64::from(samples)
            } else {
                0.0
            },
            samples,
            npcs,
            ..Self::default()
        };
        ranges.saved = ranges.total();
        ranges
    }

    /// The overall average learns from any NPC; the NPC's own record needs its name.
    pub fn learn(&mut self, hit: &Hit) {
        if !(NEAREST..=FURTHEST).contains(&hit.distance) {
            return;
        }
        if hit.outbound {
            learn(
                &mut self.ema,
                &mut self.max,
                &mut self.samples,
                hit.distance,
            );
        }
        if hit.npc.is_empty() {
            return;
        }
        let npc = self.npcs.entry(hit.npc.clone()).or_default();
        if hit.outbound {
            learn(
                &mut npc.range_ema,
                &mut npc.max_hit,
                &mut npc.samples,
                hit.distance,
            );
        } else {
            learn(
                &mut npc.npc_range_ema,
                &mut npc.npc_max,
                &mut npc.npc_samples,
                hit.distance,
            );
        }
    }

    pub fn confident(&self) -> bool {
        self.samples >= CONFIDENT
    }

    /// The radius to fight at, `fallback` until confident.
    pub fn optimal_radius(&self, fallback: i32) -> i32 {
        if self.confident() {
            (self.ema as i32 - MARGIN).max(FLOOR)
        } else {
            fallback
        }
    }

    /// The overall reach once confident.
    pub fn learned(&self) -> Option<i32> {
        self.confident().then_some(self.ema as i32)
    }

    /// The table: the most hits (both ways) first, then by name.
    pub fn view(&self) -> Vec<crate::api::LearnedRangeView> {
        let mut rows: Vec<_> = (self.npcs.iter())
            .map(|(npc, r)| crate::api::LearnedRangeView {
                npc: npc.clone(),
                hits: r.samples,
                reach: r.range_ema.round() as i32,
                max: r.max_hit.round() as i32,
                npc_hits: r.npc_samples,
                npc_reach: r.npc_range_ema.round() as i32,
                npc_max: r.npc_max.round() as i32,
            })
            .collect();
        // Stable: ties stay by name.
        rows.sort_by_key(|r| std::cmp::Reverse(r.hits + r.npc_hits));
        rows
    }

    /// Every hit learnt from, the NPCs' on the hero too.
    fn total(&self) -> u32 {
        (self.npcs.values())
            .map(|n| n.samples + n.npc_samples)
            .sum()
    }
}

/// The behaviour: the world's hits learnt from while on, dropped while off.
#[derive(Default)]
pub struct AutoRange {
    saved_at: Option<Ms>,
    /// What it learnt, for the next connection.
    kept: Option<Ranges>,
    /// What to write to the account's file, once due.
    pub to_save: Option<BTreeMap<String, NpcRange>>,
}

impl AutoRange {
    /// A new connection: what it learnt goes on, the hits not yet saved too.
    pub fn joined(&mut self, world: &mut World) {
        if let Some(kept) = self.kept.take() {
            world.ranges = kept;
        }
    }

    pub fn tick(&mut self, world: &mut World, on: bool, now: Ms) {
        let hits = std::mem::take(&mut world.hits);
        if !on {
            return;
        }
        for hit in &hits {
            world.ranges.learn(hit);
        }
        if !hits.is_empty() {
            self.kept = Some(world.ranges.clone());
        }
        if !due(self.saved_at, SAVE_EVERY, now) {
            return;
        }
        let total = world.ranges.total();
        if total == world.ranges.saved {
            return;
        }
        self.saved_at = Some(now);
        world.ranges.saved = total;
        self.to_save = Some(world.ranges.npcs.clone());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};

    fn out(npc: &str, distance: f64) -> Hit {
        Hit {
            npc: npc.into(),
            distance,
            outbound: true,
        }
    }

    #[test]
    fn learns_an_average_of_hits_in_the_band_and_suggests_it_less_the_margin() {
        let mut r = Ranges::default();
        r.learn(&out("Streuner *", 600.0));
        assert_eq!((r.ema, r.samples), (600.0, 1));
        r.learn(&out("Streuner *", 50.0));
        r.learn(&out("Streuner *", 1500.0));
        assert_eq!(r.samples, 1, "outside 100–1200: not learnt");
        r.learn(&out("Streuner *", 700.0));
        assert!((r.ema - 615.0).abs() < 1e-9);
        assert_eq!(r.max, 700.0);
        assert_eq!(r.optimal_radius(560), 560, "not confident yet");
        assert_eq!(r.learned(), None);
        for _ in 0..3 {
            r.learn(&out("Lordakia *", 615.0));
        }
        assert_eq!(r.optimal_radius(560), 585);
        assert_eq!(r.learned(), Some(615));
        // Close hits: never under 200.
        for _ in 0..200 {
            r.learn(&out("Lordakia *", 120.0));
        }
        assert_eq!(r.optimal_radius(560), 200);
    }

    #[test]
    fn an_npcs_hits_on_the_hero_are_its_own_reach_not_the_lasers() {
        let mut r = Ranges::default();
        r.learn(&Hit {
            npc: "Kristallon".into(),
            distance: 900.0,
            outbound: false,
        });
        assert_eq!(r.samples, 0);
        let k = &r.npcs["Kristallon"];
        assert_eq!(
            (k.npc_range_ema, k.npc_max, k.npc_samples),
            (900.0, 900.0, 1)
        );
    }

    #[test]
    fn loaded_the_overall_average_is_the_npcs_weighed_by_their_hits() {
        let npcs = BTreeMap::from([
            (
                "A".to_owned(),
                NpcRange {
                    range_ema: 600.0,
                    samples: 3,
                    ..NpcRange::default()
                },
            ),
            (
                "B".to_owned(),
                NpcRange {
                    range_ema: 400.0,
                    samples: 1,
                    npc_samples: 2,
                    ..NpcRange::default()
                },
            ),
        ]);
        let r = Ranges::load(npcs);
        assert_eq!((r.ema, r.samples, r.saved), (550.0, 4, 6));
    }

    #[test]
    fn learns_only_while_on_and_saves_at_most_once_a_minute_when_changed() {
        let mut world = World::default();
        let mut auto = AutoRange::default();
        world.hits.push(out("A", 500.0));
        auto.tick(&mut world, false, 0);
        assert!(world.hits.is_empty() && world.ranges.samples == 0);
        world.hits.push(out("A", 500.0));
        auto.tick(&mut world, true, 0);
        assert_eq!(world.ranges.samples, 1);
        assert!(auto.to_save.take().is_some());
        world.hits.push(out("A", 500.0));
        auto.tick(&mut world, true, 59_999);
        assert!(auto.to_save.is_none(), "not a minute yet");
        auto.tick(&mut world, true, 60_000);
        assert_eq!(auto.to_save.take().map(|n| n["A"].samples), Some(2));
        auto.tick(&mut world, true, 200_000);
        assert!(auto.to_save.is_none(), "nothing new");
    }

    #[test]
    fn the_overall_average_learns_from_a_nameless_npc_too() {
        let mut r = Ranges::default();
        r.learn(&out("", 500.0));
        assert_eq!(r.samples, 1);
        assert!(r.npcs.is_empty());
    }

    #[test]
    fn what_it_learnt_goes_on_on_the_next_connection() {
        let mut world = World::default();
        let mut auto = AutoRange::default();
        world.hits.push(out("A", 500.0));
        auto.tick(&mut world, true, 0);
        world.hits.push(out("A", 500.0));
        auto.tick(&mut world, true, 1000);
        // A new connection's world, loaded from the file saved after the first hit.
        let mut next = World {
            ranges: Ranges::load(auto.to_save.take().unwrap()),
            ..World::default()
        };
        auto.joined(&mut next);
        assert_eq!(next.ranges.npcs["A"].samples, 2);
        auto.tick(&mut next, true, 61_000);
        assert_eq!(auto.to_save.map(|n| n["A"].samples), Some(2));
    }

    #[test]
    fn the_world_keeps_hits_between_the_hero_and_npcs_with_their_distance() {
        use orbiter_protocol::*;
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            x: 1000,
            y: 1000,
            ..Default::default()
        });
        for (id, npc) in [(20, true), (30, false)] {
            spawn(
                &mut world,
                ShipCreateCommand {
                    userId: id,
                    userName: "-=[ Streuner ]=- 12".into(),
                    npc,
                    x: 1600,
                    y: 1000,
                    ..Default::default()
                },
            );
        }
        let hit = |attacker, victim, damage| {
            Message::AttackHitCommand(AttackHitCommand {
                attackerId: attacker,
                victimId: victim,
                damage,
                ..Default::default()
            })
        };
        for m in [
            hit(1, 20, 100),
            hit(20, 1, 50),
            hit(1, 20, 0),
            hit(1, 30, 100),
            hit(20, 30, 9),
        ] {
            world.apply(&m, 0);
        }
        assert_eq!(
            world.hits,
            [
                Hit {
                    npc: "-=[ Streuner ]=- *".into(),
                    distance: 600.0,
                    outbound: true
                },
                Hit {
                    npc: "-=[ Streuner ]=- *".into(),
                    distance: 600.0,
                    outbound: false
                },
            ]
        );
    }

    #[test]
    fn the_table_has_the_most_hits_first_then_by_name() {
        let mut r = Ranges::default();
        let theirs = |npc: &str, distance| Hit {
            npc: npc.into(),
            distance,
            outbound: false,
        };
        r.learn(&out("Lordakia", 500.0));
        r.learn(&theirs("Streuner", 300.0));
        r.learn(&theirs("Streuner", 700.0));
        r.learn(&out("Boss Streuner", 600.0));
        r.learn(&theirs("Boss Streuner", 400.0));
        let rows = r.view();
        let names: Vec<_> = rows.iter().map(|r| r.npc.as_str()).collect();
        assert_eq!(names, ["Boss Streuner", "Streuner", "Lordakia"]);
        let s = &rows[1];
        assert_eq!(
            (s.hits, s.npc_hits, s.npc_reach, s.npc_max),
            (0, 2, 360, 700)
        );
    }
}
