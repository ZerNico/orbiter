//! The hero's own news: its ship, hull, cargo, wallet, item bar, death, level, lab and ores,
//! captcha and calendar.

use std::collections::BTreeMap;

use orbiter_protocol::{
    ActionStyle, AnyPlayerAttributeModule, CommandType, Message, OptionType, SpaceType, TimerState,
    eCaptchaType,
};

use super::{DESYNC, Hero, JUMP_TAKES, Motion, Ms, World, cause_name, flight};
use crate::game::geometry::distance;

/// Xenomit's `OreType`: it takes no room in the cargo.
const XENOMIT: i32 = 3;

impl World {
    /// [`World::apply`] for these messages.
    pub(super) fn apply_hero(&mut self, message: &Message, now: Ms) {
        match message {
            Message::ShipInitializationCommand(init) => {
                self.enter_map(init.mapId, now);
                // Out of a jump just made: the gate it comes out of shows next, and leads back.
                // Any other arrival says nothing about gates.
                self.arrived = (self.jumping_from.take())
                    .filter(|&(_, at)| now.saturating_sub(at) <= JUMP_TAKES)
                    .map(|(from, _)| ((init.x, init.y), from));
                // Back, after a revive say.
                if init.hitPoints > 0 {
                    self.death = None;
                    self.died_at = None;
                }
                // Arriving anew, the P.E.T. is in until the server says.
                self.pet.active = false;
                self.pet.id = 0;
                self.pet.gear = None;
                init.modifier.iter().flatten().for_each(|m| self.modify(m));
                self.invites.blocked = Some(false);
                self.hero = Some(Hero {
                    user_id: init.userId,
                    name: init.userName.clone(),
                    ship_type: init.typeId.clone(),
                    motion: Motion::still(init.x, init.y),
                    speed: init.speed,
                    faction: init.factionId,
                    clan_id: init.clanId,
                    clan_tag: init.clanTag.clone(),
                    hitpoints: init.hitPoints,
                    hitpoints_max: init.hitMax,
                    shield: init.shield,
                    shield_max: init.shieldMax,
                    nano_hull: init.nanoHull,
                    nano_hull_max: init.maxNanoHull,
                    // Its `cargoSpace` is the room left, as recordings show (101 of 1000 with
                    // 899 ores aboard).
                    cargo: (init.cargoSpaceMax - init.cargoSpace).max(0),
                    cargo_max: init.cargoSpaceMax,
                    in_peace_area: false,
                    in_station: false,
                    server_at: None,
                    server_said: 0,
                    near_gate: false,
                    in_radiation: false,
                    cloaked: init.cloaked,
                    repair_bot: false,
                    premium: init.premium,
                    level: u32::try_from(init.level).unwrap_or(0),
                    honor: init.honourPoints,
                    credits: init.credits,
                    uridium: init.uridium,
                });
            }
            // The server puts the hero somewhere; it stands there.
            Message::HeroMoveCommand(move_) => {
                if let Some(hero) = &mut self.hero {
                    hero.motion = Motion::still(move_.x, move_.y);
                }
            }
            // The server's hero. Still flying there (it is somewhere else a second ahead), the
            // flight to our target goes on; stopped there, the hero stands.
            Message::BeaconCommand(beacon) => {
                if let Some(hero) = &mut self.hero {
                    hero.in_peace_area = beacon.inPeaceArea;
                    hero.in_station = beacon.inStation;
                    hero.near_gate = beacon.nearJumpGate;
                    hero.in_radiation = beacon.inRadiationZone;
                    hero.server_at = Some((beacon.positionX, beacon.positionY));
                    hero.server_said = now;
                    hero.repair_bot = beacon.repairRobotActive;
                    let at = (beacon.positionX, beacon.positionY);
                    let flying = (beacon.positionAheadX, beacon.positionAheadY) != at;
                    let ours = hero.motion.at(now);
                    let off = distance(ours, at);
                    if flying && off > DESYNC {
                        let to = hero.motion.to;
                        hero.motion =
                            Motion::still(at.0, at.1).towards(to, now, flight(at, to, hero.speed));
                    } else if !flying && (off > DESYNC || !hero.motion.moving(now)) {
                        hero.motion = Motion::still(at.0, at.1);
                    }
                }
            }
            Message::AttributeSpaceUpdateCommand(update) => {
                if let Some(hero) = self.hero.as_mut().filter(|h| h.cargo_max > 0)
                    && update.spaceType == SpaceType::CARGO
                {
                    // Past the hold too: a Skylab transport lands on a full ship.
                    hero.cargo = (hero.cargo_max - update.spaceLeft).max(0);
                }
            }
            Message::UpdateCargoSpaceCommand(update) => {
                if let Some(hero) = &mut self.hero {
                    hero.cargo_max = update.cargoSpaceMax;
                }
            }
            Message::LegacyModule(legacy) => self.legacy(&legacy.message, now),
            Message::KillScreenPostCommand(kill) => {
                if self.death.is_none() {
                    self.hero_deaths += 1;
                }
                // The same death the hero's destruction began, or the last connection left, if
                // it did: its time stays.
                let at = (self.death.as_ref().map(|d| d.at))
                    .or(self.died_at)
                    .unwrap_or(now);
                self.death = Some(Death {
                    at,
                    killer: kill.killerName.clone(),
                    cause: cause_name(kill),
                    options: revive_options(&kill.options, now),
                });
                if let Some(hero) = &mut self.hero {
                    hero.hitpoints = 0;
                }
            }
            Message::KillScreenUpdateCommand(update) => {
                if let Some(death) = &mut self.death {
                    death.options = revive_options(&update.options, now);
                }
            }
            Message::MenuInitializationCommand(menu) => {
                let items = (menu.categories.iter().flatten()).flat_map(|c| c.menuItems.iter());
                for item in items.flatten() {
                    if let Some(status) = &item.status {
                        let entry = self.menu.entry(status.menuItemId.clone()).or_default();
                        entry.one_shot = item.actionStyle == ActionStyle::ONE_SHOT;
                        entry.update(status);
                        self.note_formation(status);
                    }
                }
            }
            Message::MenuItemStatusCommand(status) => {
                (self.menu.entry(status.menuItemId.clone()).or_default()).update(status);
                self.note_formation(status);
            }
            // `time` is what's left of `maxTime`.
            Message::MenuItemTimerCommand(timer) => {
                let item = self.menu.entry(timer.menuItemId.clone()).or_default();
                item.activatable = timer.activatable;
                let state = timer.timerState.as_ref().map(|t| t.timerStateValue);
                let left = Ms::try_from(timer.time).unwrap_or(0);
                item.timer = match state {
                    Some(TimerState::ACTIVE) if left > 0 => Some((
                        true,
                        now + left,
                        left.max(Ms::try_from(timer.maxTime).unwrap_or(0)),
                    )),
                    Some(TimerState::COOLING_DOWN) if left > 0 => Some((
                        false,
                        now + left,
                        left.max(Ms::try_from(timer.maxTime).unwrap_or(0)),
                    )),
                    _ => None,
                };
            }
            Message::LevelUpCommand(up) => {
                if let Some(hero) = self.hero_if(up.uid) {
                    hero.level = u32::try_from(up.newLevel).unwrap_or(hero.level);
                }
            }
            Message::LogoutCommand(logout) if logout.command == CommandType::LOGOUT_CANCELLED => {
                self.logout_broke(now);
            }
            Message::AttributeShipSpeedUpdateCommand(update) => {
                if let Some(hero) = &mut self.hero {
                    hero.speed = update.newSpeed;
                }
            }
            Message::DroneFormationChangeCommand(change) => {
                if let Some(ship) = self.ships.get_mut(&change.uid) {
                    ship.formation = Some(change.selectedFormationId);
                }
            }
            // The hero's own raid gate stage.
            Message::PlayerUpdateCommand(update) => {
                for change in update.updates.iter().flatten() {
                    if let AnyPlayerAttributeModule::RaidGateGameStageModule(g) = change.as_ref() {
                        self.raid_gate = Some((g.isInGate, g.gameStage));
                    }
                }
            }
            // The server places no boxes: black ones are indices 0.., red ones after them;
            // collect every one of the colour, or as many as asked.
            Message::CaptchaTriggerCommand(c) => {
                let (black, red) = (c.blackBox.clamp(0, 256), c.redBox.clamp(0, 256));
                let (from, count) = match c.r#type {
                    eCaptchaType::SOME_BLACK | eCaptchaType::ALL_BLACK => (0, black),
                    eCaptchaType::SOME_RED | eCaptchaType::ALL_RED => (black, red),
                };
                let some = matches!(c.r#type, eCaptchaType::SOME_BLACK | eCaptchaType::SOME_RED);
                let count = if some && c.captchaParam > 0 {
                    c.captchaParam.min(count)
                } else {
                    count
                };
                tracing::warn!("captcha: collect {count} of {black} black, {red} red boxes");
                self.captcha = Some(Captcha {
                    x: c.posX,
                    y: c.posY,
                    radius: c.Radius,
                    boxes: (from..from + count).collect(),
                    at: now,
                });
            }
            Message::MiniClientRewardInfoCommand(info) => {
                self.calendar = Some((info.isClaimable, info.daysClaimed));
            }
            Message::MiniClientRewardDayInfoCommand(info) => {
                self.calendar = Some((info.isClaimable, info.daysClaimed));
            }
            Message::CaptchaResolvedCommand(_) | Message::CaptchaExplodeCommand(_) => {
                self.captcha = None;
            }
            Message::AttributeCreditsUpdateCommand(update) => {
                if let Some(hero) = &mut self.hero {
                    hero.credits = i64::from(update.credits);
                    hero.uridium = i64::from(update.uridium);
                }
            }
            Message::AttributeBoosterUpdateCommand(update) => {
                use orbiter_protocol::AnyBoosterDetailModule as B;
                let loot = |b: &B| match b {
                    B::BoosterDetailModule(b) => b.lootId.clone(),
                    B::BoosterBattleStationDetailModule(b) => b.lootId.clone(),
                    B::BoosterEquipmentDetailModule(b) => b.lootId.clone(),
                    B::BoosterPlayerDetailModule(b) => b.lootId.clone(),
                    B::BoosterSharedDetailModule(b) => b.lootId.clone(),
                };
                self.boosted = (update.boostedAttributes.iter().flatten())
                    .map(|a| (a.attributeType.clone(), a.value))
                    .collect();
                for b in update.boostedDetailsRemove.iter().flatten() {
                    self.boosters.remove(&loot(b));
                }
                for b in update.boostedDetailsUpdate.iter().flatten() {
                    if let B::BoosterPlayerDetailModule(p) = b.as_ref() {
                        let left = i64::from(p.secondsLeft);
                        self.boosters.insert(p.lootId.clone(), (left, now));
                    }
                }
            }
            // A slot left out keeps no entry.
            Message::LabUpdateItemCommand(update) => {
                for item in update.itemsUpdatedInfo.iter().flatten() {
                    let (Some(slot), Some(ore)) = (
                        item.itemToUpdate.as_ref(),
                        item.oreCountToUpdateWith.as_ref(),
                    ) else {
                        continue;
                    };
                    let kind = ore.oreType.as_ref().map_or(-1, |t| t.typeValue as i32);
                    if let Some(entry) = self.lab.get_mut(slot.itemValue as usize) {
                        *entry = Some((kind, ore.count));
                    }
                }
                self.lab_reports += 1;
            }
            Message::AttributeOreCountUpdateCommand(update) => {
                let ores: BTreeMap<i32, i64> = (update.oreCountList.iter().flatten())
                    .map(|o| {
                        (
                            o.oreType.as_ref().map_or(0, |t| t.typeValue as i32),
                            o.count,
                        )
                    })
                    .collect();
                // The cargo follows the ores (Xenomit takes no room in it), past the hold too.
                let room = |ores: &BTreeMap<i32, i64>| -> i64 {
                    ores.iter()
                        .filter(|&(&id, _)| id != XENOMIT)
                        .map(|(_, n)| n)
                        .sum()
                };
                if self.ores_known
                    && let Some(hero) = &mut self.hero
                {
                    let change = room(&ores) - room(&self.ores);
                    let cargo = i64::from(hero.cargo) + change;
                    hero.cargo = i32::try_from(cargo.max(0)).unwrap_or(hero.cargo);
                }
                self.ores = ores;
                self.ores_known = true;
            }
            Message::CombatStateCommand(state) => self.combat_state = Some(state.combatState),
            Message::AttributeHitpointUpdateCommand(update) => {
                if let Some(hero) = &mut self.hero {
                    hero.hitpoints = update.hitpointsNow as i64;
                    hero.hitpoints_max = update.hitpointsMax as i64;
                }
            }
            // The hero's hull, as the client's HUD shows it: every second while it repairs, say.
            Message::HitpointInfoCommand(info) => {
                if let Some(hero) = &mut self.hero {
                    hero.hitpoints = info.hitpoints;
                    hero.hitpoints_max = info.hitpointsMax;
                    hero.nano_hull = info.nanoHull;
                    hero.nano_hull_max = info.nanoHullMax;
                }
            }
            Message::AttributeShieldUpdateCommand(update) => {
                if let Some(hero) = &mut self.hero {
                    hero.shield = update.shieldNow;
                    hero.shield_max = update.shieldMax;
                }
            }
            _ => {}
        }
    }
}

