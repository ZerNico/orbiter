//! Base Builder: to a free asteroid (the working map's, or, hunting, the nearest the starmap lists
//! off the ignored maps), its build window opened, the account's modules placed one at a time in
//! the planner's order, and Build pressed once the server enables it; then on to the next asteroid
//! when hunting. Destroyed modules in the hangar are repaired for credits when docked, the hangar
//! read first (Check the hangar before building); with Travel to repair, a trip to the home
//! station's hangar once enough of them wait and there is nothing to place, then back. Our own
//! station met is opened by the opening block, and in its window the builder idle tours our
//! stations to open them. Base Defend and Base Destroyer borrow it for a bounded build trip.

use std::collections::{BTreeMap, BTreeSet};

use orbiter_protocol::BattleStationErrorCommandErrorType as Error;

use super::{Blocks, Care, Tour, enemies, fit_minutes, nearest_map, opening_prime};
use crate::api::ShipKind;
use crate::api::{
    BaseBuilderSettings, Profile, StationBuildSettings, StationRepairSettings,
    StationRestockSettings,
};
use crate::game::atlas::Atlas;
use crate::game::behaviours::auto_loadout::{EquipOrder, dock_spot};
use crate::game::bot::{Module, Orders};
use crate::game::cbs::{self, CbsOrder, Placement, Policy, Side, Standing};
use crate::game::company::home_map;
use crate::game::geometry::distance;
use crate::game::world::{Ms, World, due, map_name, mins, secs_left};

/// The build window is asked for this often, and given up after so many asks.
const ASK_GAP: Ms = 4000;
const ASKS: u32 = 5;
/// An asteroid that didn't answer, or that somebody else builds on, is left this long.
const LEAVE_FOR: Ms = 600_000;
/// A placement not seen placed after this is asked about again (the window re-read).
const PLACE_WAIT: Ms = 5000;
/// A build asked for and not under way after this is asked for again.
const BUILD_WAIT: Ms = 10_000;
/// The hangar's list waited for this long, then what's known is repaired.
const LIST_WAIT: Ms = 15_000;
/// A repair not answered (or refused) after this: the module's left out.
const REPAIR_WAIT: Ms = 5000;
/// A hangar trip gives up after this, and the repairs rest this long.
const TRIP_BUDGET: Ms = 240_000;
/// An opening trip gives up after this; a map of ours seen to is left this long.
const OPENING_BUDGET: Ms = 180_000;
const OPENING_EVERY: Ms = 1_800_000;

/// What a step at an asteroid came to.
#[derive(Debug, Clone, PartialEq)]
pub enum Step {
    /// Still at it.
    Working,
    /// No free asteroid here.
    NoAsteroid,
    /// Somebody else is building on it.
    Taken,
    /// Our build is under way.
    Started,
    /// Nothing left to place, and the server hasn't enabled Build (or Start the build is off).
    Exhausted,
    /// It can't go on here, for this reason.
    Blocked(String),
}

#[derive(Default)]
pub struct BaseBuilder {
    status: String,
    /// Hunting: the free asteroids' maps in turn.
    tour: Tour,
    /// The asteroid whose window was asked for: its asset, asks, the last.
    asked: Option<(i32, u32, Ms)>,
    pending: Option<(Placement, Ms)>,
    /// Slots that refused a type, items the server won't take.
    refused: BTreeSet<(i32, i16)>,
    rejected: BTreeSet<i32>,
    /// The build asked for: its asteroid and when.
    build_sent: Option<(i32, Ms)>,
    /// Builds of ours started, by the asteroid's asset.
    ours: BTreeSet<i32>,
    /// A trip to the home station's hangar, since when.
    hangar_trip: Option<Ms>,
    /// The hangar's list to be asked for again, and when it was; the hangar read once.
    reread: bool,
    list_asked: Option<Ms>,
    surveyed: bool,
    /// The repair sent last (the module, when), the modules it didn't take, and repairs rest
    /// until then.
    repair_sent: Option<(i64, Ms)>,
    unrepairable: BTreeSet<i64>,
    repairs_off_until: Ms,
    /// Our station's opening; an opening trip's map and since when, and our maps seen to (left
    /// until then).
    care: Care,
    opening_trip: Option<(u32, Ms)>,
    opened: BTreeMap<u32, Ms>,
    /// The last step had nothing to do here.
    idle: bool,
}

