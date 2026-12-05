//! Base Defend: to our clan's station (the working map's, else the nearest the starmap calls ours;
//! with Cycle maps automatically, each of ours in turn, the ignored maps left out), fighting the
//! enemies at it by its own PvP settings (those hitting the base first, with its module
//! protection), back when the ship strays past the base radius; with nothing to fight, the
//! station's care (repair, restock, opening) and the patrol: the module ring walked, parked on a
//! module, drifting inside the ring, or by the hull. Cycling, a shut station with nothing to do (or
//! ours just opened, with Open and move on) sends it to the next map. A free asteroid where the
//! base should be is built first with the build block on, or waited on with Wait on asteroid.

use std::collections::BTreeSet;
use std::f64::consts::TAU;

use super::builder::BuildTrip;
use super::{
    Blocks, Care, SKIP_FOR, Tour, circle, fight_player, foes, nearest_map, pick_enemy, with_pvp,
};
use crate::api::{BaseDefendSettings, Profile};
use crate::game::atlas::Atlas;
use crate::game::behaviours::pet::gear;
use crate::game::bot::{Module, Orders};
use crate::game::cbs::{self, Base, Side, Standing};
use crate::game::geometry::{Nearest, bearing, distance, point};
use crate::game::modules::pvp::Engagement;
use crate::game::rng::Rng;
use crate::game::world::{Ms, World, due, map_name};

/// Our station opened this recently counts as opened by us (Open and move on).
const OPENED_RECENT: Ms = 60_000;
/// The ring when no module's seen.
const RING: f64 = 400.0;
/// A patrol point counts as reached this near; a drift point is kept this long.
const REACHED: f64 = 100.0;
const DRIFT_EVERY: Ms = 8000;

pub struct BaseDefend {
    status: String,
    rng: Rng,
    engagement: Engagement,
    care: Care,
    trip: BuildTrip,
    /// The ring module walked to next.
    next: usize,
    drift: Option<((i32, i32), Ms)>,
    /// Cycling: ours in turn.
    tour: Tour,
}

impl BaseDefend {
    pub fn new(seed: u64) -> Self {
        Self {
            status: String::new(),
            rng: Rng::new(seed),
            engagement: Engagement::new(seed),
            care: Care::default(),
            trip: BuildTrip::default(),
            next: 0,
            drift: None,
            tour: Tour::default(),
        }
    }

    /// Our station's map: the working map, else the nearest the starmap calls ours; with Cycle
    /// maps automatically, ours in turn (nearest first), off the ignored maps and those left.
    pub fn target_map(
        &mut self,
        world: &World,
        profile: &Profile,
        settings: &BaseDefendSettings,
        atlas: &Atlas,
        now: Ms,
    ) -> Option<u32> {
        let ours = world.cbs.maps(Standing::Own);
        if !settings.pvp.cycle_maps_automatically {
            return profile
                .working_map
                .or_else(|| nearest_map(atlas, world.map_id, &ours));
        }
        let ignored = &settings.pvp.ignored_maps_for_cycling;
        let maps: Vec<u32> = (ours.into_iter())
            .filter(|m| !ignored.contains(m))
            .collect();
        let picked = self.tour.pick(atlas, world.map_id, &maps, now);
        if let Some(goal) = picked.filter(|&g| Some(g) != world.map_id) {
            self.status = format!("Cycling to map {}", map_name(goal));
        }
        self.tour.goal.or(profile.working_map)
    }

    /// Cycling: this map's done for a while.
    fn move_on(&mut self, map: u32, now: Ms) {
        self.tour.leave(map, now + SKIP_FOR);
    }

