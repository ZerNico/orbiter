//! Clan battle stations as the game tells of them: the starmap's asteroids and stations, a station's hull and modules on
//! the map with their hitpoints and shield, the build and management windows an asteroid or a
//! station opens, and the requests that place modules, start a build, repair and open a station.
//! The tour of station maps, the ring's slot offsets and which hull a module belongs to come from
//! the starmap and the modules on the map.

use std::collections::{BTreeMap, BTreeSet};

use orbiter_protocol::{
    BattleStationErrorCommandErrorType, BuildStationRequest, ClanBattleStationInfoRequest,
    DeflectorShieldStatusChangeRequest, EmergencyRepairRequest, EquipModuleRequest,
    MapAssetActivationRequest, Message, ModuleType, StationModuleModule, StationStatus,
};

use super::world::{Ms, Station, World, secs_left};
use crate::api::ModulePolicySettings;
use crate::game::geometry::distance;

/// A module belongs to the hull nearest it within this (a guess).
const MATCH_RADIUS: f64 = 1000.0;
/// The hub's slots, the hull and the deflector; the ring's are the others up to the last.
pub const HUB_SLOTS: [i32; 2] = [0, 1];
pub const LAST_SLOT: i32 = 9;
/// An asteroid being built on carries this visual modifier (`BATTLESTATION_CONSTRUCTING`, 37).
const CONSTRUCTING: i16 = 37;

/// Not seen yet where the starmap puts it: fly there first, `Some(spot)` while farther than
/// this from it.
const SEARCH_REACHED: f64 = 1000.0;

/// The boosters, in placing order after the repair module.
const BOOSTERS: [ModuleType; 3] = [
    ModuleType::HONOR_BOOSTER,
    ModuleType::EXPERIENCE_BOOSTER,
    ModuleType::DAMAGE_BOOSTER,
];

const LASERS: [ModuleType; 3] = [
    ModuleType::LASER_HIGH_RANGE,
    ModuleType::LASER_MID_RANGE,
    ModuleType::LASER_LOW_RANGE,
];

const ROCKETS: [ModuleType; 2] = [
    ModuleType::ROCKET_MID_ACCURACY,
    ModuleType::ROCKET_LOW_ACCURACY,
];

/// An asteroid or station on the starmap (`StarmapStationInfo`).
#[derive(Debug, Clone, PartialEq)]
pub struct StarmapStation {
    pub map: u32,
    /// Where on its map, in percent of its width and height.
    pub x_pct: i32,
    pub y_pct: i32,
    pub standing: Standing,
    pub clan: String,
    pub name: String,
}

/// What a starmap entry is to us (`StationStatus`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Standing {
    Asteroid,
    Own,
    Neutral,
    Hostile,
}

/// A station module, placed or in stock (`StationModuleModule`).
#[derive(Debug, Clone, PartialEq)]
pub struct Module {
    pub item: i32,
    pub slot: i32,
    pub kind: ModuleType,
    pub hp: i32,
    pub hp_max: i32,
    pub level: i32,
    pub owner: String,
    pub installing_secs: i32,
    pub repair_secs: i32,
    pub repair_cost: i32,
}

impl Module {
    fn of(m: &StationModuleModule) -> Self {
        Self {
            item: m.itemId,
            slot: m.slotId,
            kind: m.r#type,
            hp: m.currentHitpoints,
            hp_max: m.maxHitpoints,
            level: m.upgradeLevel,
            owner: m.ownerName.clone(),
            installing_secs: m.installationSecondsLeft,
            repair_secs: m.emergencyRepairSecondsLeft,
            repair_cost: m.emergencyRepairCost,
        }
    }

    /// Its share of its hitpoints, 0 to 1.
    pub fn health(&self) -> f64 {
        if self.hp_max <= 0 {
            1.0
        } else {
            f64::from(self.hp) / f64::from(self.hp_max)
        }
    }

    /// Hitpoints left (a destroyed module in stock has none).
    pub fn usable(&self) -> bool {
        self.hp > 0 || self.hp_max <= 0
    }
}

fn modules(list: &[Option<Box<StationModuleModule>>]) -> Vec<Module> {
    list.iter().flatten().map(|m| Module::of(m)).collect()
}

