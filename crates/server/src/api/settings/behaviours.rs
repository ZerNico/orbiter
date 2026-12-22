//! The behaviours: what runs alongside any module, each with its own settings.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::{
    Condition, Formation, LoadoutContext, ModuleKind, PvpHelperSettings, SellOre, ShipMode,
};

/// The behaviours, each with its own settings.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BehaviourSettings {
    pub abilities: AbilitySettings,
    /// Auto Range Detector: learn the lasers' reach from hits.
    pub auto_range: bool,
    pub stuck: StuckSettings,
    /// Solve the captchas the server sets.
    pub captcha: bool,
    pub crowd: CrowdSettings,
    pub avoid_npcs: AvoidNpcSettings,
    pub anti_push: AntiPushSettings,
    pub pvp_defense: PvpDefenseSettings,
    pub pvp_helper: PvpHelperSettings,
    pub shared_danger: SharedDangerSettings,
    pub fleet_help: FleetHelpSettings,
    pub pet_gears: PetGearSettings,
    pub ammo_rules: AmmoRulesSettings,
    pub bonus_calendar: BonusCalendarSettings,
    pub auto_lab: AutoLabSettings,
    pub trinity: TrinitySettings,
    pub nova: NovaSettings,
    pub group_manager: GroupManagerSettings,
    pub dispatch: DispatchSettings,
    pub gate_dispatch: GateDispatchSettings,
    pub auction: AuctionSettings,
    pub event_config: EventConfigSettings,
    pub custom_events: CustomEventsSettings,
    pub assembly: AssemblySettings,
    pub upgrade: UpgradeSettings,
    pub auto_loadout: AutoLoadoutSettings,
    pub urgent_quest: UrgentQuestSettings,
}

/// Urgent quest: the server's timed quest taken at the quest giver and worked, so long
/// at most; only of the kinds ticked.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct UrgentQuestSettings {
    pub enabled: bool,
    pub give_up_min: u32,
    /// Taken inside a galaxy gate too: its run asked to leave at the next exit portal.
    pub allow_in_gates: bool,
    pub kill_npcs: bool,
    pub collect_ore: bool,
    pub collect_boxes: bool,
    pub sell_ore: bool,
}

impl Default for UrgentQuestSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            give_up_min: 15,
            allow_in_gates: false,
            kill_npcs: true,
            collect_ore: true,
            collect_boxes: true,
            sell_ore: true,
        }
    }
}

/// Auto Loadout: a template of the fleet's library, picked by the profile (its
/// binding: per module another, the context its items rank for), put on the ship flown, docked.
/// Each apply backs the ship up first (kept per account and hull), and may save the template as
/// the ship's server profile.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AutoLoadoutSettings {
    pub enabled: bool,
    /// The library's template by name; None: the server-saved profile (nothing applied).
    pub template: Option<String>,
    /// Config 1 of the template on config 2 and the other way round.
    pub swap: bool,
    /// What the items rank for over the template's and the module's (the binding's context).
    pub context: Option<LoadoutContext>,
    /// Per module, a template and swap instead.
    pub modules: Vec<ModuleLoadout>,
    pub settle_s: u32,
    /// Applied, a new item in the hangar the template would take: applied again.
    pub promote_on_arrival: bool,
    /// The template saved as the ship's server profile after each apply, unless the ship holds
    /// less than this share of the backup's items in a config.
    pub save_server_profile: bool,
    pub save_min_percent: u32,
    /// The backup taken of the server profile loaded onto the ship, not the fit as it is.
    pub backup_from_server_load: bool,
    pub fly_to_dock: bool,
    /// Items the template wants that another ship of the account wears: that ship's configs
    /// holding them cleared first, so they're free to fit.
    pub take_from_other_ships: bool,
    /// A galaxy gate run asked to leave at its next exit portal for a loadout due.
    pub leave_gate_early: bool,
    pub backups_per_hull: u32,
    pub retry_min: u32,
    pub clear_over: u32,
    pub move_pace_ms: u32,
    /// What each module's items rank for when neither the binding nor the template says; a
    /// module not listed: open maps.
    pub module_contexts: Vec<ModuleContext>,
}

/// A module's template over the profile's (an empty name: the server-saved profile).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModuleLoadout {
    pub module: ModuleKind,
    pub template: Option<String>,
    pub swap: bool,
}

#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ModuleContext {
    pub module: ModuleKind,
    pub context: LoadoutContext,
}