    /// One tick at the base, by `settings` (Base Destroyer lends its own when it borrows this).
    pub fn work(
        &mut self,
        world: &World,
        profile: &Profile,
        settings: &BaseDefendSettings,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        let here = hero.motion.at(now);
        let Some(map) = world.map_id else { return };
        let cycling = settings.pvp.cycle_maps_automatically;
        let fighting = with_pvp(profile, &settings.pvp);
        self.engagement.note_disruptor(world, &fighting);
        let bases = cbs::bases(world);
        let base = (bases.iter().find(|b| b.side == Side::Ours))
            .or_else(|| bases.iter().find(|b| b.side == Side::Friendly));
        let Some(base) = base else {
            self.engagement.idle(world, &fighting, now, orders);
            let asteroid = cbs::asteroid(world);
            let free = asteroid.is_some_and(|(_, _, building)| !building);
            let block = &settings.station_build;
            if block.enabled
                && (free || self.trip.running())
                && let Some(s) = self.trip.tick(world, profile, block, now, orders)
            {
                self.status = format!("Building the free asteroid here before defending: {s}");
                return;
            }
            orders.mode = Some(profile.configs.roam);
            if settings.pvp.wait_on_asteroid
                && let Some((_, rock, _)) = asteroid
            {
                if distance(here, (rock.x, rock.y)) > REACHED * 2.0 {
                    orders.move_to = Some((rock.x, rock.y));
                }
                self.status = "Waiting on asteroid".into();
                return;
            }
            if cycling
                && world.cbs.starmap_at.is_some()
                && cbs::search(world, &[Standing::Own], here).is_none()
            {
                self.move_on(map, now);
                self.status = format!("No base of ours on {}, cycling", map_name(map));
                return;
            }
            let spot = cbs::starmap_spot(world, &[Standing::Own]).unwrap_or(world.middle());
            orders.move_to = Some(spot);
            self.status = "Waiting where the base should be".into();
            return;
        };
        let centre = (base.x, base.y);
        let radius = f64::from(settings.pvp.base_radius);
        // The target kept while it's near the base and the ship hasn't strayed.
        if let Some(id) = self.engagement.target() {
            let near_base = (world.ships.get(&id))
                .is_some_and(|s| distance(s.motion.at(now), centre) <= radius);
            if distance(here, centre) > radius {
                self.engagement.drop_target("left the base radius", world);
            } else if !near_base {
                self.engagement.drop_target("away from the base", world);
            }
        }
        let near = foes(world, &fighting, centre, radius, now);
        let protect: BTreeSet<i32> = base.modules.iter().copied().chain([base.hull]).collect();
        let protect_first = settings.patrol.protect_modules_first;
        let current = (self.engagement.target())
            .and_then(|id| near.iter().find(|s| s.user_id == id).copied());
        if let Some(enemy) =
            current.or_else(|| pick_enemy(world, &near, &protect, protect_first, now))
        {
            fight_player(&mut self.engagement, world, &fighting, enemy, now, orders);
            let firing = enemy.fires_at(hero.user_id);
            self.status = format!(
                "Defending base{}",
                if firing { ", returning fire" } else { "" }
            );
            return;
        }
        self.engagement.idle(world, &fighting, now, orders);
        if distance(here, centre) > radius {
            orders.move_to = Some(centre);
            self.status = "Defending base: left the base radius".into();
            return;
        }
        if base.side == Side::Ours {
            let blocks = Blocks {
                repair: &settings.station.repair,
                restock: &settings.station.restock,
                opening: &settings.station.opening,
            };
            if let Some(s) = self.care.tick(world, base, &blocks, now, orders) {
                self.status = format!("Defending base: {s}");
                return;
            }
        }
        if cycling {
            let o = &settings.station.opening;
            let opened = !due(self.care.opened_at, OPENED_RECENT, now);
            let shut = world.cbs.shielded(base.hull) == Some(true);
            if o.enabled && o.open_and_move_on && opened && base.side == Side::Ours {
                self.care.opened_at = None;
                self.move_on(map, now);
                self.status = format!("Opened our station on {}, moving on", map_name(map));
                return;
            }
            if shut || base.side == Side::Friendly {
                self.move_on(map, now);
                self.status = format!("Nothing to defend on {}, cycling", map_name(map));
                return;
            }
        }
        self.patrol(world, settings, base, now, orders);
    }

