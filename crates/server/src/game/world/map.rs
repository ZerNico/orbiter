//! The map's news: ships and their fights, gates, assets, zones, marks and collectables.

use orbiter_protocol::{
    AnyAssetInformationModule, AvailabilityState, ClanRelationModule, ClanRelationModuleType,
    Message, ShapeType,
};

use super::{ARRIVAL, DRAW_FIRE, Death, GATES_SHOW, Motion, Ms, Ship, World};
use crate::api::{MapPoint, ZoneShape};
use crate::game::atlas::Gate;
use crate::game::geometry::distance;

/// The lasers are out of range this long after the server says so.
pub const OUT_OF_RANGE: Ms = 3000;

/// An NPC no one fired at for this long is no one's again.
pub const OWNERSHIP: Ms = 20_000;

/// The look of the pirate maps' gates (4-5 to 5-1 and those on 5-X), one per company.
const PIRATE_GATE: i32 = 51;

/// The look of a pirate map's way in, where the ship comes out: it leads nowhere.
const PIRATE_ARRIVAL: i32 = 52;

impl World {
    /// [`World::apply`] for these messages.
    pub(super) fn apply_map(&mut self, message: &Message, now: Ms) {
        match message {
            Message::MapAssetActionAvailableCommand(action) => {
                if let Some(station) = self.stations.get_mut(&action.mapAssetId) {
                    station.available = action.activatable && action.state == AvailabilityState::ON;
                    if let Some(info) = action.additionalInformation.as_deref()
                        && let AnyAssetInformationModule::InstantRepairAssetInformationModule(info) =
                            info
                    {
                        station.instant_repairs = Some(info.instantRepairCount);
                    }
                }
            }
            Message::SpaceStationCommand(station) => {
                (self.space_stations).insert(station.id, (station.posX, station.posY));
            }
            Message::MapChangedCommand(change) => self.enter_map(change.newMapId, now),
            Message::ShipCreateCommand(ship) => {
                self.effects.remove(&ship.userId);
                ship.modifier.iter().flatten().for_each(|m| self.modify(m));
                // A docked escort starts on its mothership.
                let mother = (ship.npc && ship.motherShipId != 0)
                    .then(|| self.ships.get(&ship.motherShipId))
                    .flatten()
                    .map(|m| m.motion.at(now));
                let (x, y) = mother.unwrap_or((ship.x, ship.y));
                self.ships.insert(
                    ship.userId,
                    Ship {
                        user_id: ship.userId,
                        name: ship.userName.clone(),
                        ship_type: ship.typeId.clone(),
                        motion: Motion::still(x, y),
                        npc: ship.npc,
                        faction: ship.factionId,
                        clan_friend: clan_friend(ship.clanDiplomacy.as_deref()),
                        pact: (ship.clanDiplomacy.as_deref()).is_some_and(|d| {
                            d.r#type == ClanRelationModuleType::NON_AGGRESSION_PACT
                        }),
                        laser_target: None,
                        laser_at: None,
                        hull: None,
                        shield: None,
                        hurt_at: None,
                        shield_rose_at: None,
                        owner: None,
                        seen_at: now,
                        mother_ship: ship.motherShipId,
                        dock_index: ship.positionIndex,
                        clan_id: ship.clanId,
                        clan_tag: ship.clanTag.clone(),
                        cloaked: ship.cloaked,
                        hero_hits: 0,
                        formation: None,
                        lsh_owner: None,
                    },
                );
            }
            // A ship's clan changed: joined, left, renamed. The hero's too.
            Message::ClanTagChangedCommand(c) => {
                if let Some(hero) = self.hero.as_mut().filter(|h| h.user_id == c.userId) {
                    hero.clan_id = c.clanId;
                    hero.clan_tag.clone_from(&c.clanTag);
                } else if let Some(ship) = self.ships.get_mut(&c.userId) {
                    ship.clan_id = c.clanId;
                    ship.clan_tag.clone_from(&c.clanTag);
                }
            }
            Message::LeaveClanCommand(c) if c.success => {
                if let Some(hero) = &mut self.hero {
                    hero.clan_id = 0;
                    hero.clan_tag.clear();
                }
            }
            // Who fires lasers at whom, until they stop (`uid` the attacker).
            Message::AttackLaserRunCommand(run) => {
                if let Some(ship) = self.ships.get_mut(&run.attackerId) {
                    ship.laser_target = Some(run.targetId);
                    ship.laser_at = Some(now);
                }
                if let Some(target) = self.ships.get_mut(&run.targetId) {
                    target.owner = locked_by(target.owner, run.attackerId, now);
                }
                if self.hero_is(run.attackerId) {
                    self.attacking = Some(run.targetId);
                    self.fired_at = Some(now);
                }
            }
            Message::AttackAbortLaserCommand(abort) => {
                if let Some(ship) = self.ships.get_mut(&abort.uid) {
                    ship.laser_target = None;
                }
                if self.hero_is(abort.uid) {
                    self.attacking = None;
                }
            }
            Message::ShipSelectionCommand(selected) => {
                self.selected = Some(selected.userId);
                if let Some(ship) = self.ships.get_mut(&selected.userId) {
                    ship.hull = Some((selected.hitpoints, selected.hitpointsMax));
                    ship.shield = Some((selected.shield, selected.shieldMax));
                }
            }
            Message::AttackRangeExceededCommand(exceeded)
                if Some(exceeded.uid) == self.selected || Some(exceeded.uid) == self.attacking =>
            {
                self.out_of_range_until = now + OUT_OF_RANGE;
            }
            Message::JumpgateCreateCommand(gate) => {
                let portal = Portal {
                    x: gate.x,
                    y: gate.y,
                    design: gate.designId,
                };
                self.portals.insert(gate.gateId, portal);
                if let [company @ 1..=3] = gate.decoratorAssetTypes[..]
                    && gate.designId == PIRATE_GATE
                {
                    self.portal_company.insert(gate.gateId, company);
                }
                // The gate the ship came out of leads back, unless it's a pirate map's way in.
                if now.saturating_sub(self.map_since) > GATES_SHOW {
                    self.arrived = None;
                }
                if let (Some(((x, y), from)), Some(map)) = (self.arrived, self.map_id)
                    && distance((gate.x, gate.y), (x, y)) <= ARRIVAL
                {
                    self.arrived = None;
                    if gate.designId != PIRATE_ARRIVAL {
                        self.learned.push(Gate {
                            map,
                            x: gate.x,
                            y: gate.y,
                            to: from,
                        });
                    }
                }
            }
            // A jump starts: the gate used leads to `mapId`.
            Message::JumpInitiatedCommand(jump) => {
                if let Some(map) = self.map_id {
                    if let Some(portal) = self.portals.get(&jump.gateId)
                        && let Ok(to) = u32::try_from(jump.mapId)
                    {
                        self.learned.push(Gate {
                            map,
                            x: portal.x,
                            y: portal.y,
                            to,
                        });
                    }
                    self.jumping_from = Some((map, now));
                }
            }
            Message::AssetCreateCommand(asset) => {
                let kind = asset.r#type.as_ref().map(|t| t.typeValue);
                self.stations.insert(
                    asset.assetId,
                    Station {
                        kind: kind.map_or_else(String::new, |k| format!("{k:?}").to_lowercase()),
                        name: asset.userName.clone(),
                        faction: asset.factionId,
                        clan_id: asset.clanId,
                        clan_friend: clan_friend(asset.clanRelation.as_deref()),
                        available: false,
                        instant_repairs: None,
                        x: asset.posX,
                        y: asset.posY,
                    },
                );
            }
            Message::AssetRemoveCommand(remove) => {
                self.stations.remove(&remove.uid);
                self.asset_hulls.remove(&remove.uid);
            }
            Message::MapAddPOICommand(poi) => {
                if let Some(shape) = ZoneShape::of(poi.shape, &poi.shapeCoordinates) {
                    let kind = poi.poiType.as_ref().map(|t| t.typeValue);
                    let kind = kind.map_or_else(String::new, |k| format!("{k:?}").to_lowercase());
                    let zone = Zone {
                        kind,
                        shape,
                        active: poi.active,
                        inverted: poi.inverted,
                    };
                    self.zones.insert(poi.poiId.clone(), zone);
                }
            }
            Message::MapRemovePOICommand(remove) => {
                self.zones.remove(&remove.poiId);
            }
            Message::MoveCommand(move_) => {
                let pet = self.pet.id != 0 && move_.userId == self.pet.id;
                let motion = if let Some(hero) = self.hero_if(move_.userId) {
                    &mut hero.motion
                } else if let Some(ship) = self.ships.get_mut(&move_.userId) {
                    &mut ship.motion
                } else if let Some(motion) = self.pet.motion.as_mut().filter(|_| pet) {
                    motion
                } else {
                    return;
                };
                let duration = u64::try_from(move_.timeToTarget).unwrap_or(0);
                *motion = motion.towards((move_.x, move_.y), now, duration);
                let heading = motion.angle(now);
                // Its docked escorts move with it, each to its slot on the ring.
                let scale = self.dock_ring_scale.unwrap_or(1.0);
                for escort in
                    (self.ships.values_mut()).filter(|s| s.npc && s.mother_ship == move_.userId)
                {
                    let (dx, dy) = dock_offset(escort.dock_index, heading, scale);
                    let to = (move_.x + dx.round() as i32, move_.y + dy.round() as i32);
                    escort.motion = escort.motion.towards(to, now, duration);
                }
            }
            Message::ShipRemoveCommand(remove) => self.ship_gone(remove.userId),
            Message::VisualModifierCommand(m) => self.modify(m),
            Message::AbilityEffectActivationCommand(a) if a.selectedAbilityId == DRAW_FIRE => {
                self.drawing_fire.insert(a.activatorId);
            }
            Message::AbilityStartCommand(a) if a.selectedAbilityId == DRAW_FIRE => {
                self.drawing_fire.insert(a.activatorId);
            }
            Message::AbilityEffectDeActivationCommand(a) if a.selectedAbilityId == DRAW_FIRE => {
                self.drawing_fire.remove(&a.activatorId);
            }
            Message::AbilityStopCommand(a) if a.selectedAbilityId == DRAW_FIRE => {
                self.drawing_fire.remove(&a.activatorId);
            }
            Message::MapEventCloakStateCommand(cloak) => {
                if let Some(hero) = self.hero_if(cloak.shipId) {
                    hero.cloaked = !cloak.visible;
                }
                if let Some(ship) = self.ships.get_mut(&cloak.shipId) {
                    ship.cloaked = !cloak.visible;
                }
            }
            Message::ShipDestroyedCommand(destroyed) => {
                if !self.hero_is(destroyed.destroyedUserId) {
                    self.destroyed += 1;
                }
                self.ship_gone(destroyed.destroyedUserId);
                if let Some(hero) = self.hero_if(destroyed.destroyedUserId) {
                    hero.hitpoints = 0;
                    if self.death.is_none() {
                        self.hero_deaths += 1;
                    }
                    let at = self.died_at.unwrap_or(now);
                    self.death.get_or_insert(Death {
                        at,
                        ..Death::default()
                    });
                }
            }
            Message::AttackHitCommand(hit) => {
                self.laser_hit(hit.attackerId, hit.victimId, now);
                self.note_hit(hit.attackerId, hit.victimId, hit.damage, now);
                let kind = hit.attackType.as_ref().map(|t| t.attackTypeValue);
                self.note_hero_hit(hit.attackerId, hit.victimId, hit.damage, kind, now);
                if hit.damage > 0
                    && self.hero_is(hit.attackerId)
                    && let Some(victim) = self.ships.get_mut(&hit.victimId)
                {
                    victim.hero_hits += 1;
                }
                self.ship_hit(
                    hit.victimId,
                    hit.victimHitpoints,
                    None,
                    hit.victimShield,
                    None,
                    now,
                );
                if let Some(hero) = self.hero_if(hit.victimId) {
                    hero.hitpoints = hit.victimHitpoints;
                    hero.shield = hit.victimShield;
                }
            }
            Message::AttackHitNoLockCommand(hit) => {
                self.laser_hit(hit.attackerId, hit.victimId, now);
                self.note_hit(hit.attackerId, hit.victimId, hit.damage, now);
                let kind = hit.attackType.as_ref().map(|t| t.attackTypeValue);
                self.note_hero_hit(hit.attackerId, hit.victimId, hit.damage, kind, now);
                self.ship_hit(
                    hit.victimId,
                    hit.victimHitpoints,
                    Some(hit.victimMaxHitpoints),
                    hit.victimShield,
                    Some(hit.victimMaxShield),
                    now,
                );
                if let Some(hero) = self.hero_if(hit.victimId) {
                    hero.hitpoints = hit.victimHitpoints;
                    hero.hitpoints_max = hit.victimMaxHitpoints;
                    hero.shield = hit.victimShield;
                    hero.shield_max = hit.victimMaxShield;
                }
            }
            Message::CreateMinimapMark(m) => {
                let secs = f64::from(m.count.max(1)) * f64::from(m.interval.abs().max(0.1));
                let until = now + (secs * 1000.0) as Ms;
                tracing::debug!("minimap: mark {} at {}/{}", m.uid, m.positionX, m.positionY);
                (self.minimap_marks).insert(m.uid.clone(), (m.positionX, m.positionY, until));
            }
            Message::RemoveMinimapMark(m) => {
                self.minimap_marks.remove(&m.uid);
            }
            Message::AssetInfoCommand(info) => {
                self.asset_hulls
                    .insert(info.assetId, (info.hitpoints, info.maxHitpoints));
            }
            // Every `Add…Command` for a map entity extends `AddMapEntityCommand`: `x`, `hash`, `y`.
            Message::AddOreCommand(v) => {
                let name = ore_name(v.oreType.as_deref());
                self.add_entity("ore", &name, &v.hash, v.x, v.y);
            }
            Message::AddBoxCommand(v) => {
                self.add_entity("box", &v.boxType, &v.hash, v.x, v.y);
            }
            Message::AddBeaconCommand(v) => self.add_entity("beacon", "", &v.hash, v.x, v.y),
            // Its type, which the pathfinder reads (the Frozen Labyrinth's reach further).
            Message::AddMineCommand(v) => {
                self.add_entity("mine", &v.typeId.to_string(), &v.hash, v.x, v.y);
            }
            Message::AddFireworkBoxCommand(v) => self.add_entity("firework", "", &v.hash, v.x, v.y),
            // Taken, it's gone; just out of sight, it's remembered.
            Message::RemoveCollectableCommand(remove) => {
                if remove.collected {
                    self.entities.remove(&remove.hash);
                } else if let Some(entity) = self.entities.get_mut(&remove.hash) {
                    entity.in_sight = false;
                    entity.unseen_since.get_or_insert(now);
                }
            }
            Message::RemoveMineCommand(remove) => {
                self.entities.remove(&remove.hash);
            }
            _ => {}
        }
    }

