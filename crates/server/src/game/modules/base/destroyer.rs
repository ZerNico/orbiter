//! Base Destroyer: the working map's enemy station, or with Cycle maps automatically a tour of the
//! maps the starmap puts hostile stations on (nearest first, the ignored maps left out). An open
//! one is attacked: its defenders (within the base radius, fought by its own PvP settings) first or
//! last if so set, its ring (the modules that shoot back, or all; with kiting and standing still
//! only the lasers unless the whole ring is to go) before the hull when asked, from the approach
//! distance, circling, kiting from the spot the surviving weapons reach least, or standing still at
//! the orbit range. A shielded one is waited for when its deflector opens within the minutes set,
//! else the next map; the asteroid a destroyed station leaves, or a free one met, is built on with
//! the build block on, or waited on with Wait on asteroid off a tour; with nothing to destroy
//! anywhere it guards our base, as Base Defend.

use std::collections::BTreeSet;

use super::builder::BuildTrip;
use super::defend::BaseDefend;
use super::{Blocks, Care, Gun, SKIP_FOR, Tour, circle, fight_player, foes, pick_enemy, with_pvp};
use crate::api::{BaseDestroyerSettings, OrbitMode, Profile};
use crate::game::atlas::Atlas;
use crate::game::behaviours::pet::gear;
use crate::game::bot::{Module, Orders};
use crate::game::cbs::{self, Base, Side, Standing};
use crate::game::geometry::{Nearest, distance, point};
use crate::game::modules::pvp::Engagement;
use crate::game::world::{Ms, World, map_name, secs};

/// The kiting spot's shuffle, and how often it turns.
const WIGGLE: f64 = 60.0;
const WIGGLE_EVERY: Ms = 2000;
/// A hull gone counts as destroyed by us this long after we last fired at it.
const KILL_WINDOW: Ms = 10_000;
/// The asteroid a destroyed station leaves is waited for this long at most.
const WRECK_WAIT: Ms = 30_000;

pub struct BaseDestroyer {
    status: String,
    gun: Gun,
    engagement: Engagement,
    care: Care,
    trip: BuildTrip,
    defend: BaseDefend,
    /// The hostile maps in turn.
    tour: Tour,
    /// Guarding our base: nothing to destroy anywhere.
    defending: bool,
    /// When a hull was last fired at, and when one was destroyed here.
    shot_at: Option<Ms>,
    destroyed_at: Option<Ms>,
}

impl BaseDestroyer {
    pub fn new(seed: u64) -> Self {
        Self {
            status: String::new(),
            gun: Gun::default(),
            engagement: Engagement::new(seed.rotate_left(5)),
            care: Care::default(),
            trip: BuildTrip::default(),
            defend: BaseDefend::new(seed),
            tour: Tour::default(),
            defending: false,
            shot_at: None,
            destroyed_at: None,
        }
    }

    /// The module of `base` to shoot, or its hull.
    fn target(world: &World, settings: &BaseDestroyerSettings, base: &Base) -> i32 {
        let orbit = &settings.orbit;
        let whole = orbit.clear_whole_ring || orbit.mode == OrbitMode::Circle;
        if !(settings.modules_first || whole) {
            return base.hull;
        }
        let wanted = |name: &str| {
            if !whole {
                cbs::laser(name)
            } else if orbit.only_modules_that_shoot_back {
                cbs::shoots(name)
            } else {
                true
            }
        };
        let hull = (base.x, base.y);
        (base.modules.iter())
            .filter_map(|id| Some((*id, world.stations.get(id)?)))
            .filter(|(_, s)| wanted(&s.name))
            .nearest(hull, |a| (a.1.x, a.1.y))
            .map_or(base.hull, |(id, _)| id)
    }