/// The destroyed modules in the hangar it may repair, cheapest first: within the credit
/// ceiling (unpriced ones only without one), the credits there, not refused.
fn repairable(world: &World, s: &BaseBuilderSettings, skip: &BTreeSet<i64>) -> Vec<(i64, f64)> {
    let credits = world.credits() as f64;
    let ceiling = f64::from(s.max_credits_per_repair);
    let mut list: Vec<(i64, f64)> = (world.station_modules.iter())
        .filter(|(id, m)| m.destroyed() && !skip.contains(id))
        .filter(|(_, m)| ceiling <= 0.0 || (m.repair_cost > 0.0 && m.repair_cost <= ceiling))
        .filter(|(_, m)| m.repair_cost <= credits)
        .map(|(&id, m)| (id, m.repair_cost))
        .collect();
    list.sort_by(|a, b| a.1.total_cmp(&b.1));
    list
}

impl BaseBuilder {
    pub fn new(_seed: u64) -> Self {
        Self::default()
    }

    /// Docked: the hangar read when wanted, then its destroyed modules repaired one at a time;
    /// `true` while that has the ship. A trip ends with nothing left to repair.
    fn hangar(
        &mut self,
        world: &World,
        s: &BaseBuilderSettings,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let survey = s.survey_hangar_on_start && !self.surveyed;
        if !world.equip_ready
            || !(s.repair_destroyed_modules || survey || self.hangar_trip.is_some())
        {
            return false;
        }
        if self.reread || (world.station_modules_at.is_none() && self.list_asked.is_none()) {
            orders.equip.push(EquipOrder::List);
            self.list_asked = Some(now);
            self.reread = false;
        }
        let fresh = (world.station_modules_at)
            .is_some_and(|at| self.list_asked.is_none_or(|asked| at >= asked));
        let waited = self
            .list_asked
            .is_some_and(|asked| now >= asked + LIST_WAIT);
        if !fresh && !waited {
            orders.stop = world.hero.as_ref().is_some_and(|h| h.motion.moving(now));
            self.status = "Reading the hangar".into();
            return true;
        }
        self.surveyed = true;
        if s.repair_destroyed_modules && now >= self.repairs_off_until {
            if let Some((item, at)) = self.repair_sent
                && now >= at + REPAIR_WAIT
                && world
                    .station_modules
                    .get(&item)
                    .is_some_and(|m| m.destroyed())
            {
                tracing::info!("base builder: module {item} was not repaired; leaving it");
                self.unrepairable.insert(item);
                self.repair_sent = None;
            }
            if let Some(&(item, cost)) = repairable(world, s, &self.unrepairable).first() {
                if self.repair_sent.is_none_or(|(i, _)| i != item) {
                    tracing::info!(
                        "base builder: repairing destroyed module {item} for {cost} credits"
                    );
                    orders.equip.push(EquipOrder::RepairModule(item));
                    self.repair_sent = Some((item, now));
                }
                let loot = world
                    .station_modules
                    .get(&item)
                    .map_or("", |m| m.loot.as_str());
                self.status = format!("Repairing destroyed module {loot} ({cost:.0} credits)");
                return true;
            }
        }
        if self.hangar_trip.take().is_some() {
            self.status = "Nothing left to repair, back to building".into();
        }
        false
    }