/// The default module contexts.
fn default_module_contexts() -> Vec<ModuleContext> {
    use LoadoutContext as C;
    use ModuleKind::*;
    [
        (EternalBlacklight, C::NpcBlacklight),
        (EternalBlacklightHagel, C::NpcBlacklight),
        (GalaxyGate, C::Gate),
        (Hades, C::Gate),
        (LowGate, C::Gate),
        (FiestaGate, C::Gate),
        (TrinityTrials, C::Gate),
        (MimesisMutiny, C::Mimesis),
        (VortexOfTerror, C::Gate),
        (TreacherousDomain, C::Gate),
        (GauntletOfPlutus, C::Gate),
        (Behemoth, C::NpcBlacklight),
        (Invoke, C::NpcBlacklight),
        (Strokelight, C::Boss),
        (Cubikon, C::Boss),
        (Hitac, C::Boss),
        (Pvp, C::Pvp),
        (BaseDefend, C::Pvp),
        (BaseDestroyer, C::Pvp),
    ]
    .into_iter()
    .map(|(module, context)| ModuleContext { module, context })
    .collect()
}

impl AutoLoadoutSettings {
    /// The template and swap for `module`: its own, else the profile's.
    pub fn binding(&self, module: ModuleKind) -> (Option<&str>, bool) {
        match self.modules.iter().find(|m| m.module == module) {
            Some(m) => (m.template.as_deref(), m.swap),
            None => (self.template.as_deref(), self.swap),
        }
    }

    /// The templates it names: each module's, then its own.
    pub fn templates_mut(&mut self) -> impl Iterator<Item = &mut Option<String>> {
        (self.modules.iter_mut().map(|m| &mut m.template)).chain([&mut self.template])
    }
}

impl Default for AutoLoadoutSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            template: None,
            swap: false,
            context: None,
            modules: Vec::new(),
            settle_s: 15,
            promote_on_arrival: true,
            save_server_profile: false,
            save_min_percent: 50,
            backup_from_server_load: true,
            fly_to_dock: true,
            take_from_other_ships: true,
            leave_gate_early: true,
            backups_per_hull: 3,
            retry_min: 30,
            clear_over: 10,
            move_pace_ms: 400,
            module_contexts: default_module_contexts(),
        }
    }
}

/// Auto Upgrade: items' levels raised by a rule table, finished upgrades collected.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct UpgradeSettings {
    pub enabled: bool,
    pub auto_collect: bool,
    pub check_every_s: u32,
    pub keep_uridium: u32,
    pub max_concurrent: u32,
    pub uridium_rebate: bool,
    pub rules: Vec<UpgradeRule>,
}

impl Default for UpgradeSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_collect: true,
            check_every_s: 60,
            keep_uridium: 0,
            max_concurrent: 10,
            uridium_rebate: false,
            rules: Vec::new(),
        }
    }
}

/// An item (by loot id) to raise: so many copies (0: every one) to a level.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct UpgradeRule {
    pub enabled: bool,
    pub item: String,
    pub target_level: u32,
    pub copies: u32,
    pub fill: UpgradeFill,
    pub skip_equipped: bool,
    /// Only the copies fitted on a ship (a drone included); the spare ones left alone.
    pub only_equipped: bool,
    pub one_level_at_a_time: bool,
    pub only_during_bonus_hour: bool,
    pub bonus_hour_go_deep: bool,
    pub retry_min: u32,
}

impl Default for UpgradeRule {
    fn default() -> Self {
        Self {
            enabled: false,
            item: String::new(),
            target_level: 16,
            copies: 0,
            fill: UpgradeFill::EvenOut,
            skip_equipped: false,
            only_equipped: false,
            one_level_at_a_time: false,
            only_during_bonus_hour: false,
            bonus_hour_go_deep: true,
            retry_min: 10,
        }
    }
}

/// Which copies go first: the lowest (all raised together) or the highest.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum UpgradeFill {
    #[default]
    EvenOut,
    FinishFirst,
}

/// Auto Assembly: recipes built when their conditions hold, finished ones collected.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AssemblySettings {
    pub enabled: bool,
    pub auto_collect: bool,
    pub check_every_s: u32,
    pub rules: Vec<AssemblyRule>,
}

impl Default for AssemblySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            auto_collect: true,
            check_every_s: 30,
            rules: Vec::new(),
        }
    }
}

/// A recipe to build: all its conditions met (unset ones skipped), so many at a time; built
/// ahead, it waits finished and is collected when they're met.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AssemblyRule {
    pub enabled: bool,
    pub recipe: String,
    /// Build when a booster runs low: a category (`DAMAGE`), or one booster (`booster_dmg-b01`).
    pub booster: Option<String>,
    /// Below so many percent, below so many minutes left.
    pub booster_below_percent: Option<u32>,
    pub booster_below_min: Option<u32>,
    /// Build when there are fewer of this item than so many.
    pub item: Option<String>,
    pub item_below: Option<u32>,
    /// Build when there's less Seprom in the cargo than this.
    pub seprom_below: Option<u32>,
    /// Only at this hour (local time).
    pub hour: Option<u32>,
    /// Only on these days, Monday first.
    pub days: [bool; 7],
    /// Only on these maps (none: any).
    pub only_on: Vec<AssemblyPlace>,
    pub amount: u32,
    /// As many as the resources pay for, the amount at most (by the cost catalogue).
    pub as_many_as_affordable: bool,
    /// Not built past so many of what it makes, owned and in the making (0: no goal).
    pub stock_target: u32,
    pub build_ahead: bool,
    /// After a build is collected, not again for so long (none: its build time, an hour if
    /// that's unknown).
    pub cooldown_min: Option<u32>,
    pub retry_min: u32,
}

