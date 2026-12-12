//! Leave the radiation: the server says the hero is in it (`BeaconCommand`), and the hero flies
//! back past the last spot on this map where it wasn't, or to the middle without one. A safety
//! net for a map whose size the bot has wrong; a module's deliberate trip out of the map (a stuck
//! gate's reset) goes on.

use crate::game::bot::Orders;
use crate::game::geometry::{along, distance};
use crate::game::world::{Ms, World};

/// How far past the last clear spot, away from the radiation: the server says so a little late.
const PAST: f64 = 500.0;

#[derive(Default)]
pub struct RadiationExit {
    /// The map and the hero's last spot on it out of the radiation.
    clear: Option<(u32, (i32, i32))>,
}

impl RadiationExit {
    /// After the module: `true` while it moves the hero out (its move replaces the module's).
    pub fn tick(&mut self, world: &World, now: Ms, orders: &mut Orders) -> bool {
        let (Some(hero), Some(map)) = (&world.hero, world.map_id) else {
            return false;
        };
        let here = hero.motion.at(now);
        if !hero.in_radiation {
            self.clear = Some((map, here));
            return false;
        }
        if orders.out_of_map.is_some() {
            return false;
        }
        let to = match self.clear {
            Some((m, clear)) if m == map && clear != here => {
                along(here, clear, distance(here, clear) + PAST)
            }
            _ => world.middle(),
        };
        orders.move_to = Some(to);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{hero, with_hero};
    use crate::game::world::Motion;

    #[test]
    fn in_the_radiation_the_hero_flies_back_past_the_last_clear_spot() {
        let mut world = with_hero(hero(494));
        let mut exit = RadiationExit::default();
        assert!(!exit.tick(&world, 0, &mut Orders::default()));
        // Out past the left edge: back to the right, 500 past 1000/1000.
        let ship = world.hero.as_mut().unwrap();
        ship.motion = Motion::still(-200, 1000);
        ship.in_radiation = true;
        let mut orders = Orders::default();
        assert!(exit.tick(&world, 0, &mut orders));
        assert_eq!(orders.move_to, Some((1500, 1000)));
        // A stuck gate's reset into the radiation goes on.
        let mut orders = Orders {
            out_of_map: Some((-1000, 1000)),
            ..Default::default()
        };
        assert!(!exit.tick(&world, 0, &mut orders));
        // On another map, no clear spot yet: to the middle.
        world.map_id = Some(1);
        let mut orders = Orders::default();
        assert!(exit.tick(&world, 0, &mut orders));
        assert_eq!(orders.move_to, Some(world.middle()));
    }
}