/// A station's state, as its management window says (`BattleStationStatusCommand`).
#[derive(Debug, Clone, PartialEq)]
pub struct Status {
    pub station: i32,
    pub name: String,
    pub shielded: bool,
    /// The deflector's seconds: shielded, until it opens; open, until it shields again.
    pub shield_secs: i32,
    pub modules: Vec<Module>,
    pub at: Ms,
}

impl Status {
    /// The deflector's seconds left now.
    pub fn secs_left(&self, now: Ms) -> i64 {
        secs_left(i64::from(self.shield_secs), self.at, now)
    }
}

/// An asteroid's build window (`BattleStationBuildingUiInitializationCommand`, kept up by
/// `AsteroidProgressCommand` and `AvailableModulesCommand`).
#[derive(Debug, Clone, PartialEq)]
pub struct BuildWindow {
    pub asset: i32,
    pub station: i32,
    pub own_progress: f32,
    pub best_progress: f32,
    pub build_ready: bool,
    pub placed: Vec<Module>,
    pub stock: Vec<Module>,
    /// Build time in minutes: its least, most and step.
    pub minutes: (i32, i32, i32),
    pub at: Ms,
}

/// A station's management window (`BattleStationManagementUiInitializationCommand`).
#[derive(Debug, Clone, PartialEq)]
pub struct ManageWindow {
    pub asset: i32,
    pub station: i32,
    pub stock: Vec<Module>,
    /// The deflector's down time in minutes: least, most, step; and whether it may be taken down.
    pub open_minutes: (i32, i32, i32),
    pub can_open: bool,
    pub at: Ms,
}

/// What the game said about stations.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Cbs {
    /// The starmap's list, once it came (`StarmapStationCommand`), and when.
    pub starmap: Vec<StarmapStation>,
    pub starmap_at: Option<Ms>,
    /// The server's clock (Unix ms, UTC) as the starmap last said, and when.
    pub server_time: Option<(i64, Ms)>,
    /// Hitpoints, most, and shielded, of the assets here (`AssetInfoCommand`).
    pub hp: BTreeMap<i32, (i64, i64, bool)>,
    /// Assets here being built on (`BATTLESTATION_CONSTRUCTING`).
    pub constructing: BTreeSet<i32>,
    /// Station states by their asset here (`BattleStationStatusCommand`).
    pub status: BTreeMap<i32, Status>,
    pub build: Option<BuildWindow>,
    pub manage: Option<ManageWindow>,
    /// A build's countdown by its asset (`BattleStationBuildingStateCommand`): seconds, when.
    pub countdown: BTreeMap<i32, (i32, Ms)>,
    /// The last refusal and when (`BattleStationErrorCommand`).
    pub error: Option<(BattleStationErrorCommandErrorType, Ms)>,
    /// When the server last said the hero is out of a station's range.
    pub out_of_range: Option<Ms>,
}