impl Default for AssemblyRule {
    fn default() -> Self {
        Self {
            enabled: false,
            recipe: String::new(),
            booster: None,
            booster_below_percent: None,
            booster_below_min: None,
            item: None,
            item_below: None,
            seprom_below: None,
            hour: None,
            days: [true; 7],
            only_on: Vec::new(),
            amount: 1,
            as_many_as_affordable: false,
            stock_target: 0,
            build_ahead: false,
            cooldown_min: None,
            retry_min: 10,
        }
    }
}

/// Where an assembly rule may build.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AssemblyPlace {
    AnyGate,
    Escort,
    Hades,
    Blacklight,
}

/// Custom Events: abilities, items, P.E.T. gears, formations, ship configs and
/// profiles used on conditions.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct CustomEventsSettings {
    pub enabled: bool,
    /// The rules applied while the bot's paused too, for manual play.
    pub run_while_paused: bool,
    /// In the order they're tried.
    pub rules: Vec<CustomEventRule>,
}

/// A rule: its actions, fired one a tick in order while the condition holds (after the delay),
/// then not again for the cooldown. An action is an item id (`ability_…`, `tech_…`…),
/// `pet-gear:<gear>`, `formation:<formation>`, `ship-config:<1, 2 or toggle>` or
/// `config-profile:<profile>` or `shop:<item>` (a buy, at most `max_purchases` in a bot run); a
/// formation or ship config is held for the hold time.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct CustomEventRule {
    pub enabled: bool,
    pub actions: Vec<String>,
    pub condition: Condition,
    /// The condition written as text: when set, it alone applies.
    pub expression: String,
    pub cooldown_s: u32,
    pub delay_s: u32,
    pub hold_s: u32,
    /// Its shop buys in a bot run, at most.
    pub max_purchases: u32,
}

impl Default for CustomEventRule {
    fn default() -> Self {
        Self {
            enabled: false,
            actions: Vec::new(),
            condition: Condition::default(),
            expression: String::new(),
            cooldown_s: 10,
            delay_s: 0,
            hold_s: 5,
            max_purchases: 3,
        }
    }
}

/// Event Config Changer: another profile while the NPC event, the Agatus event or
/// the world boss runs, and back after.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct EventConfigSettings {
    pub enabled: bool,
    pub npc: EventEntry,
    pub agatus: EventEntry,
    pub world_boss: EventEntry,
}

/// The profiles to run on when an event starts and when it ends (none: as it is).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct EventEntry {
    pub enabled: bool,
    pub profile_active: Option<String>,
    pub profile_inactive: Option<String>,
}

/// Auto Auction: bids on auction lots shortly before their slot ends, up to a max per
/// lot.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AuctionSettings {
    pub enabled: bool,
    /// Bid the max at once, or the smallest raise over the highest bid up to it.
    pub bid_max: bool,
    pub raise_step: u32,
    pub hourly: AuctionSlot,
    pub daily: AuctionSlot,
    pub weekly: AuctionSlot,
}

impl Default for AuctionSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            bid_max: false,
            raise_step: 10_000,
            hourly: AuctionSlot::default(),
            daily: AuctionSlot::default(),
            weekly: AuctionSlot::default(),
        }
    }
}

/// An auction slot: bid on its lots this long before it ends, the lots to bid on by item.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AuctionSlot {
    pub enabled: bool,
    pub before_min: u32,
    pub before_s: u32,
    pub items: BTreeMap<String, AuctionLot>,
}

impl Default for AuctionSlot {
    fn default() -> Self {
        Self {
            enabled: false,
            before_min: 1,
            before_s: 0,
            items: BTreeMap::new(),
        }
    }
}

#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AuctionLot {
    pub bid: bool,
    /// Credits, at least 10,000.
    pub max_bid: u32,
    /// Its category, as the server said.
    pub group: String,
}

impl Default for AuctionLot {
    fn default() -> Self {
        Self {
            bid: false,
            max_bid: 10_000,
            group: String::new(),
        }
    }
}

/// Gate Dispatch: galaxy gates dispatched with GGEU, and collected.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct GateDispatchSettings {
    pub enabled: bool,
    pub log_status: bool,
    /// By the gate's dispatch id, like `dispatch_gate_g01`.
    pub gates: BTreeMap<String, GateDispatchEntry>,
}

#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct GateDispatchEntry {
    pub enabled: bool,
    /// Lower first.
    pub priority: i32,
}

/// Dispatch: retrievers hired, collected, and completed with quick coupons.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DispatchSettings {
    pub enabled: bool,
    pub use_quick_coupons: bool,
    pub log_status: bool,
    /// By the retriever's icon id, like `dispatch_retriever_a01`; one not here isn't hired, its
    /// tier its priority.
    pub retrievers: BTreeMap<String, DispatchEntry>,
}

