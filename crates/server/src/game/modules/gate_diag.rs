//! Combat diagnostics ("Log combat diagnostics" on the Galaxy Gate and Hades): inside a gate, each
//! target taken, switched from or killed, and a snapshot of the fight every second, as log lines.
//! Pure: [`Diagnostics::tick`] gives the lines.

use crate::game::geometry::{P, dist};
use crate::game::world::{Ms, Ship, World, due};

/// A snapshot at most this often.
const SNAPSHOT_EVERY: Ms = 1000;
/// NPCs this near the target are its neighbours; this near the hero, its crowd.
const CLUSTER_RADIUS: f64 = 500.0;
const CROWD_RADIUS: f64 = 600.0;

/// The target engaged: its id and name, since when, its hull share then and the hero's hull.
#[derive(Clone, Debug)]
struct Engaged {
    id: i32,
    name: String,
    since: Ms,
    hull: f64,
    hero_hp: i64,
}

#[derive(Default, Debug)]
pub struct Diagnostics {
    engaged: Option<Engaged>,
    snapshot_at: Option<Ms>,
    snapshot_hp: Option<i64>,
}

fn secs(ms: Ms) -> String {
    format!("{:.1}", ms as f64 / 1000.0)
}

impl Diagnostics {
    /// Out of the gate: the next one starts afresh.
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// This tick's lines: the target `target` now (none: nothing to fight), `repairing` or
    /// fighting, moving `how`.
    pub fn tick(
        &mut self,
        world: &World,
        target: Option<i32>,
        repairing: bool,
        how: &str,
        now: Ms,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        let Some(hero) = &world.hero else {
            return lines;
        };
        let f = |(x, y): (i32, i32)| (f64::from(x), f64::from(y));
        let here = f(hero.motion.at(now));
        let npcs = || world.ships.values().filter(|n| n.npc);
        let near = |at: P, r: f64, but: i32| {
            npcs()
                .filter(|n| n.user_id != but && dist(f(n.motion.at(now)), at) <= r)
                .count()
        };
        let crowd = near(here, CROWD_RADIUS, 0);
        let hull = |id: i32| world.ships.get(&id).map_or(1.0, Ship::hull_share);
        let described = |id: i32| {
            world.ships.get(&id).map(|n| {
                let at = f(n.motion.at(now));
                format!(
                    "{} (dist={:.0} neighbors={})",
                    n.name,
                    dist(here, at),
                    near(at, CLUSTER_RADIUS, id)
                )
            })
        };
        let stage = if repairing { "repair" } else { "fight" };
        if self.engaged.as_ref().map(|e| e.id) != target {
            if let Some(e) = self.engaged.take() {
                if world.ships.contains_key(&e.id) {
                    if let Some(to) = target.and_then(described) {
                        lines.push(format!(
                            "SWITCH {} (hp={:.0}% held={}s) → {to} stage={stage}",
                            e.name,
                            hull(e.id) * 100.0,
                            secs(now.saturating_sub(e.since)),
                        ));
                    }
                } else {
                    lines.push(format!(
                        "KILL {} in {}s heroDmg={} crowd={crowd} ({:.0}% hull when engaged)",
                        e.name,
                        secs(now.saturating_sub(e.since)),
                        (e.hero_hp - hero.hitpoints).max(0),
                        e.hull * 100.0,
                    ));
                }
            }
            if let Some(id) = target
                && let Some(npc) = world.ships.get(&id)
            {
                if !lines.iter().any(|l| l.starts_with("SWITCH")) {
                    lines.push(format!(
                        "TARGET {} stage={stage}",
                        described(id).unwrap_or_default()
                    ));
                }
                self.engaged = Some(Engaged {
                    id,
                    name: npc.name.clone(),
                    since: now,
                    hull: hull(id),
                    hero_hp: hero.hitpoints,
                });
            }
        }
        if due(self.snapshot_at, SNAPSHOT_EVERY, now) {
            self.snapshot_at = Some(now);
            let delta = self.snapshot_hp.map_or(0, |was| hero.hitpoints - was);
            self.snapshot_hp = Some(hero.hitpoints);
            let target = match target.and_then(|id| world.ships.get(&id)) {
                Some(n) => {
                    let at = f(n.motion.at(now));
                    format!(
                        "{} d={:.0} hp={:.0}% tpos=({:.0},{:.0})",
                        n.name,
                        dist(here, at),
                        hull(n.user_id) * 100.0,
                        at.0,
                        at.1
                    )
                }
                None => "none".to_owned(),
            };
            let closest = npcs()
                .map(|n| dist(here, f(n.motion.at(now))))
                .min_by(f64::total_cmp)
                .map_or_else(|| "–".to_owned(), |d| format!("{d:.0}"));
            lines.push(format!(
                "COMBAT{} hp={:.0}% Δ={delta} | target={target} | npcs={} crowd={crowd} \
                 closest={closest} | move={how} | hero=({:.0},{:.0}) spd={}",
                if repairing { " FLEE" } else { "" },
                hero.hull_share() * 100.0,
                npcs().count(),
                here.0,
                here.1,
                hero.speed,
            ));
        }
        lines
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{ShipCreateCommand, ShipInitializationCommand};

    fn world() -> World {
        with_hero(ShipInitializationCommand {
            userId: 7,
            userName: "pilot".into(),
            x: 1000,
            y: 1000,
            mapId: 3,
            speed: 300,
            hitPoints: 1000,
            hitMax: 1000,
            ..Default::default()
        })
    }

    fn npc(world: &mut World, id: i32, name: &str, x: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: name.into(),
                npc: true,
                x,
                y: 1000,
                ..Default::default()
            },
        );
        world.ships.get_mut(&id).unwrap().hull = Some((500, 1000));
    }

    #[test]
    fn targets_switches_kills_and_snapshots_are_logged() {
        let mut world = world();
        npc(&mut world, 1, "-=[ Streuner ]=-", 1300);
        npc(&mut world, 2, "-=[ Lordakia ]=-", 1500);
        let mut d = Diagnostics::default();
        let lines = d.tick(&world, Some(1), false, "orbit", 0);
        assert_eq!(
            lines[0],
            "TARGET -=[ Streuner ]=- (dist=300 neighbors=1) stage=fight"
        );
        assert!(
            lines[1].starts_with("COMBAT hp=100% Δ=0 | target=-=[ Streuner ]=- d=300 hp=50%"),
            "{}",
            lines[1]
        );
        // Within the second: nothing new.
        assert!(d.tick(&world, Some(1), false, "orbit", 500).is_empty());
        let lines = d.tick(&world, Some(2), false, "orbit", 800);
        assert_eq!(
            lines,
            [
                "SWITCH -=[ Streuner ]=- (hp=50% held=0.8s) → -=[ Lordakia ]=- (dist=500 \
              neighbors=1) stage=fight"
            ]
        );
        // Lordakia gone: killed; the hero lost 200 meanwhile.
        world.ships.remove(&2);
        world.hero.as_mut().unwrap().hitpoints = 800;
        let lines = d.tick(&world, Some(1), true, "flee", 3800);
        assert_eq!(
            lines[0],
            "KILL -=[ Lordakia ]=- in 3.0s heroDmg=200 crowd=1 (50% hull when engaged)"
        );
        assert_eq!(
            lines[1],
            "TARGET -=[ Streuner ]=- (dist=300 neighbors=0) stage=repair"
        );
        assert!(
            lines[2].starts_with("COMBAT FLEE hp=80% Δ=-200"),
            "{}",
            lines[2]
        );
    }
}