    /// Where to stand shooting `target` at `at`: the spot at the orbit range the other surviving
    /// weapons reach least (kiting shuffles in it).
    fn spot(world: &World, base: &Base, target: i32, at: (i32, i32), r: f64) -> (i32, i32) {
        let weapons: Vec<(i32, i32)> = (base.modules.iter())
            .filter(|&&id| id != target)
            .filter_map(|id| world.stations.get(id))
            .filter(|s| cbs::shoots(&s.name))
            .map(|s| (s.x, s.y))
            .collect();
        (0..16)
            .map(|i| point(at, f64::from(i) / 16.0 * std::f64::consts::TAU, r))
            .max_by(|a, b| {
                let reach = |p: &(i32, i32)| {
                    weapons
                        .iter()
                        .map(|w| distance(*p, *w))
                        .fold(f64::INFINITY, f64::min)
                };
                reach(a).total_cmp(&reach(b))
            })
            .unwrap_or(at)
    }

    /// Attack the open station `base`; `fighting`: the profile with its PVP settings.
    fn attack(
        &mut self,
        world: &World,
        profile: &Profile,
        fighting: &Profile,
        base: &Base,
        now: Ms,
        orders: &mut Orders,
    ) {
        let settings = &profile.base_destroyer;
        let Some(hero) = &world.hero else { return };
        let here = hero.motion.at(now);
        let hull = (base.x, base.y);
        let near = foes(
            world,
            fighting,
            hull,
            f64::from(settings.pvp.base_radius),
            now,
        );
        let none = BTreeSet::new();
        // Defenders first; or whoever fires at us, unless they're left for last.
        let current = (self.engagement.target())
            .and_then(|id| near.iter().find(|s| s.user_id == id).copied());
        let defender = if settings.defenders_first {
            current.or_else(|| pick_enemy(world, &near, &none, false, now))
        } else if !settings.defenders_last {
            near.iter().find(|e| e.fires_at(hero.user_id)).copied()
        } else {
            None
        };
        if let Some(enemy) = defender {
            fight_player(&mut self.engagement, world, fighting, enemy, now, orders);
            self.status = "Clearing defenders".into();
            return;
        }
        if self.engagement.target().is_some() {
            self.engagement
                .drop_target("the station comes first", world);
        }
        orders.mode = Some(profile.configs.offensive);
        let approach = f64::from(settings.approach_distance);
        if distance(here, hull) > approach {
            orders.move_to = Some(hull);
            self.status = format!(
                "Approaching base on {}",
                map_name(world.map_id.unwrap_or(0))
            );
            return;
        }
        let target = Self::target(world, settings, base);
        let at = (world.stations.get(&target)).map_or(hull, |s| (s.x, s.y));
        self.gun.shoot(world, target, at, now, orders);
        self.shot_at = Some(now);
        let r = f64::from(settings.orbit.range.max(200));
        let (to, how) = match settings.orbit.mode {
            OrbitMode::Circle => (circle(here, at, r), "circling"),
            OrbitMode::Kite => {
                let spot = Self::spot(world, base, target, at, r);
                let turn = (now / WIGGLE_EVERY).is_multiple_of(2);
                let off = if turn { WIGGLE } else { -WIGGLE };
                ((spot.0 + off as i32, spot.1), "kiting")
            }
            OrbitMode::StandStill => (Self::spot(world, base, target, at, r), "holding"),
        };
        orders.move_to = Some(to);
        self.status = format!(
            "Attacking base{}: {how}",
            if target == base.hull { "" } else { " modules" }
        );
    }