    /// A trip to the hangar: to read it (Check the hangar before building, not known yet) or to
    /// repair, with Travel to repair, enough modules waiting.
    fn want_hangar_trip(&mut self, world: &World, s: &BaseBuilderSettings, now: Ms) -> bool {
        if self.hangar_trip.is_some() || world.equip_ready || now < self.repairs_off_until {
            return false;
        }
        if !s.travel_to_repair {
            self.surveyed |= world.station_modules_at.is_none();
            return false;
        }
        let survey =
            s.survey_hangar_on_start && !self.surveyed && world.station_modules_at.is_none();
        let waiting = repairable(world, s, &self.unrepairable).len();
        let repair = s.repair_destroyed_modules
            && waiting > 0
            && waiting >= s.min_modules_per_repair_trip.max(1) as usize;
        if !(survey || repair) {
            return false;
        }
        tracing::info!(
            "base builder: {}",
            if repair {
                format!("{waiting} destroyed module(s): going to the hangar to repair them")
            } else {
                "going to the hangar to read it before building".into()
            }
        );
        self.hangar_trip = Some(now);
        self.reread = true;
        true
    }

    /// On a hangar trip, at home: to the dock. `true` while the trip has the ship.
    fn go_dock(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        let Some(since) = self.hangar_trip else {
            return false;
        };
        let Some(hero) = &world.hero else { return true };
        if now >= since + TRIP_BUDGET {
            self.hangar_trip = None;
            self.surveyed = true;
            self.repairs_off_until = now + LEAVE_FOR;
            self.status = "Could not dock to repair, giving the repairs up for a while".into();
            return false;
        }
        orders.mode = Some(profile.configs.roam);
        if world.map_id.is_none() || world.map_id != home_map(hero.faction) {
            self.status = "Travelling to the hangar".into();
            return true;
        }
        let here = hero.motion.at(now);
        if let Some((at, what)) = dock_spot(world, hero.faction, here) {
            if distance(hero.motion.to, at) > 50.0 && distance(here, at) > 50.0 {
                orders.move_to = Some(at);
            }
            self.status = format!("Going to the {what} to repair");
        } else {
            self.status = "Nowhere found to open a hangar".into();
        }
        true
    }

    /// Our station here opened by the opening block; `true` while it works. A map seen to is left a
    /// while.
    fn opening(
        &mut self,
        world: &World,
        s: &BaseBuilderSettings,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let o = &s.station_opening;
        if !(o.enabled || o.open_below_shield_min > 0) {
            self.opening_trip = None;
            return false;
        }
        let Some(map) = world.map_id else {
            return false;
        };
        let bases = cbs::bases(world);
        let Some(ours) = bases.iter().find(|b| b.side == Side::Ours) else {
            // An opening trip here and no station in sight: where the starmap puts it, else done.
            if let Some((goal, since)) = self.opening_trip
                && goal == map
            {
                let here = world.hero_at(now);
                match here.and_then(|h| cbs::search(world, &[Standing::Own], h)) {
                    Some(spot) if now < since + OPENING_BUDGET => {
                        orders.move_to = Some(spot);
                        self.status = "Looking for our station to open it".into();
                        return true;
                    }
                    _ => self.seen_to(map, now),
                }
            }
            return false;
        };
        // The opening block alone: repair and restock are off by default.
        let blocks = Blocks {
            repair: &StationRepairSettings::default(),
            restock: &StationRestockSettings::default(),
            opening: o,
        };
        if let Some(what) = self.care.tick(world, ours, &blocks, now, orders) {
            self.status = format!("Our station: {what}");
            return true;
        }
        if world.cbs.status.contains_key(&ours.hull)
            || self
                .opening_trip
                .is_some_and(|(_, since)| now >= since + OPENING_BUDGET)
        {
            self.seen_to(map, now);
        }
        false
    }

    fn seen_to(&mut self, map: u32, now: Ms) {
        self.opened.insert(map, now + OPENING_EVERY);
        if self.opening_trip.is_some_and(|(g, _)| g == map) {
            self.opening_trip = None;
        }
    }