impl Default for DispatchSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            use_quick_coupons: true,
            log_status: false,
            retrievers: BTreeMap::new(),
        }
    }
}

/// A retriever: hired, completed with quick coupons, how many at once, and its priority (lower
/// first).
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct DispatchEntry {
    pub hire: bool,
    pub quick: bool,
    pub amount: u32,
    pub priority: i32,
}

/// Group Manager: leading, members off the map, out of sight, or without the invite
/// tag kicked; one with the leader tag made the leader.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct GroupManagerSettings {
    pub enabled: bool,
    pub kick_off_map: bool,
    /// The grace for off the map and out of sight.
    pub wrong_map_timeout_s: u32,
    pub kick_not_nearby: bool,
    /// Kick members without the group's invite tag.
    pub kick_no_invited: bool,
    pub leader_tag: Option<String>,
}

impl Default for GroupManagerSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            kick_off_map: true,
            wrong_map_timeout_s: 30,
            kick_not_nearby: false,
            kick_no_invited: false,
            leader_tag: None,
        }
    }
}

/// Nova Rotation: the N.O.V.A. captain swapped for the next one when its energy runs
/// low.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct NovaSettings {
    pub enabled: bool,
    pub swap_energy_percent: u32,
    /// A new captain needs this much energy (and 10 % above the swap level).
    pub min_energy_percent: u32,
    /// The captains in the rotation, by id; a lower priority goes first.
    pub captains: BTreeMap<String, CaptainRow>,
}

impl Default for NovaSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            swap_energy_percent: 20,
            min_energy_percent: 80,
            captains: BTreeMap::new(),
        }
    }
}

#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct CaptainRow {
    pub enabled: bool,
    pub priority: i32,
}

/// Trinity Trials Level Upgrade: the Orbital Sweeper Module's drop level upgraded
/// while the event runs, a long timed build skipped, the Trinity Pass rewards claimed.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TrinitySettings {
    pub enabled: bool,
    /// Upgrade the drop level.
    pub upgrade: bool,
    pub check_interval_min: u32,
    pub skip: bool,
    /// Skip a build only with more minutes than this left (0: upgrade and skip at once, as
    /// soon as it can).
    pub skip_above_min: u32,
    pub redeem_pass: bool,
}

impl Default for TrinitySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            upgrade: true,
            check_interval_min: 5,
            skip: false,
            skip_above_min: 30,
            redeem_pass: false,
        }
    }
}

/// Auto lab upgrade: the laser, rocket, speed and shield upgrade slots topped up with
/// ore from the cargo when they fall below a level.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AutoLabSettings {
    pub enabled: bool,
    pub lasers: LabOre,
    /// Keep the slot at least at this, out of 1,000,000.
    pub lasers_target: u32,
    pub rockets: LabOre,
    pub rockets_target: u32,
    pub speed: LabOre,
    pub speed_target: u32,
    pub shield: LabOre,
    pub shield_target: u32,
    /// 1000 ores at a time, or all it takes.
    pub apply_max: bool,
    pub interval_min: u32,
    /// Ores left in the cargo.
    pub keep_in_cargo: u32,
}

impl Default for AutoLabSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            lasers: LabOre::Off,
            lasers_target: 950_000,
            rockets: LabOre::Off,
            rockets_target: 950_000,
            speed: LabOre::Off,
            speed_target: 950_000,
            shield: LabOre::Off,
            shield_target: 950_000,
            apply_max: false,
            interval_min: 5,
            keep_in_cargo: 0,
        }
    }
}

impl AutoLabSettings {
    /// The ore and level for the lab slot `slot` (laser, rockets, speed, shield); off if the
    /// slot takes no such ore.
    pub fn slot(&self, slot: usize) -> (LabOre, u32) {
        let (ore, target) = match slot {
            0 => (self.lasers, self.lasers_target),
            1 => (self.rockets, self.rockets_target),
            2 => (self.speed, self.speed_target),
            _ => (self.shield, self.shield_target),
        };
        let allowed = match slot {
            0 | 1 => ore != LabOre::Duranium,
            2 => matches!(ore, LabOre::Duranium | LabOre::Promerium),
            _ => ore != LabOre::Prometid,
        };
        (if allowed { ore } else { LabOre::Off }, target)
    }
}

/// An ore the lab takes.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum LabOre {
    Off,
    Prometid,
    Duranium,
    Promerium,
    Seprom,
    Osmium,
}

impl LabOre {
    /// Its `OreType`.
    pub fn ore_type(self) -> Option<i32> {
        let ore = match self {
            Self::Off => return None,
            Self::Prometid => SellOre::Prometid,
            Self::Duranium => SellOre::Duranium,
            Self::Promerium => SellOre::Promerium,
            Self::Seprom => SellOre::Seprom,
            Self::Osmium => SellOre::Osmium,
        };
        Some(ore.id())
    }
}