impl Cbs {
    pub fn apply(&mut self, message: &Message, now: Ms) {
        match message {
            Message::StarmapStationCommand(list) => {
                self.starmap = (list.stations.iter().flatten())
                    .filter_map(|s| {
                        Some(StarmapStation {
                            map: u32::try_from(s.mapId).ok()?,
                            x_pct: s.xPositionPercentage,
                            y_pct: s.yPositionPercentage,
                            standing: match s.status {
                                StationStatus::ASTEROID => Standing::Asteroid,
                                StationStatus::OWN_STATION => Standing::Own,
                                StationStatus::NEUTRAL_STATION => Standing::Neutral,
                                StationStatus::HOSTILE_STATION => Standing::Hostile,
                            },
                            clan: s.clanName.clone(),
                            name: s.asteroidName.clone(),
                        })
                    })
                    .collect();
                self.starmap_at = Some(now);
                if list.currentServerTimestamp > 0 {
                    self.server_time = Some((list.currentServerTimestamp, now));
                }
            }
            Message::AssetCreateCommand(asset) => {
                let building = (asset.modifier.iter().flatten())
                    .any(|m| m.modifier as i16 == CONSTRUCTING && m.activated);
                if building {
                    self.constructing.insert(asset.assetId);
                } else {
                    self.constructing.remove(&asset.assetId);
                }
            }
            Message::VisualModifierCommand(m) if m.modifier as i16 == CONSTRUCTING => {
                if m.activated {
                    self.constructing.insert(m.userId);
                } else {
                    self.constructing.remove(&m.userId);
                }
            }
            Message::AssetRemoveCommand(remove) => {
                self.hp.remove(&remove.uid);
                self.constructing.remove(&remove.uid);
                self.status.remove(&remove.uid);
            }
            Message::AssetInfoCommand(info) => {
                self.hp.insert(
                    info.assetId,
                    (info.hitpoints, info.maxHitpoints, info.shielded),
                );
            }
            Message::BattleStationStatusCommand(s) => self.note_status(s, now),
            Message::BattleStationManagementUiInitializationCommand(ui) => {
                if let Some(s) = &ui.state {
                    self.note_status(s, now);
                }
                self.manage = Some(ManageWindow {
                    asset: ui.mapAssetId,
                    station: ui.battleStationId,
                    stock: (ui.availableModules.as_ref())
                        .map_or_else(Vec::new, |a| modules(&a.modules)),
                    open_minutes: (
                        ui.deflectorShieldMinutesMin,
                        ui.deflectorShieldMinutesMax,
                        ui.deflectorShieldMinutesIncrement,
                    ),
                    can_open: ui.deflectorDeactivationPossible,
                    at: now,
                });
            }
            Message::BattleStationBuildingUiInitializationCommand(ui) => {
                let progress = ui.progress.as_deref();
                self.build = Some(BuildWindow {
                    asset: ui.mapAssetId,
                    station: ui.battleStationId,
                    own_progress: progress.map_or(0.0, |p| p.ownProgress),
                    best_progress: progress.map_or(0.0, |p| p.bestProgress),
                    build_ready: progress.is_some_and(|p| p.buildButtonActive),
                    placed: (progress.and_then(|p| p.state.as_ref()))
                        .map_or_else(Vec::new, |s| modules(&s.modules)),
                    stock: (ui.availableModules.as_ref())
                        .map_or_else(Vec::new, |a| modules(&a.modules)),
                    minutes: (
                        ui.buildTimeInMinutesMin,
                        ui.buildTimeInMinutesMax,
                        ui.buildTimeInMinutesIncrement,
                    ),
                    at: now,
                });
            }
            Message::AsteroidProgressCommand(p) => {
                if let Some(b) = self
                    .build
                    .as_mut()
                    .filter(|b| b.station == p.battleStationId)
                {
                    b.own_progress = p.ownProgress;
                    b.best_progress = p.bestProgress;
                    b.build_ready = p.buildButtonActive;
                    if let Some(state) = &p.state {
                        b.placed = modules(&state.modules);
                    }
                    b.at = now;
                }
            }
            Message::AvailableModulesCommand(a) => {
                let stock = modules(&a.modules);
                if let Some(b) = self.build.as_mut() {
                    b.stock = stock.clone();
                }
                if let Some(m) = self.manage.as_mut() {
                    m.stock = stock;
                }
            }
            Message::BattleStationBuildingStateCommand(s) => {
                self.countdown.insert(s.mapAssetId, (s.secondsLeft, now));
            }
            Message::BattleStationErrorCommand(e) => self.error = Some((e.r#type, now)),
            Message::OutOfBattleStationRangeCommand(_) => {
                self.out_of_range = Some(now);
                self.build = None;
                self.manage = None;
            }
            _ => {}
        }
    }

    fn note_status(&mut self, s: &orbiter_protocol::BattleStationStatusCommand, now: Ms) {
        self.status.insert(
            s.mapAssetId,
            Status {
                station: s.battleStationId,
                name: s.battleStationName.clone(),
                shielded: s.deflectorShieldActive,
                shield_secs: s.deflectorShieldSeconds,
                modules: (s.equipment.as_ref()).map_or_else(Vec::new, |e| modules(&e.modules)),
                at: now,
            },
        );
    }

    /// A new map: what was here is gone; the starmap stays.
    pub fn enter_map(&mut self) {
        self.hp.clear();
        self.constructing.clear();
        self.status.clear();
        self.build = None;
        self.manage = None;
        self.countdown.clear();
    }

    /// The refusal the server gave since `since`, if any.
    pub fn refused_since(&self, since: Ms) -> Option<BattleStationErrorCommandErrorType> {
        self.error.filter(|&(_, at)| at >= since).map(|(e, _)| e)
    }

    /// The maps the starmap puts stations of this standing on.
    pub fn maps(&self, standing: Standing) -> Vec<u32> {
        let mut seen = BTreeSet::new();
        (self.starmap.iter())
            .filter(|s| s.standing == standing && seen.insert(s.map))
            .map(|s| s.map)
            .collect()
    }

    /// An asset is shielded, as its last `AssetInfoCommand` or status said.
    pub fn shielded(&self, asset: i32) -> Option<bool> {
        (self.hp.get(&asset).map(|h| h.2)).or_else(|| self.status.get(&asset).map(|s| s.shielded))
    }
}

/// Where the starmap puts a station of one of these standings on the map the hero is on, in
/// map units (CbsSupport's "flying to where the starmap puts it").
pub fn starmap_spot(world: &World, standings: &[Standing]) -> Option<(i32, i32)> {
    let map = world.map_id?;
    let (w, h) = world.size();
    (world.cbs.starmap.iter())
        .find(|s| s.map == map && standings.contains(&s.standing))
        .map(|s| (w * s.x_pct / 100, h * s.y_pct / 100))
}

pub fn search(world: &World, standings: &[Standing], here: (i32, i32)) -> Option<(i32, i32)> {
    starmap_spot(world, standings).filter(|&spot| distance(here, spot) > SEARCH_REACHED)
}

/// What a station on the map is to us.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Side {
    Ours,
    Friendly,
    Hostile,
}

/// A battle station here: its hull (an asset of kind `battlestation`) and the modules round it.
#[derive(Debug, Clone, PartialEq)]
pub struct Base {
    pub hull: i32,
    pub x: i32,
    pub y: i32,
    pub side: Side,
    /// Its modules (`satellite` assets) by asset id.
    pub modules: Vec<i32>,
}

fn side(world: &World, station: &Station) -> Side {
    let clan = world.hero.as_ref().map_or(0, |h| h.clan_id);
    if clan != 0 && station.clan_id == clan {
        Side::Ours
    } else if station.clan_friend == Some(true) {
        Side::Friendly
    } else {
        Side::Hostile
    }
}

/// The battle stations on the map, each with its modules.
pub fn bases(world: &World) -> Vec<Base> {
    let mut bases: Vec<Base> = (world.stations.iter())
        .filter(|(_, s)| s.kind == "battlestation")
        .map(|(&id, s)| Base {
            hull: id,
            x: s.x,
            y: s.y,
            side: side(world, s),
            modules: Vec::new(),
        })
        .collect();
    for (&id, s) in world.stations.iter().filter(|(_, s)| s.kind == "satellite") {
        let nearest = (bases.iter_mut())
            .map(|b| (distance((b.x, b.y), (s.x, s.y)), b))
            .filter(|(d, _)| *d <= MATCH_RADIUS)
            .min_by(|a, b| a.0.total_cmp(&b.0));
        if let Some((_, base)) = nearest {
            base.modules.push(id);
        }
    }
    bases
}

/// A free asteroid here (an `asteroid` asset), and whether somebody's building on it.
pub fn asteroid(world: &World) -> Option<(i32, &Station, bool)> {
    (world.stations.iter())
        .find(|(_, s)| s.kind == "asteroid")
        .map(|(&id, s)| (id, s, world.cbs.constructing.contains(&id)))
}

/// A module by its name is a laser (`LTM-…`).
pub fn laser(name: &str) -> bool {
    name.to_uppercase().starts_with("LTM")
}

/// A module by its name shoots: a laser or a rocket launcher (`RAM-…`, `RTM-…`).
pub fn shoots(name: &str) -> bool {
    let name = name.to_uppercase();
    ["LTM", "RAM", "RTM"].iter().any(|p| name.starts_with(p))
}

/// What to ask of a station.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum CbsOrder {
    /// Open an asteroid's build window or a station's management window (its asset id).
    Open(i32),
    Equip {
        station: i32,
        item: i32,
        slot: i32,
        replace: bool,
    },
    Build {
        station: i32,
        minutes: i32,
    },
    Repair {
        station: i32,
        slot: i32,
    },
    /// Take the deflector down for so many minutes.
    OpenDeflector {
        station: i32,
        minutes: i32,
    },
    /// Ask for the clan's stations.
    ClanInfo,
}