    /// Idle in the opening window: the nearest of our stations not seen to lately.
    fn opening_tour(&mut self, world: &World, s: &BaseBuilderSettings, atlas: &Atlas, now: Ms) {
        let o = &s.station_opening;
        self.opened.retain(|_, until| *until > now);
        if !self.idle || !opening_prime(o, world, now) || self.opening_trip.is_some() {
            return;
        }
        let maps: Vec<u32> = (world.cbs.maps(Standing::Own).into_iter())
            .filter(|m| !self.opened.contains_key(m))
            .collect();
        if let Some(map) = nearest_map(atlas, world.map_id, &maps) {
            tracing::info!("base builder: opening trip to {}", map_name(map));
            self.opening_trip = Some((map, now));
        }
    }

    /// One step at the asteroid here (placing to building), its status set.
    pub fn step(
        &mut self,
        world: &World,
        settings: &BaseBuilderSettings,
        now: Ms,
        orders: &mut Orders,
    ) -> Step {
        let Some(hero) = &world.hero else {
            return Step::Working;
        };
        let here = hero.motion.at(now);
        let Some((asset, rock, building)) = cbs::asteroid(world) else {
            if let Some(spot) = cbs::search(world, &[Standing::Asteroid], here) {
                orders.move_to = Some(spot);
                self.status = "Flying to where the starmap puts the asteroid".into();
                return Step::Working;
            }
            self.status = "No free asteroid here".into();
            return Step::NoAsteroid;
        };
        let at = (rock.x, rock.y);
        let countdown = world.cbs.countdown.contains_key(&asset);
        if building || countdown {
            if self.ours.contains(&asset) || self.build_sent.is_some_and(|(a, _)| a == asset) {
                self.ours.insert(asset);
                self.status = match world.cbs.countdown.get(&asset) {
                    Some(&(secs, t)) => {
                        let left = secs_left(i64::from(secs), t, now);
                        format!("Building, {}m left", left.max(0) / 60)
                    }
                    None => "Building".into(),
                };
                return Step::Started;
            }
            self.status = "The asteroid here is already being built".into();
            return Step::Taken;
        }
        if distance(here, at) > f64::from(settings.approach_distance) {
            orders.move_to = Some(at);
            self.status = "Approaching the asteroid".into();
            return Step::Working;
        }
        let window = world.cbs.build.as_ref().filter(|b| b.asset == asset);
        let Some(window) = window else {
            let (tries, last) = match self.asked {
                Some((a, n, t)) if a == asset => (n, Some(t)),
                _ => (0, None),
            };
            if tries >= ASKS && last.is_some_and(|t| now >= t + ASK_GAP) {
                self.asked = None;
                return Step::Blocked("the asteroid did not answer 5 activations".into());
            }
            if due(last, ASK_GAP, now) {
                orders.cbs.push(CbsOrder::Open(asset));
                self.asked = Some((asset, tries + 1, now));
            }
            self.status = "Opening the build window".into();
            return Step::Working;
        };
        // The placement in hand: placed, refused, or asked about again.
        if let Some((p, sent)) = self.pending {
            if window.placed.iter().any(|m| m.item == p.item) {
                self.pending = None;
            } else if let Some(error) = world.cbs.refused_since(sent) {
                match error {
                    Error::SATELLITE_ONLY
                    | Error::HUB_ONLY
                    | Error::MAX_NUMBER_OF_MODULE_TYPE_EXCEEDED => {
                        self.refused.insert((p.slot, p.kind as i16));
                    }
                    _ => {
                        self.rejected.insert(p.item);
                    }
                }
                self.pending = None;
            } else if now >= sent + PLACE_WAIT {
                orders.cbs.push(CbsOrder::Open(asset));
                self.rejected.insert(p.item);
                self.pending = None;
            } else {
                self.status = "Waiting for the slot to fill".into();
                return Step::Working;
            }
        }
        let stock: Vec<cbs::Module> = (window.stock.iter())
            .filter(|m| !self.rejected.contains(&m.item))
            .cloned()
            .collect();
        let policy = Policy::from(&settings.policy);
        let next = cbs::next_placement(&window.placed, &stock, &self.refused, policy);
        let build_now = window.build_ready
            && settings.start_build
            && (settings.build_when_available || next.is_none());
        if build_now && self.build_sent.is_none_or(|(_, t)| now >= t + BUILD_WAIT) {
            let minutes = fit_minutes(settings.build_min as i32, window.minutes);
            orders.cbs.push(CbsOrder::Build {
                station: window.station,
                minutes,
            });
            self.build_sent = Some((asset, now));
            self.status = format!("Starting the build ({minutes} min)");
            return Step::Working;
        }
        if let Some(p) = next {
            orders.cbs.push(CbsOrder::Equip {
                station: window.station,
                item: p.item,
                slot: p.slot,
                replace: false,
            });
            self.pending = Some((p, now));
            self.status = format!("Placing a module into slot {}", p.slot);
            return Step::Working;
        }
        self.status = if window.build_ready {
            "Ready to build, but Start the build is off".into()
        } else {
            "No module left to place and the server has not enabled Build".into()
        };
        Step::Exhausted
    }