/// Bonus Calendar: the daily login calendar's reward, claimed.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BonusCalendarSettings {
    /// "Auto-claim daily reward".
    pub enabled: bool,
    /// Not before this many seconds into the session.
    pub startup_delay_s: u32,
}

impl Default for BonusCalendarSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            startup_delay_s: 30,
        }
    }
}

/// Ammo Rules: lasers, rockets and launcher ammo by conditions, over the NPC
/// killer's choice. Per kind, the first rule on whose condition holds and that has some ready
/// wins.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AmmoRulesSettings {
    pub enabled: bool,
    /// A laser rule needs this many rounds.
    pub min_laser_ammo: u32,
    /// Only for a target this near (0: any).
    pub max_target_distance: u32,
    pub rules: Vec<AmmoRule>,
}

impl Default for AmmoRulesSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            min_laser_ammo: 200,
            max_target_distance: 0,
            rules: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AmmoRule {
    pub enabled: bool,
    /// Item ids, any kinds; the first of a kind that's ready is used.
    pub items: Vec<String>,
    /// "While".
    pub condition: Condition,
}

/// Pet Gear Manager: HP-Link mid-fight, Combo Repair and P.E.T. repair between fights,
/// over the P.E.T. page's gear.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PetGearSettings {
    pub enabled: bool,
    pub hp_link: HpLinkMode,
    /// HP-Link with the hero's hull at or below this percent…
    pub hp_link_below_percent: u32,
    /// …the target within this…
    pub hp_link_range: u32,
    /// …the P.E.T.'s hull at least this percent…
    pub hp_link_min_pet_hp_percent: u32,
    /// …and none of these on.
    pub skip_while: Vec<HpLinkSkip>,
    pub combo_repair: bool,
    pub combo_repair_below_percent: u32,
    pub pet_repair: bool,
    pub pet_repair_below_percent: u32,
}

impl Default for PetGearSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            hp_link: HpLinkMode::AnyTarget,
            hp_link_below_percent: 70,
            hp_link_range: 850,
            hp_link_min_pet_hp_percent: 50,
            skip_while: vec![
                HpLinkSkip::Orcus,
                HpLinkSkip::PrismaticEndurance,
                HpLinkSkip::EnergyLeech,
                HpLinkSkip::Radiation,
            ],
            combo_repair: true,
            combo_repair_below_percent: 95,
            pet_repair: true,
            pet_repair_below_percent: 80,
        }
    }
}

/// When HP-Link may fire: never, on an NPC, or on an NPC or while an enemy fires at the hero.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum HpLinkMode {
    Off,
    AnyTarget,
    AnyTargetPvp,
}

/// What holds HP-Link back while on the hero.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum HpLinkSkip {
    Orcus,
    PrismaticEndurance,
    EnergyLeech,
    Radiation,
}

/// PvP Defense: an enemy player opening fire on the hero is
/// fought back or fled from, the module set aside, until it's gone, out of range or quiet.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct PvpDefenseSettings {
    pub enabled: bool,
    pub style: DefenseStyle,
    /// Whose attacks it answers: players of an unticked group are never shot, and fled from
    /// when they hit us.
    pub respond_to: Vec<AttackerGroup>,
    /// Held this long with no hostile player near before handing back (0: at once).
    pub post_fight_hold_s: u32,
    pub skip_gg_maps: bool,
    /// Who decides in a fight: these settings, or the bundled neural defender.
    pub decision_mode: DecisionMode,
    pub switch_config: bool,
    pub fight_mode: ShipMode,
    pub flee_mode: ShipMode,
    /// Who picks the formation: the race of the owned formations, or the neural defender.
    pub formation_mode: FormationMode,
    /// "Switch into a no-shield config": always refused, or allowed for a damage burst.
    pub config_guard: ConfigGuard,
    pub use_rsb: bool,
    pub use_dcr: bool,
    /// The ammo it may load and fire, by item: lasers, rockets (with DCR-250 and the specials),
    /// rocket launcher, particle cannon. None ticked: the loaded one stays.
    pub laser_ammo: Vec<String>,
    pub rockets: Vec<String>,
    pub launcher_ammo: Vec<String>,
    pub cannon_ammo: Vec<String>,
    /// SAB-50 (or CBO-100) while our shield is below half and the target's above a tenth.
    pub use_sab: bool,
    pub use_ish: bool,
    pub use_emp: bool,
    pub use_mines: bool,
    pub flee_mine: FleeMine,
    pub use_smb: bool,
    pub techs: Vec<PvpTech>,
    pub use_orcus: bool,
    pub use_ship_ability: bool,
    /// Rooting abilities (Fortify), only where standing still is safe.
    pub use_fortify: bool,
    pub pet_guard_on_attack: bool,
    pub pet_hp_link: bool,
    pub flee_hp_percent: u32,
    pub cloak_on_flee: bool,
    /// Flee once this many players that hit or target us are near (0: never by count).
    pub flee_at_attackers: u32,
    pub escape_method: EscapeMethod,
    /// Once the jump is charging, flying on past the portal away from the chaser.
    pub run_through_portal: bool,
    pub finish_off: bool,
    pub target_choice: TargetChoice,
    /// A target running Disruptor's Redirect: another attacker, or no fire until it ends.
    pub hold_fire_on_redirect: bool,
    pub anti_push: bool,
}

