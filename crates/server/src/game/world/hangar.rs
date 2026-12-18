//! The hangar's news: ships and their fit, the inventory, N.O.V.A. captains and the assembly.

use std::collections::BTreeMap;

use orbiter_protocol::Message;

use super::{Ms, World};

/// The equipment answer for an action the server takes from the Unity client only.
pub const UNITY_ONLY: &str = "Unity client only";

impl World {
    /// A template recipe's state, and how many are in the making.
    fn note_recipe(
        &mut self,
        loot: &str,
        status: Option<&orbiter_protocol::AnyAssemblyRecipeStatusModule>,
    ) {
        self.recipes.insert(loot.to_owned(), recipe(status));
        self.recipe_builds
            .insert(loot.to_owned(), recipe_build(status));
    }

    /// The ship flown, as the roster says.
    pub fn flown_ship(&self) -> Option<i64> {
        (self.hangar_ships.iter())
            .find(|(_, _, active)| *active)
            .map(|(id, _, _)| *id)
    }

    /// What a new connection goes on with: every map change is a new game server and
    /// connection, so a Dock & switch or a stay at the dock outlives this world, and so do the
    /// quest definitions read (they don't change, and reading them all again takes minutes) and
    /// the event schedule.
    pub fn carried(&self) -> Carried {
        Carried {
            dock_switch: self.dock_switch.clone(),
            dock_stay: (self.by_hand)
                .filter(|b| matches!(b, crate::game::manual::ByHand::Dock { .. })),
            quest_infos: self.quest_infos.clone(),
            fit_ship: self.seen.fit_ship,
            clan: self.clan.carried(),
            pages: super::super::windows::Kept::of(self),
            died_at: self.death.as_ref().map(|d| d.at).or(self.died_at),
            schedule: self.schedule.clone(),
        }
    }

    /// A new connection's world goes on with what the last one carried.
    pub fn carry_on(&mut self, carried: Carried) {
        self.dock_switch = carried.dock_switch;
        if let Some(stay) = carried.dock_stay {
            self.by_hand = Some(stay);
        }
        self.quest_infos = carried.quest_infos;
        self.seen.fit_ship = carried.fit_ship;
        self.clan = carried.clan;
        carried.pages.carry_on(self);
        self.died_at = carried.died_at;
        self.schedule = carried.schedule;
    }

    /// The ship picked on the Equipment page, while it isn't the flown one.
    pub fn picked_ship(&self) -> Option<i64> {
        (self.seen.fit_ship).filter(|s| Some(*s) != self.flown_ship())
    }

    /// The last fit read of this ship.
    pub fn fit_of(&self, ship: i64) -> Option<&Equipment> {
        [&self.equipment, &self.other_fit]
            .into_iter()
            .flatten()
            .find(|e| e.ship == ship)
    }

    /// The hangar the ship of this loot id is in, if only one has it.
    pub fn hangar_of(&self, loot: &str) -> Option<i64> {
        let mut with = (self.hangars.iter()).filter(|(_, ship)| ship.eq_ignore_ascii_case(loot));
        match (with.next(), with.next()) {
            (Some((id, _)), None) => Some(*id),
            _ => None,
        }
    }

    /// The equipment answer that came at `at` or after: whether it was done, and why not.
    pub fn equip_answer_since(&self, at: Ms) -> Option<(bool, &str)> {
        (self.equip_answer.as_ref())
            .filter(|(t, _, _)| *t >= at)
            .map(|(_, ok, why)| (*ok, why.as_str()))
    }