    pub fn status(&self) -> &str {
        &self.status
    }

    /// Leave this map for a while.
    fn leave(&mut self, map: u32, now: Ms) {
        self.tour.leave(map, now + LEAVE_FOR);
    }

    /// The next free asteroid's map the starmap lists, off the ignored maps and those left.
    fn hunt(&mut self, world: &World, settings: &BaseBuilderSettings, atlas: &Atlas, now: Ms) {
        let maps: Vec<u32> = (world.cbs.maps(Standing::Asteroid).into_iter())
            .filter(|m| !settings.ignored_maps.contains(m))
            .collect();
        self.tour.pick(atlas, world.map_id, &maps, now);
    }
}

impl Module for BaseBuilder {
    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let settings = &profile.base_builder;
        let Some(map) = world.map_id else { return };
        if self.hangar(world, settings, now, orders) || self.go_dock(world, profile, now, orders) {
            return;
        }
        if self.opening(world, settings, now, orders) {
            return;
        }
        if self.opening_trip.is_some_and(|(g, _)| g != map)
            || self.tour.goal.is_some_and(|g| g != map)
        {
            return;
        }
        orders.mode = Some(profile.configs.roam);
        let step = self.step(world, settings, now, orders);
        self.idle = step != Step::Working;
        if self.idle && self.want_hangar_trip(world, settings, now) {
            self.status = "Going to the hangar".into();
            return;
        }
        match step {
            Step::Working | Step::Exhausted => {}
            Step::Started | Step::Taken | Step::NoAsteroid if settings.hunt_next_asteroid => {
                self.leave(map, now);
                self.status = format!("{}; looking for the next asteroid", self.status);
            }
            Step::Blocked(why) => {
                self.leave(map, now);
                self.status = format!("Not building on {}: {why}", map_name(map));
            }
            _ => {}
        }
    }

    fn travel(&mut self, world: &World, profile: &Profile, atlas: &Atlas, now: Ms) -> Option<u32> {
        let settings = &profile.base_builder;
        if self.hangar_trip.is_some() {
            let home = world.hero.as_ref().and_then(|h| home_map(h.faction));
            return if world.equip_ready {
                world.map_id
            } else {
                home
            };
        }
        self.opening_tour(world, settings, atlas, now);
        if let Some((map, _)) = self.opening_trip {
            return Some(map);
        }
        if !settings.hunt_next_asteroid {
            return profile.working_map;
        }
        let here_free = world.map_id.is_some_and(|m| {
            !self.tour.skipped(m) && cbs::asteroid(world).is_some_and(|(_, _, building)| !building)
        });
        if here_free {
            self.tour.goal = world.map_id;
        } else if self.tour.goal.is_none() {
            self.hunt(world, settings, atlas, now);
            if self.tour.goal.is_none() {
                self.status = if world.cbs.starmap_at.is_none() {
                    "The starmap has sent no free asteroids".into()
                } else {
                    "No free asteroid anywhere, waiting".into()
                };
            }
        }
        self.tour.goal.or(profile.working_map)
    }

    fn status(&self, _: &Profile) -> Option<String> {
        (!self.status.is_empty()).then(|| self.status.clone())
    }

    fn joined(&mut self) {
        self.asked = None;
        self.pending = None;
        self.build_sent = None;
        self.list_asked = None;
        self.repair_sent = None;
        self.care.joined();
    }
}