impl CbsOrder {
    pub fn message(self) -> Message {
        match self {
            Self::Open(asset) => {
                Message::MapAssetActivationRequest(MapAssetActivationRequest { mapAssetId: asset })
            }
            Self::Equip {
                station,
                item,
                slot,
                replace,
            } => Message::EquipModuleRequest(EquipModuleRequest {
                battleStationId: station,
                itemId: item,
                slotId: slot,
                replace,
            }),
            Self::Build { station, minutes } => Message::BuildStationRequest(BuildStationRequest {
                battleStationId: station,
                buildTimeInMinutes: minutes,
            }),
            Self::Repair { station, slot } => {
                Message::EmergencyRepairRequest(EmergencyRepairRequest {
                    battleStationId: station,
                    slotId: slot,
                })
            }
            Self::OpenDeflector { station, minutes } => {
                Message::DeflectorShieldStatusChangeRequest(DeflectorShieldStatusChangeRequest {
                    battleStationId: station,
                    minutes,
                })
            }
            Self::ClanInfo => {
                Message::ClanBattleStationInfoRequest(ClanBattleStationInfoRequest {})
            }
        }
    }
}

/// Where a module type goes.
pub fn hub(kind: ModuleType) -> bool {
    matches!(kind, ModuleType::HULL | ModuleType::DEFLECTOR)
}