impl Default for PvpDefenseSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            style: DefenseStyle::Mixed,
            respond_to: vec![AttackerGroup::EnemyCompany],
            post_fight_hold_s: 20,
            skip_gg_maps: false,
            decision_mode: DecisionMode::Rules,
            switch_config: true,
            fight_mode: ShipMode::new(1, Formation::Pincer),
            flee_mode: ShipMode::new(2, Formation::Heart),
            formation_mode: FormationMode::Optimize,
            config_guard: ConfigGuard::AllowDamage,
            use_rsb: true,
            use_dcr: true,
            laser_ammo: items(
                "ammunition_laser_",
                &[
                    "lcb-10", "mcb-25", "mcb-50", "ucb-100", "rsb-75", "sab-50", "rb-214",
                    "idb-125", "cbo-100",
                ],
            ),
            rockets: [
                items("ammunition_rocket_", &["plt-3030", "plt-2021"]),
                items(
                    "ammunition_specialammo_",
                    &["dcr-250", "pld-8", "r-ic3", "k-300m", "sp-100x", "sr-5"],
                ),
            ]
            .concat(),
            launcher_ammo: items(
                "ammunition_rocketlauncher_",
                &["hstrm-01", "sar-02", "cbr", "eco-10", "sar-01"],
            ),
            cannon_ammo: items("ammunition_slug_", &["ths-d01", "cos-d01", "els-d01"]),
            use_sab: false,
            use_ish: true,
            use_emp: true,
            use_mines: true,
            flee_mine: FleeMine::Slow,
            use_smb: true,
            techs: vec![PvpTech::EnergyLeech],
            use_orcus: true,
            use_ship_ability: true,
            use_fortify: true,
            pet_guard_on_attack: true,
            pet_hp_link: true,
            flee_hp_percent: 10,
            cloak_on_flee: true,
            flee_at_attackers: 2,
            escape_method: EscapeMethod::Portal,
            run_through_portal: true,
            finish_off: true,
            target_choice: TargetChoice::LowestHp,
            hold_fire_on_redirect: true,
            anti_push: true,
        }
    }
}

/// A player that attacks the hero, by its relation to us: another company (or a clan at war with
/// ours), our company, or a friend (our clan, or a clan allied with ours or in a pact with it).
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum AttackerGroup {
    EnemyCompany,
    SameCompany,
    Friendly,
}

/// Item ids: `prefix` and each name.
fn items(prefix: &str, names: &[&str]) -> Vec<String> {
    names.iter().map(|n| format!("{prefix}{n}")).collect()
}

/// An in-fight switch into a config with (almost) no shield: always refused, or allowed when it
/// hits harder, we're healthy, the attacker is in range and the race is won.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ConfigGuard {
    Strict,
    AllowDamage,
}

/// When attacked: flee at once, fight and never flee, or fight and flee once losing.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DefenseStyle {
    Flee,
    Fight,
    Mixed,
}

/// Who decides in a fight: the rules (the settings), or the neural defender.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum DecisionMode {
    Rules,
    Neural,
}

/// Who picks the formation: the race of the formations owned, or the neural defender.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum FormationMode {
    Optimize,
    Neural,
}

/// The mine laid while fleeing: a slow mine (a damage mine without one), a damage mine, none.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum FleeMine {
    Slow,
    Damage,
    None,
}

/// How PvP Defense flees: straight away, or through a portal (to the base on our own X-1, X-8).
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum EscapeMethod {
    Away,
    Portal,
}

/// Which attacker PvP Defense shoots: the latest to hit us, the weakest, the nearest, the best
/// by time to kill, threat and distance.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum TargetChoice {
    FirstAttacker,
    LowestHp,
    Nearest,
    Scored,
}

/// A tech item PvP Defense may use.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum PvpTech {
    EnergyLeech,
    BackupShields,
    BattleRepairBot,
    PrecisionTargeter,
    ChainImpulse,
    ExplosiveChargingBlob,
    SpeedBurst,
    BurningTrail,
    AntiMineTransmitter,
}

/// Anti Push: what to do about a player who keeps killing the hero, or draw fire.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AntiPushSettings {
    pub enabled: bool,
    /// "Track repeat killers": this many deaths by one player…
    pub track_killers: bool,
    pub max_deaths: u32,
    /// …within this many minutes…
    pub window_min: u32,
    /// …and this, logging out for this many minutes (0: until started again).
    pub death_action: Response,
    pub death_logout_min: u32,
    pub draw_fire: bool,
    pub draw_fire_action: Response,
    pub draw_fire_logout_min: u32,
    /// A lurer isn't acted on again for this many seconds.
    pub ignore_lurer_s: u32,
    pub flee_timeout_s: u32,
}