/// A bounded build trip for Base Defend and Base Destroyer: the builder works the asteroid here
/// until our build is under way, it can't, the time's up or more enemies than allowed attack us or
/// the allies beside us.
#[derive(Default)]
pub struct BuildTrip {
    pub builder: BaseBuilder,
    started: Option<Ms>,
}

impl BuildTrip {
    /// `Some(status)` while the trip has the ship.
    pub fn tick(
        &mut self,
        world: &World,
        profile: &Profile,
        block: &StationBuildSettings,
        now: Ms,
        orders: &mut Orders,
    ) -> Option<String> {
        let start = *self.started.get_or_insert(now);
        if now >= start + mins(block.max_min) {
            return self.over("the time is up");
        }
        let hero = world.hero.as_ref()?;
        let here = hero.motion.at(now);
        let faction = hero.faction;
        let ally_radius = f64::from(block.ally_radius);
        let with_us: BTreeSet<i32> = (world.ships.values())
            .filter(|s| s.kind(faction) == ShipKind::Ally)
            .filter(|s| distance(s.motion.at(now), here) <= ally_radius)
            .map(|s| s.user_id)
            .chain([hero.user_id])
            .collect();
        let attacking = enemies(world, here, ally_radius * 2.0, now)
            .into_iter()
            .filter(|e| e.laser_target.is_some_and(|t| with_us.contains(&t)))
            .count();
        if attacking > block.max_attackers as usize {
            return self.over(&format!("{attacking} shooting"));
        }
        orders.mode = Some(profile.configs.roam);
        match self.builder.step(world, &profile.base_builder, now, orders) {
            Step::Working => Some(format!("Building ({})", self.builder.status())),
            Step::Started => self.over("our build is under way"),
            Step::Exhausted => Some(format!("Building ({})", self.builder.status())),
            Step::Taken => self.over("the asteroid here is already under construction"),
            Step::NoAsteroid => self.over("no asteroid here"),
            Step::Blocked(why) => self.over(&why),
        }
    }

    fn over(&mut self, why: &str) -> Option<String> {
        self.started = None;
        self.builder.status = format!("Build trip over: {why}");
        None
    }

    /// The last trip's end, for the log.
    pub fn last(&self) -> &str {
        self.builder.status()
    }

