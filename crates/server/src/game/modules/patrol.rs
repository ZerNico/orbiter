//! The Patrol module: roams the map: the preferred zones, one after another by the shortest round
//! with Roaming's "Sequential" or else at random, a random point in each; with none, anywhere,
//! keeping clear of the edges and of avoided zones. An owner may name spots to search instead
//! (the ore's on its map): a random point in one of them, five times out of six.

use crate::api::Profile;
use crate::game::bot::{Module, Orders};
use crate::game::geometry::Nearest;
use crate::game::rng::Rng;
use crate::game::world::{Ms, World};
use crate::game::zones::Cell;

/// How far from the map's edge roaming keeps without preferred zones.
const EDGE_MARGIN: i32 = 200;
/// Random points tried to find one outside the avoided zones.
const AVOID_TRIES: u32 = 20;

/// Roams the map, and on arriving goes on to the next place.
pub struct Patrol {
    rng: Rng,
    /// The map the zones below are from.
    map: Option<u32>,
    /// The preferred zones being roamed, and the next one's place in them when sequential.
    zones: Vec<Cell>,
    next_zone: usize,
    /// The owner's spots to search (left, top, right, bottom), and how often it searched them.
    pub spots: Vec<[i32; 4]>,
    searches: u32,
}

impl Patrol {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            map: None,
            zones: Vec::new(),
            next_zone: 0,
            spots: Vec::new(),
            searches: 0,
        }
    }

    /// A random point in one of the owner's spots, but every sixth time (the rest of the map is
    /// looked at too), and not in an avoided zone.
    fn spot(&mut self, world: &World, profile: &Profile) -> Option<(i32, i32)> {
        if self.spots.is_empty() {
            return None;
        }
        self.searches += 1;
        if self.searches.is_multiple_of(6) {
            return None;
        }
        let i = self.rng.below(self.spots.len() as i32) as usize;
        let [left, top, right, bottom] = self.spots[i];
        let place = (
            left + (self.rng.share(1_000_000) * f64::from(right - left)) as i32,
            top + (self.rng.share(1_000_000) * f64::from(bottom - top)) as i32,
        );
        let avoided = world.map_id.and_then(|m| profile.avoided.get(&m));
        (!avoided.is_some_and(|a| a.contains(place, world.size()))).then_some(place)
    }

    /// The next place to roam to on `world`'s map, `None` if there's nowhere.
    pub fn place(&mut self, world: &World, profile: &Profile) -> Option<(i32, i32)> {
        if let Some(place) = self.spot(world, profile) {
            return Some(place);
        }
        let map = world.map_id;
        let size = world.size();
        let sequential = profile.roaming.sequential;
        let grid = map
            .and_then(|m| profile.preferred.get(&m))
            .filter(|g| !g.is_empty());
        let zones = grid.map_or_else(Vec::new, |g| {
            if sequential {
                g.sorted()
            } else {
                g.cells().collect()
            }
        });
        if map != self.map {
            self.map = map;
            self.zones.clear();
            self.next_zone = 0;
        }
        if zones != self.zones {
            // New zones: go on from the one nearest to where the hero is heading.
            if sequential && let (Some(grid), Some(hero)) = (grid, &world.hero) {
                let heading = hero.motion.to;
                let centre = |c: &Cell| grid.inner_point(*c, (0.5, 0.5), size);
                self.next_zone = (zones.iter().enumerate())
                    .nearest(heading, |a| centre(a.1))
                    .map_or(0, |(i, _)| i);
            }
            self.zones = zones;
        }
        let Some(grid) = grid else {
            return self.anywhere(world, profile);
        };
        let zone = if sequential {
            if self.next_zone >= self.zones.len() {
                self.next_zone = 0;
            }
            self.next_zone += 1;
            self.zones[self.next_zone - 1]
        } else {
            let i = self.rng.below(self.zones.len() as i32) as usize;
            self.zones[i]
        };
        let inside = (self.rng.share(1_000_000), self.rng.share(1_000_000));
        Some(grid.inner_point(zone, inside, size))
    }

    /// A random place clear of the edges, and of the avoided zones if one of a few tries is.
    fn anywhere(&mut self, world: &World, profile: &Profile) -> Option<(i32, i32)> {
        let (w, h) = world.size();
        if w <= 2 * EDGE_MARGIN || h <= 2 * EDGE_MARGIN {
            return None;
        }
        let avoided = world.map_id.and_then(|m| profile.avoided.get(&m));
        let mut place = (0, 0);
        for _ in 0..AVOID_TRIES {
            place = (
                EDGE_MARGIN + (self.rng.share(1_000_000) * f64::from(w - 2 * EDGE_MARGIN)) as i32,
                EDGE_MARGIN + (self.rng.share(1_000_000) * f64::from(h - 2 * EDGE_MARGIN)) as i32,
            );
            if !avoided.is_some_and(|a| a.contains(place, (w, h))) {
                break;
            }
        }
        Some(place)
    }
}