    /// A hit by `attacker` on what its laser's on: it's still firing.
    fn laser_hit(&mut self, attacker: i32, victim: i32, now: Ms) {
        if let Some(ship) = (self.ships.get_mut(&attacker)).filter(|s| s.fires_at(victim)) {
            ship.laser_at = Some(now);
        }
    }

    /// A ship gone from view or destroyed: its effects and marks go, and nothing goes on aiming
    /// at it, as no abort comes for it.
    fn ship_gone(&mut self, id: i32) {
        self.ships.remove(&id);
        self.effects.remove(&id);
        self.blacklisted.remove(&id);
        self.drawing_fire.remove(&id);
        for ship in self.ships.values_mut() {
            if ship.fires_at(id) {
                ship.laser_target = None;
            }
        }
        if self.attacking == Some(id) {
            self.attacking = None;
        }
        if self.selected == Some(id) {
            self.selected = None;
        }
    }
}

/// Its lock owner once `attacker` fires at it: the first to fire keeps
/// it while anyone fires at it, a held one (`LSH`) is kept, one left alone for [`OWNERSHIP`]
/// goes to `attacker`.
fn locked_by(
    owner: Option<(i32, Option<Ms>)>,
    attacker: i32,
    now: Ms,
) -> Option<(i32, Option<Ms>)> {
    match owner {
        Some((_, None)) => owner,
        Some((owner, Some(at))) if now < at + OWNERSHIP => Some((owner, Some(now))),
        _ => Some((attacker, Some(now))),
    }
}