    /// [`World::apply`] for these messages.
    pub(super) fn apply_hangar(&mut self, message: &Message, now: Ms) {
        match message {
            Message::CaptainRosterListCommand(roster) => {
                self.nova.roster_at = Some(now);
                self.nova.captains = (roster.captainList.iter().flatten())
                    .map(|c| {
                        let perks = (c.perkList.iter().flatten())
                            .map(|p| Perk {
                                kind: p.perkTypeId.clone(),
                                bonus: p.perkModifier,
                                id: p.perkId,
                                level: p.level,
                                max_level: p.levelMax,
                            })
                            .collect();
                        let captain = Captain {
                            name: c.captainName.clone(),
                            energy: c.captainEnergy,
                            max_energy: c.maxEnergy,
                            perks,
                        };
                        (c.captainId, captain)
                    })
                    .collect();
                self.nova.equipped = (roster.captainList.iter().flatten())
                    .find(|c| c.isSelected)
                    .map_or(0, |c| c.captainId);
                tracing::info!(
                    "nova: {} captains, equipped {}",
                    self.nova.captains.len(),
                    self.nova.equipped
                );
            }
            // Equipped, or the one equipped taken off.
            Message::CaptainUpdateActiveBackCommand(back) if back.result => {
                let off = self.nova.equipped == back.captainId;
                self.nova.equipped = if off { 0 } else { back.captainId };
                // The energy said was the last captain's.
                self.nova.energy = None;
                self.nova.changes += 1;
            }
            Message::EnergyUpdateCommand(energy) => {
                self.nova.energy = Some((energy.currentCaptainEnergy, energy.maxCaptainEnergy));
            }
            Message::UserInventoryModule(inventory) => {
                self.inventory = (inventory.inventoryItemModules.iter().flatten())
                    .map(|i| (i.itemId, Item::of(i, self.inventory.get(&i.itemId))))
                    .collect();
                self.discounts = Some((
                    inventory.activePremiumDiscount,
                    inventory.activeRebateSubDiscount,
                    inventory.activeHappyUpgradeDiscount,
                ));
            }
            Message::InventoryItemUpdatedCommand(update) => {
                if let Some(i) = &update.item {
                    let item = Item::of(i, self.inventory.get(&i.itemId));
                    self.inventory.insert(i.itemId, item);
                }
            }
            Message::InventoryItemModifyCommand(modify) => {
                if let Some(item) = self.inventory.get_mut(&modify.itemId) {
                    item.amount = modify.quantity;
                    item.hangar = modify.hangarId;
                }
            }
            Message::InventoryItemRemovedCommand(removed) => {
                self.inventory.remove(&removed.itemId);
            }
            Message::EquipReadyCommand(ready) => {
                if self.equip_ready != ready.ready {
                    tracing::info!(
                        "equipment: {}",
                        if ready.ready { "docked" } else { "undocked" }
                    );
                }
                self.equip_ready = ready.ready;
            }
            Message::HangarShipsCommand(hangar) => {
                // Its items (when it has them; the inventory, `UserInventoryModule`, has their
                // rest): their rolls.
                let items: Vec<_> = (hangar.items.iter().flatten())
                    .flat_map(|pack| pack.items.iter().flatten())
                    .collect();
                // Items the inventory doesn't know yet (gear just given, as a new account's
                // starter gear): planning a fit right after must see them. Known ones take the
                // hangar wearing them now (0: free), which follows the fits (a ship cleared).
                for i in &items {
                    self.inventory
                        .entry(i.itemid)
                        .and_modify(|item| {
                            item.hangar = i.hangarId;
                            item.attached_ammo.clone_from(&i.attachedAmmo);
                        })
                        .or_insert_with(|| Item {
                            loot: i.lootId.clone(),
                            amount: i.itemCount,
                            level: i.level,
                            hangar: i.hangarId,
                            attached_ammo: i.attachedAmmo.clone(),
                        });
                }
                if !items.is_empty() {
                    self.station_modules = (items.iter())
                        .filter(|i| i.lootType.ends_with("StationModuleType"))
                        .map(|i| {
                            let module = HangarModule {
                                loot: i.lootId.clone(),
                                hp: i.currentHitPoints,
                                hp_max: i.maxHitPoints,
                                repair_cost: i.moduleRepairCosts,
                            };
                            (i.itemid, module)
                        })
                        .collect();
                    self.station_modules_at = Some(now);
                    self.rolls = (items.into_iter())
                        .map(|i| (i.itemid, rolls(&i.modifiers)))
                        .collect();
                }
                self.hangar_ships = (hangar.ships.iter().flatten())
                    .map(|s| (s.shipId, s.lootId.clone(), s.isActive))
                    .collect();
                self.drone_kinds = (hangar.drones.iter().flatten())
                    .map(|d| (d.droneId, d.lootId.clone()))
                    .collect();
                self.pet_slots = (hangar.petView.as_ref())
                    .map(|p| {
                        [
                            ("lasers", p.maxLaserSlots),
                            ("generators", p.maxGeneratorSlots),
                            ("gears", p.maxGearSlots),
                            ("protocols", p.maxProtocolSlots),
                            ("heat", p.maxHeatSlots),
                        ]
                        .into_iter()
                        .filter_map(|(row, n)| Some((row, usize::try_from(n).ok()?)))
                        .collect()
                    })
                    .unwrap_or_default();
                self.hangar_ships_at = Some(now);
            }
            Message::HangarShipActivateShipCommand(answer) => {
                let ok = answer.result == 1;
                let loot = answer.currentShipLootId.clone();
                tracing::info!(
                    "hangar: ship activation {} (flying {loot})",
                    if ok { "done" } else { "refused" }
                );
                if ok {
                    for (_, ship, active) in &mut self.hangar_ships {
                        *active = *ship == loot;
                    }
                    // Its hangar is the active one now.
                    if let Some(hangar) = self.hangar_of(&loot) {
                        self.hangar = Some(hangar);
                    }
                }
                self.ship_activated = Some((ok, loot, now));
            }
            Message::HangarShipEquipmentCommand(e) => {
                let mut configs: [Fit; 2] = Default::default();
                for c in e.shipConfigs.iter().flatten() {
                    let Some(fit) = configs.get_mut(c.setId.wrapping_sub(1) as usize) else {
                        continue;
                    };
                    for (row, list) in [
                        ("lasers", &c.laser),
                        ("heavy_guns", &c.rocket),
                        ("cannons", &c.cannon),
                        ("cannon_shields", &c.cannonShield),
                        ("generators", &c.generators),
                        ("extras", &c.extra),
                        ("ship_upgrades", &c.upgrades),
                        ("drives", &c.drive),
                        ("lenses", &c.lens),
                        ("QuantumFluidCore", &c.QuantumFluidCore),
                    ] {
                        fit.ship.insert(row, ids(list));
                    }
                }
                for c in e.petConfigs.iter().flatten() {
                    let Some(fit) = configs.get_mut(c.setId.wrapping_sub(1) as usize) else {
                        continue;
                    };
                    for (row, list) in [
                        ("lasers", &c.laser),
                        ("generators", &c.generator),
                        ("gears", &c.gear),
                        ("protocols", &c.protocol),
                        ("heat", &c.heat),
                    ] {
                        fit.pet.insert(row, ids(list));
                    }
                }
                let mut drones = Vec::new();
                for c in e.droneConfigs.iter().flatten() {
                    let Some(fit) = configs.get_mut(c.setId.wrapping_sub(1) as usize) else {
                        continue;
                    };
                    for d in c.setDroneEquipment.iter().flatten() {
                        fit.drones.insert((d.droneId, "default"), ids(&d.defaults));
                        fit.drones.insert((d.droneId, "design"), ids(&d.design));
                        drones.push((d.position, d.droneId));
                    }
                }
                drones.sort();
                drones.dedup();
                self.drones = drones.into_iter().map(|(_, id)| id).collect();
                let fit = Equipment {
                    ship: e.shipId,
                    hangar: e.hangarId,
                    loot: e.lootId.clone(),
                    active: e.currentConfigId,
                    configs,
                    extras: [e.extrasSlotsSize1, e.extrasSlotsSize2]
                        .map(|n| usize::try_from(n).unwrap_or(0)),
                    at: now,
                };
                // Only the flown ship's fit is the ship's: another's (picked on the Equipment
                // page, or read by Auto Loadout for items it holds) is kept apart, or Auto
                // Loadout took the flown ship for another and flew to the dock again and again.
                if self.flown_ship().is_some_and(|f| f != e.shipId)
                    || self.picked_ship() == Some(e.shipId)
                {
                    self.other_fit = Some(fit);
                } else {
                    self.equipment = Some(fit);
                }
            }
            Message::HangarShipRepairModuleCommand(answer) => {
                tracing::info!(
                    "hangar: station module {} repair {}",
                    answer.itemId,
                    if answer.resultId == 1 {
                        "done"
                    } else {
                        "refused"
                    }
                );
                if answer.resultId == 1
                    && let Some(m) = self.station_modules.get_mut(&answer.itemId)
                {
                    m.hp = answer.currentHitPoints;
                    m.hp_max = answer.maxHitPoints.max(m.hp_max);
                }
            }
            // The server takes this action from the Unity client only (an equipment move).
            Message::AllowUnityOnlyCommand(_) => {
                self.equip_answer = Some((now, false, UNITY_ONLY.into()));
            }
            Message::HangarShipMoveItemsCommand(answer) => {
                let why = reason(answer.errorMessage.as_deref());
                self.equip_answer = Some((now, answer.result == 1, why));
            }
            // The ammo a CPU buys by itself, set.
            Message::HangarShipAutoBuyCpuAmmoCommand(answer) => {
                let ok = answer.result == 1;
                tracing::info!(
                    "hangar: CPU {} to buy {} {}",
                    answer.cpuItemId,
                    answer.ammoLootId,
                    if ok { "done" } else { "refused" }
                );
                if ok && let Some(cpu) = self.inventory.get_mut(&answer.cpuItemId) {
                    cpu.attached_ammo.clone_from(&answer.ammoLootId);
                }
                let why = reason(answer.errorMessage.as_deref());
                self.equip_answer = Some((now, ok, why));
            }
            // A drone sold: the drones left, or why not.
            Message::HangarShipSellDroneCommand(answer) => {
                let ok = answer.resultId == 1;
                let why = reason(answer.errorMessage.as_deref());
                tracing::info!(
                    "hangar: drone sale {} {why}",
                    if ok { "done" } else { "refused" }
                );
                if ok {
                    self.drone_kinds = (answer.drones.iter().flatten())
                        .map(|d| (d.droneId, d.lootId.clone()))
                        .collect();
                }
                self.equip_answer = Some((now, ok, why));
            }
            Message::HangarShipClearConfigCommand(answer) => {
                let why = reason(answer.errorMessage.as_deref());
                self.equip_answer = Some((now, answer.resultId == 1, why));
            }
            Message::HangarShipLoadConfigCommand(answer) => {
                let why = reason(answer.title.as_deref());
                self.equip_answer = Some((now, answer.resultId == 1, why));
            }
            Message::HangarShipSaveConfigCommand(answer) => {
                let why = reason(answer.title.as_deref());
                self.equip_answer = Some((now, answer.resultId == 1, why));
            }
            Message::PopupErrorMessageCommand(popup) => {
                tracing::info!("the server refused: {:?}", popup.errorCode);
                self.refused = Some((now, format!("{:?}", popup.errorCode)));
            }
            Message::AssemblyRecipeContentModule(content) => {
                // The list comes in parts. The one with the upgrade recipes themselves (no item)
                // is the whole list of upgrades: those not in it are over. A started upgrade
                // comes alone in a list of its own, and another part (two blueprints) has none:
                // both leave the others be.
                let upgrades_listed = (content.recipes.iter().flatten())
                    .any(|r| r.targetItemId == 0 && r.recipeLootId.starts_with("upgrade_"));
                if upgrades_listed {
                    self.upgrades.clear();
                    self.upgrade_lists += 1;
                }
                for r in content.recipes.iter().flatten() {
                    if r.targetItemId == 0 {
                        self.note_recipe(&r.recipeLootId, r.status.as_deref());
                    } else {
                        let key = (r.recipeLootId.clone(), r.targetItemId);
                        self.upgrades.insert(key, recipe(r.status.as_deref()));
                    }
                }
                if !content.recipes.is_empty() {
                    tracing::info!("assembly: {} recipes", self.recipes.len());
                }
            }
            Message::AssemblyRecipeStatusUpdateCommand(update) => {
                if update.targetItemId == 0 {
                    self.note_recipe(&update.lootId, update.status.as_deref());
                } else {
                    let key = (update.lootId.clone(), update.targetItemId);
                    self.upgrades.insert(key, recipe(update.status.as_deref()));
                }
            }
            Message::AssemblyRecipeRemoveCommand(removed) => {
                // Every one of that recipe, upgrades too.
                for r in removed.recipes.iter().flatten() {
                    self.recipes.remove(&r.lootId);
                    self.recipe_builds.remove(&r.lootId);
                    self.upgrades.retain(|(id, _), _| *id != r.lootId);
                }
            }
            _ => {}
        }
    }
}