impl Module for Patrol {
    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        if hero.motion.moving(now) {
            return;
        }
        orders.move_to = self.place(world, profile);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::bot::step;
    use crate::game::testing::with_hero;
    use orbiter_protocol::{Message, ShipInitializationCommand};

    /// Always wants the same place.
    struct Fixed((i32, i32));

    impl Module for Fixed {
        fn tick(&mut self, _: &World, _: &Profile, _: Ms, orders: &mut Orders) {
            orders.move_to = Some(self.0);
        }
    }

    #[test]
    fn patrol_flies_somewhere_on_the_map_and_waits_to_arrive() {
        let mut world = with_hero(ShipInitializationCommand {
            x: 1000,
            y: 1000,
            speed: 500,
            ..Default::default()
        });
        let mut patrol = Patrol::new(42);
        let profile = Profile::default();
        let margin = EDGE_MARGIN;
        let sent = step(&mut patrol, &mut world, &profile, 0);
        let [Message::MoveRequest(request)] = sent.as_slice() else {
            panic!("not one move: {sent:?}");
        };
        let (width, height) = world.size();
        assert!((margin..width - margin).contains(&request.targetX));
        assert!((margin..height - margin).contains(&request.targetY));
        // Under way, nothing more until it's there.
        assert!(step(&mut patrol, &mut world, &profile, 100).is_empty());
        // Nor a module asking again for about the same place.
        let (to_x, to_y) = world.hero.as_ref().unwrap().motion.to;
        let mut again = Fixed((to_x + 15, to_y));
        assert!(step(&mut again, &mut world, &profile, 200).is_empty());
        let arrival = world.hero.as_ref().unwrap().motion.start
            + world.hero.as_ref().unwrap().motion.duration;
        assert_eq!(step(&mut patrol, &mut world, &profile, arrival).len(), 1);
    }

    fn on_map(map: i32) -> World {
        with_hero(ShipInitializationCommand {
            mapId: map,
            speed: 500,
            ..Default::default()
        })
    }

    #[test]
    fn the_owners_spots_are_searched_five_times_in_six() {
        let world = on_map(2);
        let profile = Profile::default();
        let mut patrol = Patrol::new(5);
        // Within the edge roaming keeps from, so only a search goes there.
        patrol.spots = vec![[100, 100, 150, 150]];
        let inside = |p: (i32, i32)| (100..=150).contains(&p.0) && (100..=150).contains(&p.1);
        let places: Vec<bool> = (0..12)
            .map(|_| inside(patrol.place(&world, &profile).unwrap()))
            .collect();
        assert_eq!(places.iter().filter(|&&i| i).count(), 10, "{places:?}");
        assert!(places[0] && !places[5] && !places[11]);
    }

    #[test]
    fn roams_the_preferred_zones_and_never_into_avoided_ones() {
        let world = on_map(7);
        let size = world.size();
        let mut profile = Profile::default();
        let mut preferred = crate::api::ZoneGrid::new(10);
        preferred.paint((1, 1), (1, 1), true);
        preferred.paint((8, 8), (8, 8), true);
        profile.preferred.insert(7, preferred.clone());
        let mut patrol = Patrol::new(7);
        for _ in 0..50 {
            let p = patrol.place(&world, &profile).unwrap();
            assert!(preferred.contains(p, size), "{p:?} isn't preferred");
        }
        // Sequential: in turn, from the zone nearest the heading (the hero at 0/0).
        profile.roaming.sequential = true;
        let mut patrol = Patrol::new(7);
        let cells: Vec<_> = (0..4)
            .map(|_| {
                let p = patrol.place(&world, &profile).unwrap();
                (p.0 * 10 / size.0, p.1 * 10 / size.1)
            })
            .collect();
        assert_eq!(cells, [(1, 1), (8, 8), (1, 1), (8, 8)]);

        // Without preferred zones, anywhere but the avoided ones.
        profile.preferred.clear();
        let mut avoided = crate::api::ZoneGrid::new(2);
        avoided.paint((0, 0), (1, 0), true);
        profile.avoided.insert(7, avoided.clone());
        let mut patrol = Patrol::new(3);
        for _ in 0..50 {
            let p = patrol.place(&world, &profile).unwrap();
            assert!(!avoided.contains(p, size), "{p:?} is avoided");
            assert!(p.0 >= EDGE_MARGIN && p.1 >= EDGE_MARGIN);
        }
    }
}