impl Default for AntiPushSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            track_killers: true,
            max_deaths: 5,
            window_min: 180,
            death_action: Response::FleeThenPause,
            death_logout_min: 120,
            draw_fire: true,
            draw_fire_action: Response::Flee,
            draw_fire_logout_min: 30,
            ignore_lurer_s: 180,
            flee_timeout_s: 60,
        }
    }
}

/// Shared Danger: what one account meets, the others on its game server know of.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SharedDangerSettings {
    pub enabled: bool,
    /// A player who fired at or killed one of ours is fled on sight for this many minutes.
    pub remember_min: u32,
    /// "Keep off deadly maps": a map where one player killed ours this many times…
    pub keep_off: bool,
    pub keep_off_kills: u32,
    /// …within this many minutes isn't travelled to meanwhile.
    pub keep_off_min: u32,
    /// Anti Push counts the other accounts' deaths by a killer too.
    pub anti_push: bool,
}

impl Default for SharedDangerSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            remember_min: 10,
            keep_off: false,
            keep_off_kills: 3,
            keep_off_min: 30,
            anti_push: true,
        }
    }
}

/// Fleet Help: an NPC firing at one of our accounts on the game server is fought as if it fired at
/// this one, and one our accounts hold counts as ours.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct FleetHelpSettings {
    pub enabled: bool,
    /// Only for an account at most this far from the hero.
    pub radius: u32,
}

impl Default for FleetHelpSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            radius: 1500,
        }
    }
}

/// Anti Push's reactions.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Response {
    Ignore,
    Disengage,
    Flee,
    Pause,
    FleeThenPause,
    LogOut,
    FleeThenLogOut,
}

/// Crowd Avoidance.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct CrowdSettings {
    pub enabled: bool,
    /// "Ships that make a crowd"…
    pub count: u32,
    /// …within this.
    pub radius: u32,
    pub npcs: bool,
    pub enemies: bool,
    pub allies: bool,
    /// Moving away in the run config.
    pub run_config: bool,
}

impl Default for CrowdSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            count: 5,
            radius: 300,
            npcs: true,
            enemies: true,
            allies: false,
            run_config: false,
        }
    }
}

/// Avoid NPCs: the NPCs listed (by the NPC table's key) are flown around this far off, never
/// fought, and moved away from when they come nearer anyway.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AvoidNpcSettings {
    pub enabled: bool,
    pub npcs: Vec<String>,
    pub distance: u32,
}

impl Default for AvoidNpcSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            npcs: Vec::new(),
            distance: 1500,
        }
    }
}

impl Default for BehaviourSettings {
    fn default() -> Self {
        Self {
            abilities: AbilitySettings::default(),
            auto_range: true,
            stuck: StuckSettings::default(),
            captcha: true,
            crowd: CrowdSettings::default(),
            avoid_npcs: AvoidNpcSettings::default(),
            anti_push: AntiPushSettings::default(),
            pvp_defense: PvpDefenseSettings::default(),
            pvp_helper: PvpHelperSettings::default(),
            shared_danger: SharedDangerSettings::default(),
            fleet_help: FleetHelpSettings::default(),
            pet_gears: PetGearSettings::default(),
            ammo_rules: AmmoRulesSettings::default(),
            bonus_calendar: BonusCalendarSettings::default(),
            auto_lab: AutoLabSettings::default(),
            trinity: TrinitySettings::default(),
            nova: NovaSettings::default(),
            group_manager: GroupManagerSettings::default(),
            dispatch: DispatchSettings::default(),
            gate_dispatch: GateDispatchSettings::default(),
            auction: AuctionSettings::default(),
            event_config: EventConfigSettings::default(),
            custom_events: CustomEventsSettings::default(),
            assembly: AssemblySettings::default(),
            upgrade: UpgradeSettings::default(),
            auto_loadout: AutoLoadoutSettings::default(),
            urgent_quest: UrgentQuestSettings::default(),
        }
    }
}

/// Ability Controller: ship abilities and a few items, grouped by ship. Shares in percent.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AbilitySettings {
    pub enabled: bool,
    pub general: GeneralAbilities,
    pub solace: SolaceAbility,
    pub aegis: AegisAbility,
    pub orcus: OrcusAbility,
    pub citadel: CitadelAbility,
    pub spearhead: SpearheadAbility,
    pub berserker: BerserkerAbility,
}

impl Default for AbilitySettings {
    fn default() -> Self {
        Self {
            enabled: true,
            general: GeneralAbilities::default(),
            solace: SolaceAbility::default(),
            aegis: AegisAbility::default(),
            orcus: OrcusAbility::default(),
            citadel: CitadelAbility::default(),
            spearhead: SpearheadAbility::default(),
            berserker: BerserkerAbility::default(),
        }
    }
}