/// A destruction of the hero: when, by whom, and the ways back the kill screen offers.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Death {
    /// When it died, on the account's clock: the same over a kill screen sent again and over a
    /// reconnect while dead, so it tells one death from the next.
    pub at: Ms,
    pub killer: String,
    /// What killed it: `PLAYER`, `NPC`, `RADIATION`, `MINE`, `BATTLESTATION` or `MISC`.
    pub cause: String,
    pub options: Vec<ReviveOption>,
}

/// A way back from the kill screen.
#[derive(Debug, Clone, PartialEq)]
pub struct ReviveOption {
    pub kind: OptionType,
    pub affordable: bool,
    /// Not before then (its `cooldownTime`, seconds from when the kill screen came).
    pub ready_at: Ms,
}

/// A captcha: the zone to collect in, the boxes to collect there by their index, since when.
#[derive(Debug, Clone, PartialEq)]
pub struct Captcha {
    pub x: i32,
    pub y: i32,
    pub radius: i32,
    pub boxes: Vec<i32>,
    pub at: Ms,
}

/// An item on the item bar.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct MenuItem {
    pub available: bool,
    pub selected: bool,
    pub blocked: bool,
    /// How many there are (ammo), and whether it can be used now (its cooldown over).
    pub count: i64,
    pub activatable: bool,
    /// Used, not switched on and off (`ActionStyle.ONE_SHOT`).
    pub one_shot: bool,
    /// Its timer (`MenuItemTimerCommand`), while one runs: on (else cooling down), until when,
    /// and how long in all.
    pub timer: Option<(bool, Ms, Ms)>,
}

/// The kill screen's options, ready at their cooldowns from `now`.
fn revive_options(
    options: &[Option<Box<orbiter_protocol::KillScreenOptionModule>>],
    now: Ms,
) -> Vec<ReviveOption> {
    (options.iter().flatten())
        .filter_map(|o| {
            Some(ReviveOption {
                kind: o.repairType.as_ref()?.repairTypeValue,
                affordable: o.affordableForPlayer,
                ready_at: now + Ms::try_from(o.cooldownTime).unwrap_or(0) * 1000,
            })
        })
        .collect()
}

impl MenuItem {
    /// Can be used now: there, not blocked, not on cooldown.
    pub fn usable(&self) -> bool {
        self.available && !self.blocked && self.activatable
    }

    /// Usable, and some left of one that's spent (a Tech, ammo).
    pub fn ready(&self, id: &str) -> bool {
        let spent = id.starts_with("tech_") || id.starts_with("ammunition_");
        self.usable() && !(spent && self.count <= 0)
    }

    fn update(&mut self, status: &orbiter_protocol::MenuItemStatusCommand) {
        self.available = status.available;
        self.selected = status.selected;
        self.blocked = status.blocked;
        self.count = status.counterValue;
        self.activatable = status.activatable;
    }
}