/// The N.O.V.A. captains, as the server last said.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Nova {
    /// By id (`CaptainRosterListCommand`), the one equipped (0: none), and its energy now and at
    /// most (`EnergyUpdateCommand`).
    pub captains: BTreeMap<i32, Captain>,
    /// When the roster last came.
    pub roster_at: Option<Ms>,
    pub equipped: i32,
    pub energy: Option<(i32, i32)>,
    /// How many captain changes the server confirmed.
    pub changes: u32,
}

/// A config's fit: item ids by row (`slotSet` token), for the ship, the P.E.T. and each drone
/// (its `default` row, by drone id).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Fit {
    pub ship: BTreeMap<&'static str, Vec<i64>>,
    pub pet: BTreeMap<&'static str, Vec<i64>>,
    /// Per drone (by id) and row (`default`, `design`).
    pub drones: BTreeMap<(i32, &'static str), Vec<i64>>,
}

/// A ship's equipment: configs 1 and 2, the active one, since when.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Equipment {
    pub ship: i64,
    pub hangar: i64,
    pub loot: String,
    pub active: i32,
    pub configs: [Fit; 2],
    /// Each config's extras slots (`extrasSlotsSize1/2`, the slot CPUs fitted counted); 0: not
    /// known.
    pub extras: [usize; 2],
    pub at: Ms,
}