/// The ores' names by their `OreType`: the box table's rows for them.
pub const ORE_NAMES: [&str; 68] = [
    "Prometium",
    "Endurium",
    "Terbium",
    "Xenomit",
    "Prometid",
    "Duranium",
    "Promerium",
    "Seprom",
    "Palladium",
    "Mucosum",
    "Boltrum",
    "Scrapium",
    "Prismatium",
    "Proxim",
    "Duothrin",
    "Trittothrin",
    "Quadrothrin",
    "Kyhalon",
    "Tetrathrin",
    "Bifenon",
    "IndoctrineOil",
    "HybridAlloy",
    "Rinusk",
    "BlacklightTrace",
    "MindfireCerebrum",
    "Tarnom",
    "Opitite",
    "Chromin",
    "Osmium",
    "CandyCorn",
    "Axion",
    "Isochronate",
    "ChaosFragment",
    "CharoposShard",
    "StyxusShard",
    "ByteRemnant",
    "AgateSplinter",
    "ChampionToken",
    "FlowerToken",
    "GoldenCandyCorn",
    "EternalFragment",
    "IndoctrineAccelerator",
    "GGEU",
    "HydraAlloy",
    "NeptuneAlloy",
    "TriskelionAlloy",
    "Permit",
    "QuickCoupon",
    "Solidus",
    "Diametrion",
    "Polychromium",
    "PermitPlus",
    "Luminium",
    "EvocationChip",
    "SeasonPassGoldVoucher",
    "NEU",
    "InfiltratorFragment",
    "MileageCoin",
    "CallingChip",
    "StellarCoin",
    "NeutronShard",
    "ArmoryToken",
    "ArmoryTokenMega",
    "PulseCore",
    "GalaxyCoupon",
    "QuantumPrism",
    "TrinityToken",
    "Xyralith",
];