    /// The patrol, by its settings.
    fn patrol(
        &mut self,
        world: &World,
        settings: &BaseDefendSettings,
        base: &Base,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        let here = hero.motion.at(now);
        let centre = (base.x, base.y);
        let mut ring: Vec<(i32, i32)> = (base.modules.iter())
            .filter_map(|id| world.stations.get(id))
            .map(|s| (s.x, s.y))
            .collect();
        ring.sort_by(|a, b| {
            let angle = |p: &(i32, i32)| bearing(centre, *p);
            angle(a).total_cmp(&angle(b))
        });
        let radius = (ring.iter())
            .map(|&p| distance(p, centre))
            .fold(RING, f64::max);
        let p = &settings.patrol;
        if p.roam_ring {
            if ring.is_empty() {
                orders.move_to = Some(circle(here, centre, radius));
            } else {
                let to = ring[self.next % ring.len()];
                if distance(here, to) <= REACHED {
                    self.next = (self.next + 1) % ring.len();
                }
                orders.move_to = Some(ring[self.next % ring.len()]);
            }
            self.status = "Patrolling".into();
        } else if p.park_on_module {
            let spot = (ring.iter().copied())
                .nearest(here, |&p| p)
                .unwrap_or(centre);
            orders.move_to = Some(spot);
            self.status = "Defending base: parked on a module".into();
        } else if p.drift_inside_ring {
            let stale = self
                .drift
                .is_none_or(|(to, at)| now >= at + DRIFT_EVERY || distance(here, to) <= REACHED);
            if stale {
                let a = self.rng.share(3600) * TAU;
                let r = self.rng.share(1000) * radius;
                self.drift = Some((point(centre, a, r), now));
            }
            orders.move_to = self.drift.map(|(to, _)| to);
            self.status = "Patrolling".into();
        } else {
            if distance(here, centre) > REACHED * 2.0 {
                orders.move_to = Some(centre);
            }
            self.status = "Defending base".into();
        }
    }

    pub fn status_text(&self) -> &str {
        &self.status
    }

    pub fn joined_reset(&mut self) {
        self.care.joined();
        self.drift = None;
        self.engagement.joined();
    }

    pub fn pet_passive(&self) -> bool {
        self.engagement.pet_passive
    }
}