fn ids(list: &[i32]) -> Vec<i64> {
    list.iter()
        .map(|&i| i64::from(i))
        .filter(|&i| i != 0)
        .collect()
}

/// An item's rolls from its `modifiers` (`DAMAGE,20;HITCHANCE_ROCKET,-3`), each code
/// by its full name (`XP` is `EXPERIENCE`).
pub fn rolls(modifiers: &str) -> Vec<(String, i32)> {
    (modifiers.split(';'))
        .filter_map(|part| {
            let (code, value) = part.split_once(',')?;
            let code = match code.trim() {
                "XP" => "EXPERIENCE",
                code => code,
            };
            Some((code.to_owned(), value.trim().parse().ok()?))
        })
        .collect()
}

/// A refusal's reason, from its `BaseStackCommand`.
pub(super) fn reason(why: Option<&orbiter_protocol::BaseStackCommand>) -> String {
    why.map(|w| {
        if w.stringBasekey.is_empty() {
            format!("{:?}", w.enumBaseKey)
        } else {
            w.stringBasekey.clone()
        }
    })
    .unwrap_or_default()
}

/// A clan battle station module in the hangar: its hit points, most, and the credits to
/// repair it.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct HangarModule {
    pub loot: String,
    pub hp: i32,
    pub hp_max: i32,
    pub repair_cost: f64,
}