    pub fn running(&self) -> bool {
        self.started.is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing;
    use super::*;
    use orbiter_protocol::{
        AssetType, AsteroidProgressCommand, AvailableModulesCommand,
        BattleStationBuildingUiInitializationCommand, Message, ModuleType, StationModuleModule,
    };

    fn world() -> World {
        let mut w = testing::world(13, 1000, 1000);
        testing::asset(&mut w, 7, AssetType::ASTEROID, "", 0, 1100, 1000);
        w
    }

    fn module(
        item: i32,
        slot: i32,
        kind: ModuleType,
        level: i32,
    ) -> Option<Box<StationModuleModule>> {
        Some(Box::new(StationModuleModule {
            itemId: item,
            slotId: slot,
            r#type: kind,
            currentHitpoints: 100,
            maxHitpoints: 100,
            upgradeLevel: level,
            ..Default::default()
        }))
    }

    #[test]
    fn opens_the_window_places_modules_and_presses_build() {
        let mut w = world();
        let settings = BaseBuilderSettings::default();
        let mut b = BaseBuilder::new(1);
        let mut orders = Orders::default();
        assert_eq!(b.step(&w, &settings, 0, &mut orders), Step::Working);
        assert_eq!(orders.cbs, vec![CbsOrder::Open(7)]);
        w.apply(
            &Message::BattleStationBuildingUiInitializationCommand(
                BattleStationBuildingUiInitializationCommand {
                    mapAssetId: 7,
                    battleStationId: 70,
                    availableModules: Some(Box::new(AvailableModulesCommand {
                        modules: vec![module(100, 0, ModuleType::HULL, 16)],
                    })),
                    buildTimeInMinutesMin: 10,
                    buildTimeInMinutesMax: 120,
                    buildTimeInMinutesIncrement: 10,
                    ..Default::default()
                },
            ),
            1000,
        );
        let mut orders = Orders::default();
        b.step(&w, &settings, 1000, &mut orders);
        assert_eq!(
            orders.cbs,
            vec![CbsOrder::Equip {
                station: 70,
                item: 100,
                slot: 0,
                replace: false
            }]
        );
        // Placed, and the server enables Build: 30 minutes, on the window's steps.
        w.apply(
            &Message::AsteroidProgressCommand(AsteroidProgressCommand {
                battleStationId: 70,
                buildButtonActive: true,
                state: Some(Box::new(orbiter_protocol::EquippedModulesModule {
                    modules: vec![module(100, 0, ModuleType::HULL, 16)],
                })),
                ..Default::default()
            }),
            2000,
        );
        let mut orders = Orders::default();
        b.step(&w, &settings, 2000, &mut orders);
        assert_eq!(
            orders.cbs,
            vec![CbsOrder::Build {
                station: 70,
                minutes: 30
            }]
        );
    }

    #[test]
    fn a_slot_refusing_a_type_is_learned() {
        let mut w = world();
        let settings = BaseBuilderSettings::default();
        let mut b = BaseBuilder::new(1);
        w.apply(
            &Message::BattleStationBuildingUiInitializationCommand(
                BattleStationBuildingUiInitializationCommand {
                    mapAssetId: 7,
                    battleStationId: 70,
                    availableModules: Some(Box::new(AvailableModulesCommand {
                        modules: vec![module(5, 0, ModuleType::LASER_HIGH_RANGE, 15)],
                    })),
                    ..Default::default()
                },
            ),
            0,
        );
        let mut orders = Orders::default();
        b.step(&w, &settings, 0, &mut orders);
        assert!(matches!(orders.cbs[0], CbsOrder::Equip { slot: 2, .. }));
        w.apply(
            &Message::BattleStationErrorCommand(orbiter_protocol::BattleStationErrorCommand {
                r#type: Error::HUB_ONLY,
            }),
            500,
        );
        let mut orders = Orders::default();
        b.step(&w, &settings, 1000, &mut orders);
        assert!(matches!(orders.cbs[0], CbsOrder::Equip { slot: 3, .. }));
    }

    /// The hangar's list with these station modules: id, hit points, repair price.
    fn hangar(w: &mut World, modules: &[(i64, i32, f64)]) {
        use orbiter_protocol::{
            HangarShipEquipmentInventoryItem, HangarShipsCommand, InventoryItemPack,
        };
        let items = (modules.iter())
            .map(|&(id, hp, cost)| {
                Some(Box::new(HangarShipEquipmentInventoryItem {
                    itemid: id,
                    lootId: "module_ltm-hr".into(),
                    lootType: "net.bigpoint.darkorbit.asset.module.StationModuleType".into(),
                    currentHitPoints: hp,
                    maxHitPoints: 1000,
                    moduleRepairCosts: cost,
                    ..Default::default()
                }))
            })
            .collect();
        w.apply(
            &Message::HangarShipsCommand(HangarShipsCommand {
                items: vec![Some(Box::new(InventoryItemPack { items }))],
                ..Default::default()
            }),
            0,
        );
    }

    #[test]
    fn docked_it_repairs_the_cheapest_destroyed_module_within_the_ceiling() {
        let mut w = world();
        hangar(
            &mut w,
            &[(1, 0, 9_000_000.0), (2, 0, 200_000.0), (3, 1000, 50.0)],
        );
        assert_eq!(w.station_modules.len(), 3);
        w.equip_ready = true;
        w.hero.as_mut().unwrap().credits = 10_000_000;
        let profile = Profile::default();
        let mut b = BaseBuilder::new(1);
        let mut orders = Orders::default();
        b.tick(&w, &profile, 0, &mut orders);
        assert_eq!(orders.equip, vec![EquipOrder::RepairModule(2)]);
        // Repaired: the dearer one is over the 5,000,000 ceiling; back to building.
        w.apply(
            &Message::HangarShipRepairModuleCommand(
                orbiter_protocol::HangarShipRepairModuleCommand {
                    resultId: 1,
                    itemId: 2,
                    currentHitPoints: 1000,
                    maxHitPoints: 1000,
                    ..Default::default()
                },
            ),
            1000,
        );
        let mut orders = Orders::default();
        b.tick(&w, &profile, 1000, &mut orders);
        assert!(orders.equip.is_empty());
        assert_eq!(orders.cbs, vec![CbsOrder::Open(7)]);
    }

    #[test]
    fn enough_destroyed_modules_and_nothing_to_place_make_a_trip_home() {
        let mut w = testing::world(13, 1000, 1000);
        hangar(&mut w, &[(1, 0, 100.0), (2, 0, 100.0)]);
        w.hero.as_mut().unwrap().credits = 1000;
        let mut profile = Profile::default();
        let atlas = Atlas::known();
        let mut b = BaseBuilder::new(1);
        // Two waiting, trips for three: no asteroid here, and no trip.
        b.tick(&w, &profile, 0, &mut Orders::default());
        assert_eq!(b.travel(&w, &profile, &atlas, 0), None);
        profile.base_builder.min_modules_per_repair_trip = 2;
        b.tick(&w, &profile, 1000, &mut Orders::default());
        assert_eq!(b.travel(&w, &profile, &atlas, 1000), Some(1), "home: 1-1");
        // Travel to repair off: never a trip.
        profile.base_builder.travel_to_repair = false;
        let mut b = BaseBuilder::new(1);
        b.tick(&w, &profile, 0, &mut Orders::default());
        assert_eq!(b.travel(&w, &profile, &atlas, 0), None);
    }

    #[test]
    fn hunting_goes_to_the_nearest_free_asteroid_off_the_ignored_maps() {
        let mut w = world();
        w.stations.clear();
        w.apply(
            &Message::StarmapStationCommand(orbiter_protocol::StarmapStationCommand {
                currentServerTimestamp: 0,
                stations: [
                    (14, orbiter_protocol::StationStatus::ASTEROID),
                    (15, orbiter_protocol::StationStatus::ASTEROID),
                ]
                .into_iter()
                .map(|(map, status)| {
                    Some(Box::new(orbiter_protocol::StarmapStationInfo {
                        mapId: map,
                        status,
                        ..Default::default()
                    }))
                })
                .collect(),
            }),
            0,
        );
        let mut profile = Profile::default();
        profile.base_builder.hunt_next_asteroid = true;
        profile.base_builder.ignored_maps = vec![14];
        let mut b = BaseBuilder::new(1);
        assert_eq!(b.travel(&w, &profile, &Atlas::known(), 0), Some(15));
    }
}
