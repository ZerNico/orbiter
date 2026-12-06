//! Avoid NPCs: the NPCs listed (by the NPC table's key) are kept away from. Every route goes
//! around them, the distance off where each is and where it's heading ([`areas`], in the
//! pathfinder's obstacles); they're never fought, nor what lies within that distance of them
//! chased. One that comes within the distance anyway is moved away from, as Crowd Avoidance
//! does, until it's out of reach, the map changes or 20 s pass. Never while jumping.

use super::crowd::Flee;
use crate::api::Profile;
use crate::game::bot::Orders;
use crate::game::geometry::{Nearest, distance};
use crate::game::modules::npc_killer::npc_key;
use crate::game::pathfinder::Area;
use crate::game::world::{Ms, Ship, World};

/// Moved away this far past the distance.
const PAST: f64 = 500.0;

/// Whether the behaviour keeps away from an NPC of this name.
pub fn avoids(profile: &Profile, name: &str) -> bool {
    let settings = &profile.behaviours.avoid_npcs;
    settings.enabled && settings.npcs.contains(&npc_key(name))
}

/// The NPCs kept away from now.
fn avoided<'w>(world: &'w World, profile: &'w Profile) -> impl Iterator<Item = &'w Ship> {
    (world.ships.values()).filter(|s| s.npc && avoids(profile, &s.name))
}

/// What's flown around: the distance off where each NPC kept away from is and is heading.
pub fn areas(world: &World, profile: &Profile) -> Vec<Area> {
    let r = f64::from(profile.behaviours.avoid_npcs.distance);
    (avoided(world, profile))
        .flat_map(|s| [s.motion.from, s.motion.to])
        .map(|(x, y)| Area::Circle {
            x: f64::from(x),
            y: f64::from(y),
            r,
        })
        .collect()
}

/// Whether `at` lies within the distance of an NPC kept away from: nothing there is chased.
pub fn near_avoided(world: &World, profile: &Profile, at: (i32, i32)) -> bool {
    let settings = &profile.behaviours.avoid_npcs;
    settings.enabled && areas(world, profile).iter().any(|a| a.contains(as_f(at)))
}

fn as_f((x, y): (i32, i32)) -> (f64, f64) {
    (f64::from(x), f64::from(y))
}

#[derive(Default)]
pub struct AvoidNpcs {
    flee: Option<Flee>,
}

impl AvoidNpcs {
    /// After the module: `true` while it moves the hero away (its move replaces the module's).
    /// Not while the module jumps through a portal, nor mid-jump.
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        let settings = &profile.behaviours.avoid_npcs;
        let here = world.hero_at(now);
        let (Some(here), true) = (here, settings.enabled) else {
            self.flee = None;
            return false;
        };
        if orders.jump || world.jumping_from.is_some() {
            self.flee = None;
            return false;
        }
        let reach = f64::from(settings.distance);
        let nearest = (avoided(world, profile))
            .filter(|s| distance(here, s.motion.at(now)) < reach)
            .nearest(here, |s| s.motion.at(now));
        if let Some(flee) = &self.flee {
            if nearest.is_some() && flee.going(world, here, now) {
                orders.move_to = Some(flee.to);
                return true;
            }
            self.flee = None;
        }
        let Some(npc) = nearest else {
            return false;
        };
        let at = npc.motion.at(now);
        let flee = Flee::away(world, at, here, reach + PAST, now);
        tracing::info!(
            "avoid npcs: {} {:.0} away, moving away",
            npc.name.trim(),
            distance(here, at)
        );
        orders.move_to = Some(flee.to);
        self.flee = Some(flee);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{ShipCreateCommand, ShipInitializationCommand};

    const BATTLERAY: &str = "-=[ Battleray ]=-";

    fn world_with(npc_x: i32) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 5,
            factionId: 1,
            x: 5000,
            y: 5000,
            ..Default::default()
        });
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                userName: BATTLERAY.into(),
                npc: true,
                x: npc_x,
                y: 5000,
                ..Default::default()
            },
        );
        world
    }

    fn on() -> Profile {
        let mut profile = Profile::default();
        profile.behaviours.avoid_npcs.enabled = true;
        profile.behaviours.avoid_npcs.npcs = vec![npc_key(BATTLERAY)];
        profile
    }

    #[test]
    fn a_listed_npc_within_the_distance_is_moved_away_from_until_out_of_it() {
        let profile = on();
        let mut avoid = AvoidNpcs::default();
        // 2000 off: nothing.
        let far = world_with(7000);
        assert!(!avoid.tick(&far, &profile, 0, &mut Orders::default()));
        // 1000 off, east: west, 2000 from it.
        let near = world_with(6000);
        let mut orders = Orders::default();
        assert!(avoid.tick(&near, &profile, 0, &mut orders));
        assert_eq!(orders.move_to, Some((4000, 5000)));
        let mut orders = Orders::default();
        assert!(avoid.tick(&near, &profile, 1000, &mut orders));
        assert_eq!(orders.move_to, Some((4000, 5000)));
        // Out of reach: done.
        assert!(!avoid.tick(&far, &profile, 2000, &mut Orders::default()));
        assert!(avoid.flee.is_none());
    }

    #[test]
    fn nothing_with_the_behaviour_off_or_the_npc_not_listed() {
        let near = world_with(6000);
        let mut off = on();
        off.behaviours.avoid_npcs.enabled = false;
        let tick = |profile: &Profile| {
            AvoidNpcs::default().tick(&near, profile, 0, &mut Orders::default())
        };
        assert!(!tick(&off));
        assert!(areas(&near, &off).is_empty());
        let mut other = on();
        other.behaviours.avoid_npcs.npcs = vec!["-=[ Streuner ]=-".into()];
        assert!(!tick(&other));
        assert!(areas(&near, &other).is_empty());
        assert!(tick(&on()));
    }

    #[test]
    fn not_while_jumping() {
        let near = world_with(6000);
        let mut orders = Orders {
            jump: true,
            ..Orders::default()
        };
        assert!(!AvoidNpcs::default().tick(&near, &on(), 0, &mut orders));
    }
}