impl HangarModule {
    /// Destroyed: no hit points left.
    pub fn destroyed(&self) -> bool {
        self.hp_max > 0 && self.hp <= 0
    }
}

/// An inventory item: what it is (`lootId`), how many, its upgrade level (0 for a new one), the
/// hangar it's fitted in (0: none), and the ammo it buys by itself (an ammo- or rocket-buy CPU's;
/// empty: none set, or not read yet: only the hangar's item list says).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Item {
    pub loot: String,
    pub amount: i64,
    pub level: i32,
    pub hangar: i64,
    pub attached_ammo: String,
}

impl Item {
    /// The inventory's word on it; the ammo set stays as last read (`was`), which the inventory
    /// doesn't carry.
    fn of(i: &orbiter_protocol::InventoryItemModule, was: Option<&Self>) -> Self {
        Self {
            loot: i.lootId.clone(),
            amount: i.amount,
            level: i.upgradeLevel,
            hangar: i.hangarId,
            attached_ammo: was.map(|w| w.attached_ammo.clone()).unwrap_or_default(),
        }
    }
}

/// What an assembly recipe is doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Recipe {
    Available,
    Building,
    Ready,
    Unavailable,
}

/// How many of a recipe are in the making, and how often it was built.
fn recipe_build(status: Option<&orbiter_protocol::AnyAssemblyRecipeStatusModule>) -> (i64, i32) {
    use orbiter_protocol::AnyAssemblyRecipeStatusModule as S;
    match status {
        Some(S::AssemblyRecipeBuildStatusModule(b)) => (b.buildAmount, b.prevBuildCount),
        Some(S::AssemblyRecipeReadyToCollectStatusModule(r)) => (r.buildAmount, r.prevBuildCount),
        Some(S::AssemblyRecipeAvailableStatusModule(a)) => (0, a.currentBuildCount),
        _ => (0, 0),
    }
}