    /// One tick on the map toured to.
    fn work(
        &mut self,
        world: &World,
        profile: &Profile,
        fighting: &Profile,
        now: Ms,
        orders: &mut Orders,
    ) {
        let settings = &profile.base_destroyer;
        let Some(map) = world.map_id else { return };
        let bases = cbs::bases(world);
        if let Some(base) = bases.iter().find(|b| b.side == Side::Hostile) {
            self.destroyed_at = None;
            match world.cbs.shielded(base.hull) {
                Some(true) => {
                    let left = (world.cbs.status.get(&base.hull)).map(|s| s.secs_left(now));
                    let wait = i64::from(settings.wait_for_shield_min) * 60;
                    if let Some(left) = left.filter(|&l| l > 0 && l <= wait) {
                        let hull = (base.x, base.y);
                        orders.move_to = Some(point(
                            hull,
                            0.0,
                            f64::from(settings.approach_distance) + 300.0,
                        ));
                        orders.mode = Some(profile.configs.roam);
                        self.status =
                            format!("Enemy station shielded, opens in {}m, holding", left / 60);
                        return;
                    }
                    let until = left.filter(|&l| l > 0).map_or(SKIP_FOR, |l| l as Ms * 1000);
                    self.leave(map, now + until);
                    self.status = format!("The enemy station on {} is shielded", map_name(map));
                }
                _ => self.attack(world, profile, fighting, base, now, orders),
            }
            return;
        }
        // A hull we were shooting is gone: destroyed.
        if self
            .shot_at
            .take()
            .is_some_and(|at| now <= at + KILL_WINDOW)
        {
            self.destroyed_at = Some(now);
        }
        // Not seen yet: where the starmap puts the enemy station, first.
        if let Some(hero) = &world.hero
            && self.destroyed_at.is_none()
            && let Some(spot) = cbs::search(world, &[Standing::Hostile], hero.motion.at(now))
        {
            orders.move_to = Some(spot);
            orders.mode = Some(profile.configs.roam);
            self.status = format!("Looking for the enemy base on {}", map_name(map));
            return;
        }
        let block = &settings.station_build;
        let free = cbs::asteroid(world).is_some_and(|(_, _, building)| !building);
        let wreck = self.destroyed_at.is_some_and(|t| now <= t + WRECK_WAIT);
        if block.enabled
            && (self.trip.running() || (free && (wreck || settings.build_free_asteroids)))
        {
            if let Some(t) = self.destroyed_at.filter(|_| !self.trip.running())
                && now < t + secs(block.after_destroying_s)
            {
                self.status =
                    "Waiting for the asteroid to be re-sent where the station stood".into();
                return;
            }
            if let Some(s) = self.trip.tick(world, profile, block, now, orders) {
                self.status = format!("Building on the asteroid: {s}");
                return;
            }
            self.destroyed_at = None;
        } else if wreck && !free {
            self.status = "Waiting for the asteroid the station leaves".into();
            return;
        }
        // Defenders left for last: fought once the station's gone.
        if settings.defenders_last
            && let Some(hero) = &world.hero
        {
            let here = hero.motion.at(now);
            let near = foes(
                world,
                fighting,
                here,
                f64::from(settings.pvp.base_radius),
                now,
            );
            if let Some(enemy) = pick_enemy(world, &near, &BTreeSet::new(), false, now) {
                fight_player(&mut self.engagement, world, fighting, enemy, now, orders);
                self.status = "Clearing defenders".into();
                return;
            }
        }
        self.engagement.idle(world, fighting, now, orders);
        // Beside our own station: its care.
        if let Some(ours) = bases.iter().find(|b| b.side == Side::Ours) {
            let blocks = Blocks {
                repair: &settings.station.repair,
                restock: &settings.station.restock,
                opening: &settings.station.opening,
            };
            if let Some(s) = self.care.tick(world, ours, &blocks, now, orders) {
                self.status = format!("Guarding own base: {s}");
                return;
            }
        }
        // Off a tour, a free asteroid waited on: whoever builds it is the next to destroy.
        if settings.pvp.wait_on_asteroid
            && !settings.pvp.cycle_maps_automatically
            && let Some((_, rock, _)) = cbs::asteroid(world)
            && let Some(hero) = &world.hero
        {
            if distance(hero.motion.at(now), (rock.x, rock.y)) > 200.0 {
                orders.move_to = Some((rock.x, rock.y));
            }
            orders.mode = Some(profile.configs.roam);
            self.status = "Waiting on asteroid".into();
            return;
        }
        self.leave(map, now + SKIP_FOR);
        self.status = format!("Nothing to destroy on {}", map_name(map));
    }

    fn leave(&mut self, map: u32, until: Ms) {
        self.tour.leave(map, until);
    }
}