/// An ore's name, `Ore-<n>` for one past the table.
pub fn ore_name(ore: Option<&orbiter_protocol::OreTypeModule>) -> String {
    let id = ore.map_or(0, |o| o.typeValue as usize);
    ORE_NAMES
        .get(id)
        .map_or_else(|| format!("Ore-{id}"), |n| (*n).to_owned())
}

#[derive(Debug, Clone, PartialEq)]
pub struct Portal {
    pub x: i32,
    pub y: i32,
    /// Its look: 1 a regular gate; others galaxy, pirate, event gates and the like.
    pub design: i32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Station {
    /// Its `AssetType`, lower case: `battlestation`, `satellite`, `healing_pod`…
    pub kind: String,
    /// Usable now, and a repair dock's instant repairs left, once the server said
    /// (`MapAssetActionAvailableCommand`).
    pub available: bool,
    pub instant_repairs: Option<i32>,
    pub name: String,
    pub faction: i32,
    /// The clan that holds it, 0 for none.
    pub clan_id: i32,
    /// As [`Ship::clan_friend`].
    pub clan_friend: Option<bool>,
    pub x: i32,
    pub y: i32,
}

impl Station {
    /// A company headquarters.
    pub fn hq(&self) -> bool {
        matches!(self.kind.as_str(), "company_hq_home" | "company_hq_outpost")
    }