fn recipe(status: Option<&orbiter_protocol::AnyAssemblyRecipeStatusModule>) -> Recipe {
    use orbiter_protocol::AnyAssemblyRecipeStatusModule as S;
    match status {
        Some(S::AssemblyRecipeBuildStatusModule(_)) => Recipe::Building,
        Some(S::AssemblyRecipeReadyToCollectStatusModule(_)) => Recipe::Ready,
        Some(S::AssemblyRecipeUnavailableStatusModule(_)) => Recipe::Unavailable,
        _ => Recipe::Available,
    }
}

/// A N.O.V.A. captain: its name, energy, and perks.
#[derive(Clone, Debug, PartialEq)]
pub struct Captain {
    pub name: String,
    pub energy: i32,
    pub max_energy: i32,
    pub perks: Vec<Perk>,
}

/// A captain's perk (`CaptainPerkCommand`): its type (like `perk_general_hp`), bonus, id, and
/// level of how many.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Perk {
    pub kind: String,
    pub bonus: f32,
    pub id: i32,
    pub level: i32,
    pub max_level: i32,
}

/// A ship to switch to at the dock: its id and loot id, and since when it's asked.
#[derive(Debug, Clone, PartialEq)]
pub struct DockSwitch {
    pub ship: i64,
    pub loot: String,
    pub since: Ms,
}

/// What is carried from one connection to the next (see [`World::carried`]): what was asked
/// for by hand and isn't done yet (a Dock & switch, a stay at the dock: only ever a
/// `ByHand::Dock`), and the quest definitions read.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Carried {
    pub dock_switch: Option<DockSwitch>,
    pub dock_stay: Option<crate::game::manual::ByHand>,
    pub quest_infos: BTreeMap<i32, super::Quest>,
    /// The ship the Equipment page shows, picked there.
    pub fit_ship: Option<i64>,
    /// The clan as read: it doesn't change with the map.
    pub clan: crate::game::clan::Clan,
    /// What the In-Game Windows pages showed (see [`crate::game::windows::Kept`]).
    pub pages: crate::game::windows::Kept,
    /// The hero left dead: since when (see [`super::Death::at`]).
    pub died_at: Option<Ms>,
    /// The server's event schedule: the new map's comes a moment after the login, and Auto
    /// Rotation goes by this one meanwhile.
    pub schedule: Option<super::Schedule>,
}