/// The levels a placement needs: the hub's, the repair module's and
/// boosters', the lasers' and rockets'; and whether to finish with whatever is left.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Policy {
    pub centre: i32,
    pub support: i32,
    pub laser: i32,
    pub degraded: bool,
}

impl From<&ModulePolicySettings> for Policy {
    fn from(p: &ModulePolicySettings) -> Self {
        Self {
            centre: p.min_centre_level as i32,
            support: p.min_support_level as i32,
            laser: p.min_laser_level as i32,
            degraded: p.allow_degraded_modules,
        }
    }
}

/// One module into one slot.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Placement {
    pub item: i32,
    pub slot: i32,
    pub kind: ModuleType,
}

/// The next module to place: from `stock` (not destroyed) into a free slot of `placed` that
/// hasn't refused its type, in this order: the hull and the deflector
/// (centre level), the repair module and the boosters (support level), lasers then rockets (laser
/// level); then, finishing with whatever is left, anything at any level.
pub fn next_placement(
    placed: &[Module],
    stock: &[Module],
    refused: &BTreeSet<(i32, i16)>,
    policy: Policy,
) -> Option<Placement> {
    let taken: BTreeSet<i32> = (placed.iter())
        .filter(|m| m.kind != ModuleType::NONE)
        .map(|m| m.slot)
        .collect();
    let used: BTreeSet<i32> = placed.iter().map(|m| m.item).collect();
    let mut pool: Vec<&Module> = (stock.iter())
        .filter(|m| m.usable() && !used.contains(&m.item) && m.kind != ModuleType::NONE)
        .collect();
    // Best first.
    pool.sort_by_key(|m| std::cmp::Reverse(m.level));
    let slot_for = |kind: ModuleType| {
        let slots: Vec<i32> = if hub(kind) {
            HUB_SLOTS.to_vec()
        } else {
            (HUB_SLOTS.len() as i32..=LAST_SLOT).collect()
        };
        (slots.into_iter()).find(|s| !taken.contains(s) && !refused.contains(&(*s, kind as i16)))
    };
    let pick = |kind: ModuleType, level: i32| {
        let module = pool.iter().find(|m| m.kind == kind && m.level >= level)?;
        Some(Placement {
            item: module.item,
            slot: slot_for(kind)?,
            kind,
        })
    };
    let mut order: Vec<(ModuleType, i32)> = vec![
        (ModuleType::HULL, policy.centre),
        (ModuleType::DEFLECTOR, policy.centre),
        (ModuleType::REPAIR, policy.support),
    ];
    order.extend(BOOSTERS.map(|b| (b, policy.support)));
    order.extend(LASERS.map(|l| (l, policy.laser)));
    order.extend(ROCKETS.map(|r| (r, policy.laser)));
    if policy.degraded {
        let any: Vec<(ModuleType, i32)> = order.iter().map(|&(k, _)| (k, 0)).collect();
        order.extend(any);
    }
    order
        .into_iter()
        .find_map(|(kind, level)| pick(kind, level))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn module(item: i32, slot: i32, kind: ModuleType, level: i32) -> Module {
        Module {
            item,
            slot,
            kind,
            hp: 100,
            hp_max: 100,
            level,
            owner: String::new(),
            installing_secs: 0,
            repair_secs: 0,
            repair_cost: 0,
        }
    }

    const POLICY: Policy = Policy {
        centre: 16,
        support: 16,
        laser: 13,
        degraded: false,
    };

    #[test]
    fn places_the_hub_first_then_support_then_lasers() {
        let stock = vec![
            module(1, 0, ModuleType::LASER_HIGH_RANGE, 14),
            module(2, 0, ModuleType::HULL, 16),
            module(3, 0, ModuleType::REPAIR, 16),
            module(4, 0, ModuleType::DEFLECTOR, 17),
        ];
        let refused = BTreeSet::new();
        let first = next_placement(&[], &stock, &refused, POLICY).unwrap();
        assert_eq!((first.item, first.slot), (2, 0));
        let placed = vec![module(2, 0, ModuleType::HULL, 16)];
        let second = next_placement(&placed, &stock, &refused, POLICY).unwrap();
        assert_eq!((second.item, second.slot), (4, 1));
        let placed = vec![
            module(2, 0, ModuleType::HULL, 16),
            module(4, 1, ModuleType::DEFLECTOR, 17),
        ];
        let third = next_placement(&placed, &stock, &refused, POLICY).unwrap();
        assert_eq!(
            (third.item, third.slot, third.kind),
            (3, 2, ModuleType::REPAIR)
        );
    }

    #[test]
    fn under_level_modules_wait_for_finishing_with_whatever_is_left() {
        let stock = vec![module(1, 0, ModuleType::LASER_LOW_RANGE, 5)];
        let refused = BTreeSet::new();
        assert_eq!(next_placement(&[], &stock, &refused, POLICY), None);
        let degraded = Policy {
            degraded: true,
            ..POLICY
        };
        let p = next_placement(&[], &stock, &refused, degraded).unwrap();
        assert_eq!((p.item, p.slot), (1, 2));
    }

    #[test]
    fn a_slot_that_refused_a_type_is_skipped_and_destroyed_modules_left() {
        let mut broken = module(9, 0, ModuleType::LASER_HIGH_RANGE, 20);
        broken.hp = 0;
        let stock = vec![broken, module(1, 0, ModuleType::LASER_HIGH_RANGE, 14)];
        let refused = BTreeSet::from([(2, ModuleType::LASER_HIGH_RANGE as i16)]);
        let p = next_placement(&[], &stock, &refused, POLICY).unwrap();
        assert_eq!((p.item, p.slot), (1, 3));
    }

    #[test]
    fn a_map_with_two_stations_apart_on_the_starmap_is_named_once() {
        let station = |map| StarmapStation {
            map,
            x_pct: 50,
            y_pct: 50,
            standing: Standing::Hostile,
            clan: String::new(),
            name: String::new(),
        };
        let cbs = Cbs {
            starmap: vec![station(13), station(14), station(13)],
            ..Cbs::default()
        };
        assert_eq!(cbs.maps(Standing::Hostile), vec![13, 14]);
    }

    #[test]
    fn the_starmap_and_windows_are_kept() {
        use orbiter_protocol::{
            AsteroidProgressCommand, BattleStationBuildingUiInitializationCommand,
            StarmapStationCommand, StarmapStationInfo,
        };
        let mut cbs = Cbs::default();
        cbs.apply(
            &Message::StarmapStationCommand(StarmapStationCommand {
                currentServerTimestamp: 0,
                stations: vec![Some(Box::new(StarmapStationInfo {
                    mapId: 13,
                    status: StationStatus::HOSTILE_STATION,
                    clanName: "Foes".into(),
                    ..Default::default()
                }))],
            }),
            5,
        );
        assert_eq!(cbs.maps(Standing::Hostile), vec![13]);
        cbs.apply(
            &Message::BattleStationBuildingUiInitializationCommand(
                BattleStationBuildingUiInitializationCommand {
                    mapAssetId: 7,
                    battleStationId: 70,
                    buildTimeInMinutesMin: 5,
                    buildTimeInMinutesMax: 120,
                    buildTimeInMinutesIncrement: 5,
                    ..Default::default()
                },
            ),
            6,
        );
        cbs.apply(
            &Message::AsteroidProgressCommand(AsteroidProgressCommand {
                battleStationId: 70,
                buildButtonActive: true,
                ..Default::default()
            }),
            7,
        );
        let build = cbs.build.as_ref().unwrap();
        assert!(build.build_ready);
        assert_eq!(build.minutes, (5, 120, 5));
    }
}