impl Module for BaseDestroyer {
    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        if self.defending {
            self.defend
                .work(world, profile, &profile.base_defend, now, orders);
            self.status = format!("Nothing to destroy; {}", self.defend.status_text());
            return;
        }
        if self.tour.goal.is_some_and(|g| Some(g) != world.map_id) {
            return;
        }
        let fighting = with_pvp(profile, &profile.base_destroyer.pvp);
        self.engagement.note_disruptor(world, &fighting);
        self.work(world, profile, &fighting, now, orders);
    }

    fn travel(&mut self, world: &World, profile: &Profile, atlas: &Atlas, now: Ms) -> Option<u32> {
        let pvp = &profile.base_destroyer.pvp;
        // Cycling: the hostile maps but the ignored ones; else the working map (with none set,
        // the nearest hostile one).
        let maps: Vec<u32> = match profile.working_map {
            Some(m) if !pvp.cycle_maps_automatically => vec![m],
            _ => (world.cbs.maps(Standing::Hostile).into_iter())
                .filter(|m| {
                    !(pvp.cycle_maps_automatically && pvp.ignored_maps_for_cycling.contains(m))
                })
                .collect(),
        };
        let picked = self.tour.pick(atlas, world.map_id, &maps, now);
        if let Some(goal) = picked.filter(|_| pvp.cycle_maps_automatically) {
            self.status = format!("Cycling to map {}", map_name(goal));
        }
        if self.tour.goal.is_some() {
            self.defending = false;
            return self.tour.goal;
        }
        if profile.base_destroyer.defend_when_nothing_to_destroy {
            self.defending = true;
            return self
                .defend
                .target_map(world, profile, &profile.base_defend, atlas, now);
        }
        self.defending = false;
        if world.cbs.starmap_at.is_none() {
            self.status = "Looking for the enemy base; the starmap has not come yet".into();
        } else {
            self.status = "Nothing to do".into();
        }
        profile.working_map
    }

    fn status(&self, _: &Profile) -> Option<String> {
        (!self.status.is_empty()).then(|| self.status.clone())
    }

    fn pet_gear(&self) -> Option<i16> {
        let passive = if self.defending {
            self.defend.pet_passive()
        } else {
            self.engagement.pet_passive
        };
        passive.then_some(gear::PASSIVE)
    }

    fn joined(&mut self) {
        self.care.joined();
        self.defend.joined_reset();
        self.engagement.joined();
        self.shot_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{asset, enemy, world};
    use super::*;
    use orbiter_protocol::{
        AssetInfoCommand, AssetRemoveCommand, AssetType, AssetTypeModule, Message,
        StarmapStationCommand, StarmapStationInfo, StationStatus,
    };

    fn starmap(world: &mut World, maps: &[(i32, StationStatus)]) {
        world.apply(
            &Message::StarmapStationCommand(StarmapStationCommand {
                currentServerTimestamp: 0,
                stations: (maps.iter())
                    .map(|&(map, status)| {
                        Some(Box::new(StarmapStationInfo {
                            mapId: map,
                            status,
                            ..Default::default()
                        }))
                    })
                    .collect(),
            }),
            0,
        );
    }

    fn enemy_base(world: &mut World) {
        asset(world, 60, AssetType::BATTLESTATION, "Foe", 9, 5000, 5000);
        asset(world, 61, AssetType::SATELLITE, "LTM-HR", 9, 5400, 5000);
        asset(world, 62, AssetType::SATELLITE, "RAM-MA", 9, 4600, 5000);
        asset(world, 63, AssetType::SATELLITE, "DMG-B", 9, 5000, 5400);
    }

    fn shielded(world: &mut World, shielded: bool) {
        world.apply(
            &Message::AssetInfoCommand(AssetInfoCommand {
                assetId: 60,
                r#type: Some(Box::new(AssetTypeModule {
                    typeValue: AssetType::BATTLESTATION,
                })),
                shielded,
                ..Default::default()
            }),
            0,
        );
    }

    #[test]
    fn tours_the_hostile_maps_nearest_first_and_skips_a_shielded_one() {
        let mut w = world(3, 5000, 5000);
        starmap(
            &mut w,
            &[
                (12, StationStatus::HOSTILE_STATION),
                (4, StationStatus::HOSTILE_STATION),
            ],
        );
        let mut d = BaseDestroyer::new(1);
        let profile = Profile::default();
        assert_eq!(d.travel(&w, &profile, &Atlas::known(), 0), Some(4));
        // On 1-4: its station shielded, without a timer: on to 3-4.
        let mut w = world(4, 5000, 5000);
        starmap(
            &mut w,
            &[
                (12, StationStatus::HOSTILE_STATION),
                (4, StationStatus::HOSTILE_STATION),
            ],
        );
        enemy_base(&mut w);
        shielded(&mut w, true);
        d.tick(&w, &profile, 0, &mut Orders::default());
        assert_eq!(d.travel(&w, &profile, &Atlas::known(), 0), Some(12));
    }

    #[test]
    fn shoots_the_lasers_first_kiting_when_asked_then_the_hull() {
        let mut w = world(4, 5000, 6000);
        enemy_base(&mut w);
        shielded(&mut w, false);
        let mut profile = Profile::default();
        let mut d = BaseDestroyer::new(1);
        d.tour.goal = Some(4);
        let mut orders = Orders::default();
        d.tick(&w, &profile, 0, &mut orders);
        assert_eq!(
            orders.select.map(|s| s.target),
            None,
            "the hull is 1000 off: closing in"
        );
        // Modules first, kiting: the laser, not the rocket launcher.
        profile.base_destroyer.modules_first = true;
        w.hero.as_mut().unwrap().motion = crate::game::world::Motion::still(5600, 5300);
        let mut orders = Orders::default();
        d.tick(&w, &profile, 1000, &mut orders);
        assert_eq!(orders.select.map(|s| s.target), Some(61));
        assert!(d.status.contains("kiting"));
        // The laser gone: the hull, the rockets left alive.
        w.apply(
            &Message::AssetRemoveCommand(AssetRemoveCommand {
                assetType: None,
                uid: 61,
            }),
            0,
        );
        let mut orders = Orders::default();
        d.tick(&w, &profile, 2000, &mut orders);
        assert_eq!(orders.select.map(|s| s.target), Some(60));
    }

    #[test]
    fn an_enemy_station_out_of_sight_is_looked_for_where_the_starmap_puts_it() {
        let mut w = world(4, 1000, 1000);
        w.apply(
            &Message::StarmapStationCommand(StarmapStationCommand {
                currentServerTimestamp: 0,
                stations: vec![Some(Box::new(StarmapStationInfo {
                    mapId: 4,
                    xPositionPercentage: 50,
                    yPositionPercentage: 50,
                    status: StationStatus::HOSTILE_STATION,
                    ..Default::default()
                }))],
            }),
            0,
        );
        let mut d = BaseDestroyer::new(1);
        d.tour.goal = Some(4);
        let mut orders = Orders::default();
        d.tick(&w, &Profile::default(), 0, &mut orders);
        let (mw, mh) = w.size();
        assert_eq!(orders.move_to, Some((mw / 2, mh / 2)));
        assert!(d.tour.skip.is_empty());
    }

    #[test]
    fn defenders_first_are_fought_before_the_station() {
        let mut w = world(4, 5000, 5800);
        enemy_base(&mut w);
        enemy(&mut w, 90, 5100, 5900);
        let mut profile = Profile::default();
        profile.base_destroyer.defenders_first = true;
        let mut d = BaseDestroyer::new(1);
        d.tour.goal = Some(4);
        let mut orders = Orders::default();
        d.tick(&w, &profile, 0, &mut orders);
        assert_eq!(orders.select.map(|s| s.target), Some(90));
        assert_eq!(d.status, "Clearing defenders");
    }

    #[test]
    fn with_nothing_to_destroy_it_guards_our_base() {
        let mut w = world(3, 5000, 5000);
        starmap(&mut w, &[(7, StationStatus::OWN_STATION)]);
        let mut d = BaseDestroyer::new(1);
        assert_eq!(
            d.travel(&w, &Profile::default(), &Atlas::known(), 0),
            Some(7)
        );
        assert!(d.defending);
        let mut profile = Profile::default();
        profile.base_destroyer.defend_when_nothing_to_destroy = false;
        assert_eq!(d.travel(&w, &profile, &Atlas::known(), 0), None);
    }
}