impl Module for BaseDefend {
    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        if self.tour.goal.is_some_and(|g| Some(g) != world.map_id) {
            return;
        }
        self.work(world, profile, &profile.base_defend, now, orders);
    }

    fn travel(&mut self, world: &World, profile: &Profile, atlas: &Atlas, now: Ms) -> Option<u32> {
        let map = self.target_map(world, profile, &profile.base_defend, atlas, now);
        if map.is_none() {
            self.status = if world.cbs.starmap_at.is_none() {
                "Looking for our base; the starmap has not come yet".into()
            } else {
                "Looking for our base; the starmap lists none of ours".into()
            };
        }
        map
    }

    fn status(&self, _: &Profile) -> Option<String> {
        (!self.status.is_empty()).then(|| self.status.clone())
    }

    fn pet_gear(&self) -> Option<i16> {
        self.pet_passive().then_some(gear::PASSIVE)
    }

    fn joined(&mut self) {
        self.joined_reset();
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::{asset, enemy, world};
    use super::*;
    use crate::game::cbs::CbsOrder;
    use orbiter_protocol::{
        AssetType, BattleStationManagementUiInitializationCommand, BattleStationStatusCommand,
        EquippedModulesModule, Message, ModuleType, StarmapStationCommand, StarmapStationInfo,
        StationModuleModule, StationStatus,
    };

    fn base(world: &mut World) {
        asset(world, 50, AssetType::BATTLESTATION, "Home", 5, 5000, 5000);
        asset(world, 51, AssetType::SATELLITE, "LTM-HR", 5, 5400, 5000);
        asset(world, 52, AssetType::SATELLITE, "REPM-1", 5, 4600, 5000);
    }

    #[test]
    fn goes_to_the_map_the_starmap_calls_ours() {
        let mut w = world(1, 1000, 1000);
        w.apply(
            &Message::StarmapStationCommand(StarmapStationCommand {
                currentServerTimestamp: 0,
                stations: vec![Some(Box::new(StarmapStationInfo {
                    mapId: 3,
                    status: StationStatus::OWN_STATION,
                    ..Default::default()
                }))],
            }),
            0,
        );
        let mut d = BaseDefend::new(1);
        assert_eq!(
            d.travel(&w, &Profile::default(), &Atlas::known(), 0),
            Some(3)
        );
    }

    #[test]
    fn fights_the_enemy_hitting_the_base_before_the_nearer_one() {
        let mut w = world(3, 5000, 5000);
        base(&mut w);
        enemy(&mut w, 90, 5300, 5000);
        enemy(&mut w, 91, 6200, 5000);
        // Past the base radius (1250): not the base's to fight.
        enemy(&mut w, 92, 6400, 5000);
        w.ships.get_mut(&91).unwrap().laser_target = Some(51);
        w.ships.get_mut(&92).unwrap().laser_target = Some(51);
        let mut profile = Profile::default();
        profile.base_defend.pvp.avoid_portals = false;
        let mut d = BaseDefend::new(1);
        let mut orders = Orders::default();
        d.tick(&w, &profile, 0, &mut orders);
        assert_eq!(d.engagement.target(), Some(91));
        assert!(orders.move_to.is_some());
        // Without module protection, the nearest.
        profile.base_defend.patrol.protect_modules_first = false;
        let mut d = BaseDefend::new(1);
        let mut orders = Orders::default();
        d.tick(&w, &profile, 1000, &mut orders);
        assert_eq!(d.engagement.target(), Some(90));
    }

    #[test]
    fn cycles_our_maps_leaving_a_shut_station_and_the_ignored_maps() {
        let mut w = world(3, 5000, 5000);
        w.apply(
            &Message::StarmapStationCommand(StarmapStationCommand {
                currentServerTimestamp: 0,
                stations: [3, 4, 7]
                    .into_iter()
                    .map(|map| {
                        Some(Box::new(StarmapStationInfo {
                            mapId: map,
                            status: StationStatus::OWN_STATION,
                            ..Default::default()
                        }))
                    })
                    .collect(),
            }),
            0,
        );
        base(&mut w);
        w.apply(
            &Message::AssetInfoCommand(orbiter_protocol::AssetInfoCommand {
                assetId: 50,
                r#type: Some(Box::new(orbiter_protocol::AssetTypeModule {
                    typeValue: AssetType::BATTLESTATION,
                })),
                shielded: true,
                ..Default::default()
            }),
            0,
        );
        let mut profile = Profile {
            working_map: Some(3),
            ..Profile::default()
        };
        let atlas = Atlas::known();
        let mut d = BaseDefend::new(1);
        // Not cycling: the working map, shut or not.
        assert_eq!(d.travel(&w, &profile, &atlas, 0), Some(3));
        d.tick(&w, &profile, 0, &mut Orders::default());
        assert_eq!(d.travel(&w, &profile, &atlas, 0), Some(3));
        // Cycling, 1-4 ignored: here first, then (shut, nothing to do) on to 2-3.
        profile.base_defend.pvp.cycle_maps_automatically = true;
        profile.base_defend.pvp.ignored_maps_for_cycling = vec![4];
        assert_eq!(d.travel(&w, &profile, &atlas, 0), Some(3));
        d.tick(&w, &profile, 0, &mut Orders::default());
        assert!(d.status_text().contains("cycling"), "{}", d.status_text());
        assert_eq!(d.travel(&w, &profile, &atlas, 0), Some(7));
    }

    #[test]
    fn wanting_to_open_repairs_up_to_the_opening_health_first() {
        let mut w = world(3, 5000, 5000);
        base(&mut w);
        w.hero.as_mut().unwrap().uridium = 10_000;
        let half = StationModuleModule {
            slotId: 2,
            r#type: ModuleType::LASER_HIGH_RANGE,
            currentHitpoints: 60,
            maxHitpoints: 100,
            emergencyRepairCost: 1000,
            ..Default::default()
        };
        let status = BattleStationStatusCommand {
            mapAssetId: 50,
            battleStationId: 500,
            deflectorShieldActive: true,
            deflectorShieldSeconds: 600,
            equipment: Some(Box::new(EquippedModulesModule {
                modules: vec![Some(Box::new(half))],
            })),
            ..Default::default()
        };
        w.apply(
            &Message::BattleStationManagementUiInitializationCommand(
                BattleStationManagementUiInitializationCommand {
                    mapAssetId: 50,
                    battleStationId: 500,
                    deflectorDeactivationPossible: true,
                    state: Some(Box::new(status)),
                    ..Default::default()
                },
            ),
            0,
        );
        // Ten minutes of shield left, opening below an hour: it wants to open, but a module is
        // at 60%, under the 85% needed.
        let mut profile = Profile::default();
        let o = &mut profile.base_defend.station.opening;
        o.open_below_shield_min = 60;
        let mut d = BaseDefend::new(1);
        let mut orders = Orders::default();
        d.tick(&w, &profile, 0, &mut orders);
        assert!(orders.cbs.is_empty(), "{:?}", orders.cbs);
        // Repair up to that health first: repaired, though Station repair is off.
        profile.base_defend.station.opening.repair_to_open = true;
        let mut d = BaseDefend::new(1);
        let mut orders = Orders::default();
        d.tick(&w, &profile, 0, &mut orders);
        assert_eq!(
            orders.cbs,
            vec![CbsOrder::Repair {
                station: 500,
                slot: 2
            }]
        );
    }

    #[test]
    fn waits_on_the_asteroid_where_the_base_should_be() {
        let mut w = world(3, 1000, 1000);
        asset(&mut w, 7, AssetType::ASTEROID, "", 0, 3000, 1000);
        let mut profile = Profile::default();
        profile.base_defend.pvp.wait_on_asteroid = true;
        let mut d = BaseDefend::new(1);
        let mut orders = Orders::default();
        d.tick(&w, &profile, 0, &mut orders);
        assert_eq!(orders.move_to, Some((3000, 1000)));
        assert_eq!(d.status_text(), "Waiting on asteroid");
    }

    #[test]
    fn a_station_that_never_answers_is_left_alone_for_a_while() {
        let mut w = world(3, 5000, 5000);
        base(&mut w);
        let mut profile = Profile::default();
        profile.base_defend.station.repair.enabled = true;
        let mut d = BaseDefend::new(1);
        let asks = (0..6)
            .map(|i| {
                let mut orders = Orders::default();
                d.tick(&w, &profile, i * 5000, &mut orders);
                orders.cbs.len()
            })
            .sum::<usize>();
        assert_eq!(asks, 5);
        assert_eq!(d.status_text(), "Defending base");
    }

    #[test]
    fn walks_the_ring_and_repairs_a_weak_module() {
        let mut w = world(3, 5400, 5000);
        base(&mut w);
        let mut profile = Profile::default();
        profile.base_defend.patrol.roam_ring = true;
        let mut d = BaseDefend::new(1);
        let mut orders = Orders::default();
        d.tick(&w, &profile, 0, &mut orders);
        assert_eq!(d.status_text(), "Patrolling");
        assert!(orders.move_to.is_some());
        // Repairs on: the window's asked for at the hull, then the weak slot repaired.
        profile.base_defend.station.repair.enabled = true;
        w.hero.as_mut().unwrap().motion = crate::game::world::Motion::still(5000, 5000);
        w.hero.as_mut().unwrap().uridium = 10_000;
        let mut orders = Orders::default();
        d.tick(&w, &profile, 1000, &mut orders);
        assert_eq!(orders.cbs, vec![CbsOrder::Open(50)]);
        let weak = StationModuleModule {
            slotId: 2,
            r#type: ModuleType::LASER_HIGH_RANGE,
            currentHitpoints: 10,
            maxHitpoints: 100,
            emergencyRepairCost: 1000,
            ..Default::default()
        };
        let status = BattleStationStatusCommand {
            mapAssetId: 50,
            battleStationId: 500,
            deflectorShieldActive: true,
            equipment: Some(Box::new(EquippedModulesModule {
                modules: vec![Some(Box::new(weak))],
            })),
            ..Default::default()
        };
        w.apply(
            &Message::BattleStationManagementUiInitializationCommand(
                BattleStationManagementUiInitializationCommand {
                    mapAssetId: 50,
                    battleStationId: 500,
                    state: Some(Box::new(status)),
                    ..Default::default()
                },
            ),
            2000,
        );
        let mut orders = Orders::default();
        d.tick(&w, &profile, 2000, &mut orders);
        assert_eq!(
            orders.cbs,
            vec![CbsOrder::Repair {
                station: 500,
                slot: 2
            }]
        );
    }
}