/// EMP, PLD-8, ISH and Energy Leech, on any ship.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct GeneralAbilities {
    pub emp: bool,
    /// EMP while the target's shield is at least this…
    pub emp_threshold_percent: u32,
    /// …and the hero's HP at most this.
    pub emp_hero_hp_below_percent: u32,
    pub pld8: bool,
    /// PLD-8 while the target's HP is at least this.
    pub pld8_min_hp_percent: u32,
    pub ish: bool,
    pub ish_hp_percent: u32,
    pub energy_leech: bool,
    pub energy_leech_hp_percent: u32,
}

impl Default for GeneralAbilities {
    fn default() -> Self {
        Self {
            emp: false,
            emp_threshold_percent: 60,
            emp_hero_hp_below_percent: 100,
            pld8: false,
            pld8_min_hp_percent: 40,
            ish: false,
            ish_hp_percent: 30,
            energy_leech: false,
            energy_leech_hp_percent: 70,
        }
    }
}

/// Solace's heal: for the hero, and for a group member on the map.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SolaceAbility {
    pub heal_self: bool,
    pub hp_percent: u32,
    pub heal_group: bool,
    pub group_hp_percent: u32,
}

impl Default for SolaceAbility {
    fn default() -> Self {
        Self {
            heal_self: false,
            hp_percent: 60,
            heal_group: false,
            group_hp_percent: 50,
        }
    }
}

/// The Aegis' hull repair on a group member: locked onto the one lowest on its hull on the map
/// within reach, then the repair, then back to the target.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AegisAbility {
    pub heal_group: bool,
    pub group_hp_percent: u32,
}

impl Default for AegisAbility {
    fn default() -> Self {
        Self {
            heal_group: false,
            group_hp_percent: 60,
        }
    }
}

/// Orcus' assimilate.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct OrcusAbility {
    pub enabled: bool,
    pub hp_percent: u32,
}

impl Default for OrcusAbility {
    fn default() -> Self {
        Self {
            enabled: false,
            hp_percent: 50,
        }
    }
}

/// Citadel and Citadel Plus.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct CitadelAbility {
    /// Prismatic Endurance under fire, the HP or the shield at most its share.
    pub prismatic: bool,
    pub prismatic_hp_percent: u32,
    pub prismatic_shield_percent: u32,
    pub draw_fire: bool,
    pub draw_fire_only_on_leader_attack: bool,
    pub protection: bool,
}

impl Default for CitadelAbility {
    fn default() -> Self {
        Self {
            prismatic: false,
            prismatic_hp_percent: 50,
            prismatic_shield_percent: 70,
            draw_fire: false,
            draw_fire_only_on_leader_attack: false,
            protection: false,
        }
    }
}

/// Spearhead and Spearhead Plus, against an enemy Citadel Plus with Prismatic Endurance up.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SpearheadAbility {
    /// JAM-X, JamX Creed and Neutralizing Marker.
    pub jamx: bool,
    pub target_marker: bool,
}

/// Berserker.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct BerserkerAbility {
    pub berserk: bool,
    /// Berserk with at least this many enemy players on the map.
    pub berserk_min_enemies: u32,
    pub revenge: bool,
    /// Revenge with at least this many players shooting the hero.
    pub revenge_min_shooters: u32,
}

impl Default for BerserkerAbility {
    fn default() -> Self {
        Self {
            berserk: false,
            berserk_min_enemies: 8,
            revenge: false,
            revenge_min_shooters: 3,
        }
    }
}

/// Stuck Detector: a ship that stops getting anywhere, or a server that ignores config
/// and formation changes, is joined again.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct StuckSettings {
    pub enabled: bool,
    /// "If the ship freezes in place".
    pub frozen: Recovery,
    /// "Recover when config changes are ignored".
    pub ignored_changes: bool,
    pub ignored_action: Recovery,
    /// After this many unanswered requests for the same change…
    pub ignored_sends: u32,
    /// …or the first this many seconds unanswered.
    pub ignored_s: u32,
}

impl Default for StuckSettings {
    fn default() -> Self {
        Self {
            enabled: true,
            frozen: Recovery::Reconnect,
            ignored_changes: true,
            ignored_action: Recovery::Relog,
            ignored_sends: 6,
            ignored_s: 30,
        }
    }
}

/// How to get going again: drop the connection and join again, or log out properly and back in.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Recovery {
    Reconnect,
    Relog,
}

/// Group settings: invites blocked, accepted or sent by player tag.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct GroupSettings {
    pub block_invites: bool,
    pub accept_invites: bool,
    /// Only from players with this tag; unset, from anyone.
    pub accept_tag: Option<String>,
    /// Leave when no other member has the accept tag.
    pub leave_if_tag_gone: bool,
    /// Leading, members may invite too.
    pub open_invites: bool,
    /// Invite the players with this tag (unset: none).
    pub auto_invite: bool,
    pub invite_tag: Option<String>,
}
