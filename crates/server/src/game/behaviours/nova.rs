//! Nova Rotation: when the equipped N.O.V.A. captain's energy falls
//! to the swap level (or none is equipped), the captains are asked for if the list is a minute
//! old, then the rotation's best ready one is equipped: the lowest priority, then the most
//! energy, with at least the minimum energy. With none ready, a drained captain is taken off.

use crate::api::Profile;
use crate::game::bot::{NovaOrder, Orders};
use crate::game::world::{Ms, World};

/// Between two swaps (or asks).
const COOLDOWN: Ms = 5000;
/// The captains asked for again when older than this.
const STALE: Ms = 60_000;
/// A new captain needs this many percent over the swap level.
const HYSTERESIS: u32 = 10;

#[derive(Default)]
pub struct NovaRotation {
    next_swap: Ms,
    fetched_at: Option<Ms>,
    changes: u32,
}

impl NovaRotation {
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let s = &profile.behaviours.nova;
        if !s.enabled {
            return;
        }
        // A change confirmed: the captains asked for again at once.
        if world.nova.changes != self.changes {
            self.changes = world.nova.changes;
            self.fetched_at = Some(now);
            orders.nova = Some(NovaOrder::Roster);
            return;
        }
        if now < self.next_swap {
            return;
        }
        let active = (world.nova.equipped != 0)
            .then(|| world.nova.captains.get(&world.nova.equipped))
            .flatten();
        // The energy the server last said, else the list's.
        let (energy, max) = (world.nova.energy)
            .or(active.map(|c| (c.energy, c.max_energy)))
            .unwrap_or((0, 0));
        let low = max <= 0
            || i64::from(energy) * 100 / i64::from(max) <= i64::from(s.swap_energy_percent);
        if active.is_some() && !low {
            return;
        }
        if self.fetched_at.is_none_or(|at| now > at + STALE) {
            self.fetched_at = Some(now);
            self.next_swap = now + COOLDOWN;
            orders.nova = Some(NovaOrder::Roster);
            return;
        }
        let need = i64::from(s.min_energy_percent.max(s.swap_energy_percent + HYSTERESIS));
        let best = (s.captains.iter())
            .filter(|(_, row)| row.enabled)
            .filter_map(|(id, row)| {
                let id: i32 = id.parse().ok()?;
                let captain = world.nova.captains.get(&id)?;
                (id != world.nova.equipped
                    && captain.max_energy > 0
                    && i64::from(captain.energy) * 100 / i64::from(captain.max_energy) >= need)
                    .then_some((row.priority, -captain.energy, id))
            })
            .min();
        match best {
            Some((_, _, id)) => {
                let to = &world.nova.captains[&id];
                tracing::info!(
                    "nova: swapping captain: {} -> {} ({}/{})",
                    active.map_or("none".to_owned(), |c| format!(
                        "{} ({energy}/{max})",
                        c.name
                    )),
                    to.name,
                    to.energy,
                    to.max_energy
                );
                orders.nova = Some(NovaOrder::Toggle(id));
                self.next_swap = now + COOLDOWN;
            }
            None if active.is_some() && (energy <= 0 || max <= 0) => {
                tracing::info!(
                    "nova: taking off drained captain {} ({energy}/{max}), none ready",
                    active.map_or("", |c| &c.name)
                );
                orders.nova = Some(NovaOrder::Toggle(world.nova.equipped));
                self.next_swap = now + COOLDOWN;
            }
            None => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::CaptainRow;
    use crate::game::world::{Captain, Nova};

    fn captain(energy: i32) -> Captain {
        Captain {
            name: format!("c{energy}"),
            energy,
            max_energy: 100,
            perks: vec![],
        }
    }

    #[test]
    fn swaps_a_low_captain_for_the_best_ready_one() {
        let mut profile = Profile::default();
        let nova = &mut profile.behaviours.nova;
        nova.enabled = true;
        for (id, priority) in [("1", 0), ("2", 1), ("3", 1), ("4", 0)] {
            let row = CaptainRow {
                enabled: id != "4",
                priority,
            };
            nova.captains.insert(id.into(), row);
        }
        let mut world = World {
            nova: Nova {
                captains: [
                    (1, captain(50)),
                    (2, captain(85)),
                    (3, captain(95)),
                    (4, captain(100)),
                ]
                .into_iter()
                .collect(),
                equipped: 1,
                ..Nova::default()
            },
            ..World::default()
        };
        let mut rotation = NovaRotation::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            rotation.tick(world, &profile, now, &mut orders);
            orders.nova
        };
        // Energy enough: nothing.
        assert_eq!(tick(&world, 0), None);
        // Low: the list asked for, then the best ready one (3: 2 has less energy, 4 is off).
        world.nova.energy = Some((20, 100));
        assert_eq!(tick(&world, 1000), Some(NovaOrder::Roster));
        assert_eq!(tick(&world, 3000), None);
        assert_eq!(tick(&world, 6000), Some(NovaOrder::Toggle(3)));
        // None ready and drained: taken off.
        world.nova.captains.insert(2, captain(10));
        world.nova.captains.insert(3, captain(10));
        world.nova.energy = Some((0, 100));
        assert_eq!(tick(&world, 11_000), Some(NovaOrder::Toggle(1)));
    }
}