    /// A base's repair dock (asset types 53 and 54).
    pub fn repair_dock(&self) -> bool {
        matches!(
            self.kind.as_str(),
            "instant_repair_home" | "instant_repair_outpost"
        )
    }
}

/// An area of the map; its kind is its `POIType`, lower case: `no_access`, `radiation`,
/// `mine_field`…
#[derive(Debug, Clone, PartialEq)]
pub struct Zone {
    pub kind: String,
    pub shape: ZoneShape,
    /// The server says it's in force (`MapAddPOICommand.active`).
    pub active: bool,
    /// Everything outside it is the zone (`inverted`).
    pub inverted: bool,
}

impl ZoneShape {
    /// The shape a `MapAddPOICommand` describes: a circle's centre and radius, a polygon's
    /// corners, or a rectangle's two opposite corners or all four (the 5-x maps' debris mazes
    /// come with four).
    fn of(shape: ShapeType, c: &[i32]) -> Option<Self> {
        let point = |x, y| MapPoint { x, y };
        let corners = |c: &[i32]| c.chunks(2).map(|p| point(p[0], p[1])).collect();
        match (shape, c) {
            (ShapeType::CIRCLE, &[x, y, radius]) => Some(Self::Circle { x, y, radius }),
            (ShapeType::RECTANGLE, &[x1, y1, x2, y2]) => Some(Self::Polygon {
                points: vec![point(x1, y1), point(x2, y1), point(x2, y2), point(x1, y2)],
            }),
            (ShapeType::RECTANGLE, c) if c.len() == 8 => Some(Self::Polygon { points: corners(c) }),
            (ShapeType::POLYGON, c) if c.len() >= 6 && c.len() % 2 == 0 => {
                Some(Self::Polygon { points: corners(c) })
            }
            _ => {
                tracing::debug!(
                    "map: a {shape:?} zone of {} numbers not understood",
                    c.len()
                );
                None
            }
        }
    }
}

/// What a clan relation says: friends (allied, or a pact), at war, or nothing either way.
fn clan_friend(relation: Option<&ClanRelationModule>) -> Option<bool> {
    match relation?.r#type {
        ClanRelationModuleType::ALLIED | ClanRelationModuleType::NON_AGGRESSION_PACT => Some(true),
        ClanRelationModuleType::AT_WAR => Some(false),
        ClanRelationModuleType::NONE => None,
    }
}

/// The dock ring's six slots, as measured off a live Hitac 2.0 (`DOCK_BEARING` in degrees from the
/// mothership's heading).
const DOCK_RADIUS: [f64; 6] = [195.0, 156.0, 113.0, 131.0, 179.0, 166.0];

const DOCK_BEARING: [f64; 6] = [356.6, 32.4, 103.4, 167.1, 228.8, 276.3];

/// Where an escort in dock slot `index` (1 to 6) sits from its mothership flying `heading`, the
/// ring scaled by `scale`; on the mothership with no slot or a scale of 0.
pub(super) fn dock_offset(index: i32, heading: f64, scale: f64) -> (f64, f64) {
    let Some(slot) = usize::try_from(index - 1).ok().filter(|&i| i < 6) else {
        return (0.0, 0.0);
    };
    if scale <= 0.0 {
        return (0.0, 0.0);
    }
    let angle = heading + DOCK_BEARING[slot].to_radians();
    let radius = DOCK_RADIUS[slot] * scale;
    (angle.cos() * radius, angle.sin() * radius)
}
