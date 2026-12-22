//! The bot's brain, without I/O: a [`Module`] reads the [`World`] and fills in [`Orders`]; [`step`]
//! turns those into the messages the client would send.
//!
//! One module at a time does the main job. Behaviors running alongside it and tasks now and then
//! come when a feature needs them. A module never sends anything itself, it only says what it
//! wants, so a recording replayed into a `World` can drive it in a test, and a plugin can later be
//! one more `Module`.

use orbiter_protocol::{
    AssemblyBuildRequest, AssemblyCollectAllRequest, AssemblyCollectRequest,
    AttackAbortLaserRequest, AttackLaserRequest, AttackRocketRequest, AuctionBidRequest,
    AuctionListRequest, Birthday2025ClaimRequest, Birthday2025GateEnterRequest,
    Birthday2025PointRewardRequest, CaptainActionRequest, ChangeLeaderRequest,
    DispatchCollectGateRewardRequest, DispatchCollectRetrieverRequest, DispatchGetGateListRequest,
    DispatchGetRetrieverListCommandStatusType, DispatchGetRetrieverListRequest,
    DispatchInstantCompleteRequest, DispatchSendGateRequest, DispatchSendRetrieverRequest,
    GalaxyGateBuilderInfoRequest, GalaxyGateBuilderMultiEnergyRequest,
    GalaxyGateBuilderSetupGateRequest, GroupInvitationBlockToggleRequest, GroupInvitationRequest,
    HangarListRequest, HangarShipActivateShipRequest, HangarShipClearConfigRequest,
    HangarShipEquipmentRequest, HangarShipLoadConfigRequest, HangarShipMoveItemsRequest,
    HangarShipSaveConfigRequest, HarvestRequest, InstantRepairRequest, InvitationAcceptRequest,
    InvitationCreationRequest, InvitationMode, InvitationModeModule, InvitationModeRequest,
    InvitationRejectRequest, JumpRequest, KickMemberRequest, KillScreenOptionTypeModule,
    KillScreenRepairRequest, LabItem, LabItemModule, LabUpdateItemRequest, LabUpdateRequest,
    LeaveGroupRequest, LegacyModule, LoginRequest, LogoutCancelRequest, MenuActionRequest,
    MenuActionRequestActionType, Message, OptionType, OptionalType, OreCountModule, OreType,
    OreTypeModule, PetGearActivationRequest, PetGearType, PetGearTypeModule, PetRequest,
    PetRequestType, ShipSelectRequest, SourceType, SynthesisInventoryRequest, TradeRequest,
    TradeSellOreRequest, TrinityTrialsClaimPassRewardRequest,
    TrinityTrialsDropLevelOptionalRequest, TrinityTrialsGateEnterRequest, TrinityTrialsUIRequest,
    UIWindowUpdateRequest, VoyagersGateEnterRequest, VoyagersUIRequest,
};

use super::atlas::Atlas;
use super::behaviours::abilities::AbilityController;
use super::behaviours::anti_push::AntiPush;
use super::behaviours::assembly::{AssemblyOrder, AutoAssembly};
use super::behaviours::auction::{AuctionOrder, AutoAuction};
use super::behaviours::auto_cpu::AutoCpu;
use super::behaviours::auto_lab::AutoLab;
use super::behaviours::auto_loadout::{AutoLoadout, EquipOrder};
use super::behaviours::auto_range::AutoRange;
use super::behaviours::avoid_npcs::AvoidNpcs;
use super::behaviours::calendar::BonusCalendar;
use super::behaviours::captcha::CaptchaSolver;
use super::behaviours::crowd::CrowdAvoidance;
use super::behaviours::custom_events::{CustomEvents, Reach};
use super::behaviours::dispatch::{Dispatch, DispatchOrder};
use super::behaviours::dock_switch::DockSwitch;
use super::behaviours::event_config::{EventConfigChanger, RotationHold};
use super::behaviours::gate_dispatch::{GateDispatch, GateOrder};
use super::behaviours::group::{GroupKeeper, GroupOrder};
use super::behaviours::logout::Logout;
use super::behaviours::nova::NovaRotation;
use super::behaviours::ore_seller::OreSeller;
use super::behaviours::pet::{PetKeeper, PetOrder, gear};
use super::behaviours::pvp_defense::PvpDefense;
use super::behaviours::pvp_helper::{PvpHelper, PvpHelperIdle};
use super::behaviours::radiation::RadiationExit;
use super::behaviours::repair::AutoRepair;
use super::behaviours::revive::Revive;
use super::behaviours::rotation::{self, Rotation};
use super::behaviours::safety::{Escaping, Safety};
use super::behaviours::shared_danger::SharedDanger;
use super::behaviours::stuck::StuckDetector;
use super::behaviours::trinity::TrinityUpgrade;
use super::behaviours::upgrade::AutoUpgrade;
use super::behaviours::urgent_quest::UrgentQuest;
use super::connection::{logout_request, logout_window};
use super::gates;
use super::human::Human;
use super::loadout::Loadout;
use super::manual::Manual;
use super::modules::galaxy_trek::TrekChores;
use super::modules::gate_spinner::GgOrder;
use super::modules::{
    Blacklight, Boss, Collect, Cubikon, DeepSpaceEchoes, EternalBlacklight, FiestaGate, Follow,
    GalaxyGate, GalaxyTrekDailies, GauntletOfPlutus, HadesGate, Hitac, KillCollect,
    KristallonApotheosis, LowGate, MimesisMutiny, NpcKiller, Palladium, Patrol, Pvp, Quarantine,
    QuestModule, Spaceball, TrainBuilder, Trainwreck, TreacherousDomain, TrinityTrials, UnknownMap,
    VortexOfGreed, VortexOfTerror, VoyagersAscent, Zen, collect::collect_request, gate, palladium,
};
use super::pathfinder;
use super::quest_giver::QuestGiver;
use super::requests;
use super::shop::{Shop, ShopOrder};
use super::tasks::Tasks;
use super::tasks::clan_credits::ClanOrder;
use super::tasks::skylab::{SkylabOrder, TRANSPORT_MODULE};
use super::travel::Travel;
use super::world::{Ms, Skylab, World};
use crate::api::Recovery;
use crate::api::{LoadoutTemplate, ModuleKind, Profile, RotationView, ShipMode};
use crate::game::geometry::distance;

/// What a module wants done this tick; unset is "nothing".
#[derive(Default, Debug, PartialEq)]
pub struct Orders {
    /// Fly the hero there.
    pub move_to: Option<(i32, i32)>,
    /// Straight there, past the map's edge too (no route, not kept on the map).
    pub out_of_map: Option<(i32, i32)>,
    /// Collect the box with this hash, which the hero is at.
    pub collect: Option<String>,
    /// Give this box its collect retries back first.
    pub forget_retries: Option<String>,
    /// Jump through the gate the hero is at.
    pub jump: bool,
    /// Stop the hero where it is.
    pub stop: bool,
    /// Ask the server to log out.
    pub logout: bool,
    /// Take back the logout asked for.
    pub cancel_logout: bool,
    /// Use these items from the item bar.
    pub use_items: Vec<String>,
    /// Activate these items of the item bar (fire the launcher, the cannon…).
    pub activate_items: Vec<String>,
    /// Fire a rocket at this ship.
    pub rocket: Option<Fire>,
    /// What to ask of the P.E.T.
    pub pet: Vec<PetOrder>,
    /// Switch to this ship config.
    pub config: Option<u8>,
    /// Press these buttons of the client's menu (`UIButtonTriggerRequest`).
    pub use_buttons: Vec<String>,
    /// Send these legacy requests.
    pub legacy: Vec<String>,
    /// Lock onto this ship.
    pub select: Option<Select>,
    /// Fire the lasers at this ship.
    pub fire: Option<Fire>,
    /// The ship config and formation the module wants (the roam config otherwise).
    pub mode: Option<ShipMode>,
    /// Come back from the kill screen this way.
    pub revive: Option<OptionType>,
    /// Instantly repair at this repair dock.
    pub instant_repair: Option<i32>,
    /// Open the trade at this refinery.
    pub trade: Option<i32>,
    /// Sell this ore (its `OreType`), this many.
    pub sell_ore: Option<(i32, i64)>,
    /// What to do about the group.
    pub group: Vec<GroupOrder>,
    /// Players held back from the group's auto-invite until then (0: no longer).
    pub invite_holds: Vec<(i32, Ms)>,
    /// No group formed (invites, accepts) until then; 0: again now.
    pub group_pause: Option<Ms>,
    /// Stop firing the lasers.
    pub stop_firing: bool,
    /// What to ask of the lab.
    pub lab: Option<LabOrder>,
    /// What to ask of the Skylab, in order.
    pub skylab: Vec<SkylabOrder>,
    /// What to ask of the clan.
    pub clan: Vec<ClanOrder>,
    /// What to ask of the Trinity Trials.
    pub trinity: Vec<TrinityOrder>,
    /// What to ask of the Voyager's Ascent.
    pub voyagers: Option<VoyagersOrder>,
    /// What to ask of the Fiesta Gate.
    pub fiesta: Vec<FiestaOrder>,
    /// What to ask of the Deep Space Echoes.
    pub expedition: Vec<ExpeditionOrder>,
    /// Ask for the N.O.V.A. captains, or equip one (its id; the one equipped: taken off).
    pub nova: Option<NovaOrder>,
    /// What to ask of the dispatch.
    pub dispatch: Vec<DispatchOrder>,
    /// What to ask of the gate dispatch.
    pub gate_dispatch: Vec<GateOrder>,
    /// What to ask of the galaxy gate builder.
    pub gg: Option<GgOrder>,
    /// Open these client windows (by item id) first, as the client shows one before using it.
    pub windows: Vec<&'static str>,
    /// Open this quest giver (by its asset id), approached.
    pub quest_giver: Option<i32>,
    /// Go to the quest giver (the Quest module wants quests taken); the one on this map (the
    /// home map's otherwise).
    pub visit_quest_giver: bool,
    pub quest_giver_map: Option<u32>,
    /// The quest the visit is to take: once it's held, the visit is over.
    pub quest_giver_for: Option<i32>,
    /// Have the Ore Seller sell this ore (`OreType`) for a quest.
    pub sell_for_quest: Option<i32>,
    /// What to ask of the assembly.
    pub assembly: Vec<AssemblyOrder>,
    /// What to ask of the hangar's equipment.
    pub equip: Vec<EquipOrder>,
    /// Join again (the module can't ask the fleet itself).
    pub recover: Option<Recovery>,
    /// Fly the ship in this hangar (the fleet logs out, switches, logs back in), and whether to
    /// fly to safety before logging out.
    pub hangar: Option<(i64, bool)>,
    /// What to ask of the auction.
    pub auction: Vec<AuctionOrder>,
    /// What to ask of the fleet, which the module can't do itself.
    pub ask: Vec<FleetAsk>,
    /// Buy one of this item (its loot id) from the shop (see [`Shop::buy`]).
    pub buy: Option<String>,
    /// What to send the shop.
    pub shop: Vec<ShopOrder>,
    /// What to ask of a clan battle station.
    pub cbs: Vec<super::cbs::CbsOrder>,
    /// Shop tabs to have listed fresh, a list from before the time
    /// given stale too (see [`Shop::refresh_since`]).
    pub shop_fresh: Vec<(String, Option<Ms>)>,
    /// Requests sent as they are (see [`requests`]), each once.
    pub requests: Vec<Message>,
}

impl Orders {
    /// Send `message` this tick, once however often it's asked for.
    pub fn request(&mut self, message: Message) {
        if !self.requests.contains(&message) {
            self.requests.push(message);
        }
    }

    /// No laser or rocket fire this tick, and the lasers stopped.
    pub fn hold_fire(&mut self) {
        self.stop_firing = true;
        (self.fire, self.rocket) = (None, None);
    }
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum NovaOrder {
    Roster,
    Toggle(i32),
}

/// Ask the Trinity Trials window for its overview, pass or drop level; upgrade (or skip the
/// build of) the drop level, paying so much of an item; claim the pass's free or VIP rewards.
#[derive(Debug, PartialEq, Clone)]
pub enum TrinityOrder {
    Info(OptionalType),
    Upgrade {
        cost: String,
        amount: i32,
    },
    Claim {
        vip: bool,
    },
    /// Into the gate, its window open: with an attribute, at a difficulty.
    Enter {
        attribute: i32,
        difficulty: i32,
    },
}

/// Ask the Voyager's Ascent for its window and pass, or to enter a level, free or for a token.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum VoyagersOrder {
    Info,
    Enter { level: i32, free: bool },
}

/// Ask the Deep Space Echoes: its level info, its ship roster;
/// choose the ships (by hangar), fly one (0: none), buy the ticket, jump a restart to a level,
/// reset to level 1, leave; or click a map asset (the ship selection, a hall gate) by its id.
#[derive(Debug, PartialEq, Clone)]
pub enum ExpeditionOrder {
    Info,
    Ships,
    Select(Vec<i64>),
    Activate(i64),
    BuyTicket,
    JumpTo(i32),
    Reset,
    Back,
    Asset(i32),
}

impl ExpeditionOrder {
    fn message(self) -> Message {
        use orbiter_protocol as p;
        match self {
            Self::Info => Message::ExpeditionInfoRequest(p::ExpeditionInfoRequest {}),
            Self::Ships => Message::ExpeditionShipListRequest(p::ExpeditionShipListRequest {}),
            Self::Select(hangars) => {
                Message::ExpeditionSelectShipRequest(p::ExpeditionSelectShipRequest {
                    hangarId: hangars,
                })
            }
            Self::Activate(hangar) => {
                Message::ExpeditionActivateShipRequest(p::ExpeditionActivateShipRequest {
                    hangarId: hangar,
                })
            }
            Self::BuyTicket => {
                Message::ExpeditionBuyTicketRequest(p::ExpeditionBuyTicketRequest {})
            }
            Self::JumpTo(level) => {
                Message::ExpeditionJumpTargetLevelRequest(p::ExpeditionJumpTargetLevelRequest {
                    jumpTargetLevel: level,
                })
            }
            Self::Reset => Message::ExpeditionResetRequest(p::ExpeditionResetRequest {}),
            Self::Back => Message::ExpeditionBackRequest(p::ExpeditionBackRequest {}),
            Self::Asset(asset) => requests::asset(asset),
        }
    }
}

/// Ask the Fiesta Gate for its activity rewards (and window), claim the rewards reached, open its
/// window at its portal (by the portal's id), or enter a tier, its window open.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum FiestaOrder {
    Info,
    Claim,
    Open(i32),
    Enter(i32),
}

/// Ask the lab for its slots, or top one up (its index) with an ore (its `OreType`), so many.
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum LabOrder {
    Ask,
    TopUp {
        slot: usize,
        ore: i32,
        units: i64,
    },
    /// Asked, then topped up (a quest's ore upgrade sends both).
    AskAndTopUp {
        slot: usize,
        ore: i32,
        units: i64,
    },
}

/// A lock, as the client's click on a ship sends it (`ShipSelectRequest`).
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Select {
    pub target: i32,
    pub target_x: i32,
    pub target_y: i32,
    pub pos_x: i32,
    pub pos_y: i32,
    pub click_x: i32,
    pub click_y: i32,
}

impl Select {
    /// The lock as the Unity client clicks `target` at `(tx, ty)` (`CombatManager`): where on its
    /// 1280x1024 screen, centred on the hero and off by `jitter`, and the target's position in
    /// its odd encoding.
    pub fn click(here: (i32, i32), target: i32, (tx, ty): (i32, i32), jitter: (i32, i32)) -> Self {
        let click_x =
            (640 + (f64::from(tx - here.0) * 0.92).round() as i32 + jitter.0).clamp(0, 1280);
        let click_y =
            (512 - (f64::from(ty - here.1) * 0.92).round() as i32 + jitter.1).clamp(0, 1024);
        let pos_y = -ty;
        Select {
            target,
            target_x: tx,
            target_y: pos_y - (tx + pos_y + pos_y + tx) % 8,
            pos_x: tx,
            pos_y,
            click_x,
            click_y,
        }
    }
}

/// Lasers at a ship, where it is.
#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Fire {
    pub target: i32,
    pub x: i32,
    pub y: i32,
}

/// The bot's main job: one at a time, ticked while the account is running and in the game. It
/// reads its settings from the account's profile every tick, so a change applies at once.
pub trait Module: Send {
    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders);
    /// The map to travel to before it works: the working map, unless it knows better.
    fn travel(
        &mut self,
        _world: &World,
        profile: &Profile,
        _atlas: &Atlas,
        _now: Ms,
    ) -> Option<u32> {
        profile.working_map
    }
    /// While travelling to its map: what it does on the way (fire back, say); `true` when it
    /// takes the ship this tick and the trip waits.
    fn on_the_way(
        &mut self,
        _world: &World,
        _profile: &Profile,
        _now: Ms,
        _orders: &mut Orders,
    ) -> bool {
        false
    }
    /// What it's at, for the UI.
    fn status(&self, _profile: &Profile) -> Option<String> {
        None
    }
    /// A new connection: the world starts empty again.
    fn joined(&mut self) {}
    /// Who asks for a galaxy gate run to be left; ahead of each tick.
    fn gate_exit(&mut self, _asked: &gate::GateExit) {}
    /// What a gate module reads of the account (its gates' availability, what Auto Rotation
    /// owns); ahead of each tick.
    fn gate_floor(&mut self, _setup: &rotation::Setup) {}
    /// Its day, for Auto Rotation's daily latch (a gate module's `DailyEventModule`).
    fn daily(&self, _world: &World) -> Option<gate::Daily> {
        None
    }
    /// Why the schedule's next hour and Auto Rotation may not switch away from it now:
    /// a gate module mid-run, by default.
    fn holds_switch(&self, world: &World, _profile: &Profile, _now: Ms) -> Option<String> {
        let daily = self.daily(world).filter(|d| d.mid_run)?;
        Some(format!("{} is mid-run", daily.name))
    }
    /// The Galaxy Trek missions it gave up today, for the chores beside it.
    fn trek_given_up(&self) -> Option<&std::collections::BTreeSet<crate::api::TrekQuest>> {
        None
    }
    /// The P.E.T. gear it wants on now, over the page's; read ahead of each tick.
    fn pet_gear(&self) -> Option<i16> {
        None
    }
    /// The Black Light times learnt since they were last taken, for the fleet to keep.
    fn bl_times(&mut self) -> Option<super::modules::blacklight::BlTimes> {
        None
    }
    /// Daily Quests' paid rerolls counted since they were last taken, for the fleet to keep.
    fn paid_rerolls(&mut self) -> Option<super::modules::daily_quests::PaidRerolls> {
        None
    }
    /// The P.E.T. put away now (a gate module's); read ahead of each tick.
    fn pet_away(&self, _world: &World) -> bool {
        false
    }
    /// The P.E.T. out (true) or in (false) whatever the page says (a gate module's); read ahead
    /// of each tick.
    fn pet_enabled(&self, _world: &World) -> Option<bool> {
        None
    }
    /// An NPC (its id) for the P.E.T.'s Enemy Locator to find (the Quest module's); read ahead of
    /// each tick.
    fn pet_locate(&self, _world: &World, _profile: &Profile) -> Option<i32> {
        None
    }
    /// The NPCs (by id) it hunts and sees none of now, for a follower's P.E.T. to locate (see
    /// [`super::behaviours::fleet_locator`]); read ahead of each tick.
    fn wanted_npcs(&self, _world: &World) -> Vec<i32> {
        Vec::new()
    }
    /// On its gate's map: the safety, travel and the like leave the ship to it there.
    fn in_gate(&self, _world: &World) -> bool {
        false
    }
    /// In its gate: the wave the gate says it's on, where known.
    fn gate_wave(&self, _world: &World) -> Option<i16> {
        None
    }
    /// Outside its gate, the safety may take the ship now (QZ's "Play safe" off: only while
    /// waiting for the group).
    fn safety(&self, _world: &World) -> bool {
        true
    }
    /// Destroyed now, back on the spot in its gate (no revive at the base after dying in a row).
    fn revive_in_gate(&self, _world: &World) -> bool {
        false
    }
    /// Destroyed now, back by the Vortex of Greed's own way (`STRIKE_AND_EXIT`).
    fn strike_and_exit(&self, _world: &World) -> bool {
        false
    }
    /// A group gate's module: which gate, and the stage it's on (0: not in yet), for the fleet's
    /// group board; read each tick.
    fn board(&self, _world: &World) -> Option<(crate::api::BoardGate, i32)> {
        None
    }
}

/// The module a profile chooses; `seed` for anything it does at random.
pub fn module(kind: ModuleKind, seed: u64) -> Box<dyn Module> {
    match kind {
        ModuleKind::Patrol => Box::new(Patrol::new(seed)),
        ModuleKind::Collect => Box::new(Collect::new(seed)),
        ModuleKind::NpcKiller => Box::new(NpcKiller::new(seed)),
        ModuleKind::KillCollect => Box::new(KillCollect::new(seed)),
        ModuleKind::GalaxyGate => Box::new(GalaxyGate::new(seed)),
        ModuleKind::VoyagersAscent => Box::new(VoyagersAscent::new(seed)),
        ModuleKind::TrinityTrials => Box::new(TrinityTrials::new(seed)),
        ModuleKind::GauntletOfPlutus => Box::new(GauntletOfPlutus::new(seed)),
        ModuleKind::MimesisMutiny => Box::new(MimesisMutiny::new(seed)),
        ModuleKind::FiestaGate => Box::new(FiestaGate::new(seed)),
        ModuleKind::KristallonApotheosis => Box::new(KristallonApotheosis::new(seed)),
        ModuleKind::VortexOfTerror => Box::new(VortexOfTerror::new(seed)),
        ModuleKind::Follow => Box::new(Follow::new(seed)),
        // Kill & Collect (or a hangar's job); the Ore Seller sells, the P.E.T. keeper puts the
        // gear on.
        ModuleKind::Palladium => Box::new(Palladium::new(seed)),
        ModuleKind::Zen => Box::new(Zen::new()),
        ModuleKind::Quest => Box::new(QuestModule::new(seed)),
        ModuleKind::TrainBuilder => Box::new(TrainBuilder::new(seed)),
        ModuleKind::DailyQuests => Box::new(super::modules::DailyQuests::new(seed)),
        ModuleKind::Hitac => Box::new(Hitac::new(seed)),
        ModuleKind::Behemoth => Box::new(Blacklight::new(Boss::Behemoth, seed)),
        ModuleKind::Invoke => Box::new(Blacklight::new(Boss::Invoke, seed)),
        ModuleKind::Strokelight => Box::new(Blacklight::new(Boss::Strokelight, seed)),
        ModuleKind::Spaceball => Box::new(Spaceball::new(seed)),
        ModuleKind::UnknownMap => Box::new(UnknownMap::new(seed)),
        ModuleKind::Cubikon => Box::new(Cubikon::new(seed)),
        ModuleKind::TreacherousDomain => Box::new(TreacherousDomain::new(seed)),
        ModuleKind::Hades => Box::new(HadesGate::new(seed)),
        ModuleKind::Quarantine => Box::new(Quarantine::new(seed)),
        ModuleKind::EternalBlacklight => Box::new(EternalBlacklight::new(seed)),
        ModuleKind::EternalBlacklightHagel => {
            Box::new(super::modules::EternalBlacklightHagel::new(seed))
        }
        ModuleKind::GalaxyTrekDailies => Box::new(GalaxyTrekDailies::new(seed)),
        ModuleKind::DeepSpaceEchoes => Box::new(DeepSpaceEchoes::new(seed)),
        ModuleKind::Pvp => Box::new(Pvp::new(seed)),
        ModuleKind::Trainwreck => Box::new(Trainwreck::new(seed)),
        ModuleKind::BaseBuilder => Box::new(super::modules::BaseBuilder::new(seed)),
        ModuleKind::BaseDefend => Box::new(super::modules::BaseDefend::new(seed)),
        ModuleKind::BaseDestroyer => Box::new(super::modules::BaseDestroyer::new(seed)),
        ModuleKind::VortexOfGreed => Box::new(VortexOfGreed::new(seed)),
        ModuleKind::Labyrinth => Box::new(super::modules::Labyrinth::new(seed)),
        ModuleKind::LowGate => Box::new(LowGate::new(seed)),
        ModuleKind::PvpHelper => Box::new(PvpHelperIdle),
    }
}

/// A new target this close to the current one isn't sent again.
const SAME_TARGET: f64 = 20.0;
/// A move this close to where the hero is isn't sent at all.
const HERE: f64 = 10.0;

/// What a behaviour asks of the fleet: a stuck ship's recovery, a pause, or a logout for a while
/// (0 minutes: until started again by hand). An ask is for the fleet manager to act on this
/// account; facts for the other accounts go to the hub instead ([`crate::game::hub::Notes`]),
/// and the two never cross: the manager acts on no note, and no bot reads an ask.
#[derive(Debug, Clone, PartialEq)]
pub enum FleetAsk {
    Recover(Recovery),
    Pause(String),
    LogOut {
        why: String,
        minutes: u32,
    },
    /// Run this module instead of the profile's, not saved (a gate's "no attempts" action).
    Module(gates::Instead),
    /// Keep this change to the account's gate availability.
    Gate(gates::GateMark),
    /// Keep this as the ship to switch back to from the Galaxy Gate's spin ship (none: back on it).
    SpinBack(Option<i64>),
    /// Run on this profile for now, not saved (the Event Config Changer; Auto Rotation on
    /// startup), until the schedule moves on.
    Profile(String),
    /// Back off a profile asked for so: a running Auto Rotation plan decides.
    ProfileBack,
    /// Fly on the ship in this hangar: logged out, switched, logged back in.
    Hangar(i64),
    /// The same, logged out where the ship stands, no flight to safety first.
    HangarHere(i64),
    /// Auto Rotation's target over the schedule (none: nothing over it), not saved.
    Rotate(Option<rotation::Target>),
    /// What Auto Rotation is doing, for the UI.
    RotationStatus(Option<RotationView>),
    /// The !primetime / !farming given at this time (Unix ms) holds no more: forgotten.
    CommandDone(i64),
    /// The ship in this hangar was activated in the game: it's the one flown now.
    HangarActivated(i64),
}

/// What runs beside the module for one bot run: coming back after a death, the safety, travel
/// to the working map, and the auto-repair CPU.
pub struct Crew {
    pub revive: Revive,
    pub safety: Safety,
    pub travel: Travel,
    pub ore_seller: OreSeller,
    pub repair: AutoRepair,
    pub auto_cpu: AutoCpu,
    pub pet: PetKeeper,
    pub group: GroupKeeper,
    pub stuck: StuckDetector,
    pub captcha: CaptchaSolver,
    pub crowd: CrowdAvoidance,
    pub avoid_npcs: AvoidNpcs,
    pub radiation: RadiationExit,
    pub anti_push: AntiPush,
    pub pvp_defense: PvpDefense,
    pub pvp_helper: PvpHelper,
    pub calendar: BonusCalendar,
    pub lab: AutoLab,
    pub trinity: TrinityUpgrade,
    pub nova: NovaRotation,
    pub dispatch: Dispatch,
    pub gate_dispatch: GateDispatch,
    pub trek: TrekChores,
    pub auction: AutoAuction,
    pub event_config: EventConfigChanger,
    pub custom_events: CustomEvents,
    pub abilities: AbilityController,
    pub fleet_locator: super::behaviours::fleet_locator::FleetLocator,
    pub auto_range: AutoRange,
    pub assembly: AutoAssembly,
    pub upgrade: AutoUpgrade,
    pub auto_loadout: AutoLoadout,
    pub dock_switch: DockSwitch,
    pub quest_giver: QuestGiver,
    pub urgent: UrgentQuest,
    pub rotation: Rotation,
    /// Who asks the gate run to leave at its next exit portal.
    pub gate_exit: gate::GateExit,
    /// What a behaviour asks of the fleet, which the bot can't do itself.
    pub ask: Vec<FleetAsk>,
    pub shared_danger: SharedDanger,
    /// What the account tells the others on its game server, from the last tick (see
    /// [`crate::game::hub`]).
    pub notes: crate::game::hub::Notes,
    pub loadout: Loadout,
    pub human: Human,
    pub shop: Shop,
    pub tasks: Tasks,
    /// What's asked for on the map by hand.
    pub manual: Manual,
}

impl Crew {
    /// A new connection: what's learnt of the last one's lab and captains goes.
    pub fn joined(&mut self) {
        self.lab = AutoLab::default();
        self.abilities.joined();
        self.tasks.joined();
        self.nova = NovaRotation::default();
        self.dispatch = Dispatch::default();
        self.gate_dispatch = GateDispatch::default();
        self.auction = AutoAuction::default();
        self.event_config.joined();
        self.rotation.joined();
        self.assembly.joined();
        self.upgrade.joined();
        self.pvp_helper.joined();
        self.auto_loadout.joined();
        // A visit's state and the asks counted belong to the connection's world.
        self.quest_giver.joined();
        self.urgent.joined();
        self.shop.joined();
        // The assembly opened again, the mission list asked for again.
        self.trek = TrekChores::default();
        self.group.joined();
    }

    pub fn new(seed: u64) -> Self {
        Self {
            revive: Revive::default(),
            safety: Safety::new(seed.rotate_left(17)),
            travel: Travel::new(seed.rotate_left(31)),
            ore_seller: OreSeller::default(),
            repair: AutoRepair::default(),
            auto_cpu: AutoCpu::default(),
            pet: PetKeeper::default(),
            group: GroupKeeper::default(),
            stuck: StuckDetector::default(),
            captcha: CaptchaSolver::default(),
            crowd: CrowdAvoidance::default(),
            avoid_npcs: AvoidNpcs::default(),
            radiation: RadiationExit::default(),
            anti_push: AntiPush::default(),
            pvp_defense: PvpDefense::default(),
            pvp_helper: PvpHelper::new(seed.rotate_left(47)),
            calendar: BonusCalendar::default(),
            lab: AutoLab::default(),
            trinity: TrinityUpgrade::default(),
            nova: NovaRotation::default(),
            dispatch: Dispatch::default(),
            gate_dispatch: GateDispatch::default(),
            trek: TrekChores::default(),
            auction: AutoAuction::default(),
            event_config: EventConfigChanger::default(),
            custom_events: CustomEvents::default(),
            abilities: AbilityController::default(),
            fleet_locator: Default::default(),
            auto_range: AutoRange::default(),
            assembly: AutoAssembly::default(),
            upgrade: AutoUpgrade::default(),
            auto_loadout: AutoLoadout::default(),
            dock_switch: DockSwitch::default(),
            quest_giver: QuestGiver::by_hand(),
            urgent: UrgentQuest::new(seed.rotate_left(13)),
            rotation: Rotation::default(),
            gate_exit: gate::GateExit::default(),
            ask: Vec::new(),
            shared_danger: SharedDanger::default(),
            notes: Default::default(),
            loadout: Loadout::default(),
            human: Human::new(seed.rotate_left(43)),
            shop: Shop::default(),
            tasks: Tasks::default(),
            manual: Manual::default(),
        }
    }
}

/// The account and the hub, once a tick on every path a bot ticks (running, paused, logging
/// out), before anything else: what it tells the others (its module's group gate and stage, and
/// Shared Danger's news), and the hub's danger read into the safety, which every path runs.
pub fn hub_tick(
    crew: &mut Crew,
    module: &dyn Module,
    world: &mut World,
    profile: &Profile,
    now: Ms,
) {
    match module.board(world) {
        Some((gate, stage)) => crew.notes.post(super::behaviours::group::GateSeat {
            gate,
            stage,
            group_leader: world.group.as_ref().map(|g| g.leader),
        }),
        None => crew.notes.withdraw::<super::behaviours::group::GateSeat>(),
    }
    let danger = &mut crew.shared_danger;
    danger.tell(world, profile, now, &mut crew.notes);
    danger.update(world, profile, &mut crew.safety);
    danger.warn(world, profile, now, &mut crew.safety);
}

/// One bot tick: the safety first, which takes the ship when the hull is low or an enemy is after
/// us, and the module only when it doesn't.
/// `profile`: the profile it runs on, and its name; `loadout`: the library's template it names;
/// `rotation`: the account's Auto Rotation.
#[allow(clippy::too_many_arguments)]
pub fn tick(
    crew: &mut Crew,
    module: &mut dyn Module,
    world: &mut World,
    (profile, profile_name): (&Profile, &str),
    loadout: Option<&LoadoutTemplate>,
    rotation: &rotation::Setup,
    atlas: &Atlas,
    now: Ms,
) -> Vec<Message> {
    let mut orders = Orders::default();
    world.gate_wave = module.gate_wave(world);
    if profile.module == ModuleKind::Hitac {
        world.dock_ring_scale = Some(f64::from(profile.hitac.dock_ring_scale_percent) / 100.0);
    }
    (crew.auto_range).tick(world, profile.behaviours.auto_range, now);
    (crew.anti_push).note_death(world, profile, &mut crew.notes);
    crew.pvp_defense.note_death(world, profile, now);
    clan_credits(crew, world, profile, (now, rotation.local), &mut orders);
    crew.revive.strike_and_exit = module.strike_and_exit(world);
    group_tick(crew, world, profile, now, &mut orders);
    // Destroyed, or just back: nothing else goes on.
    if !(crew.revive).tick(
        world,
        profile,
        module.revive_in_gate(world),
        now,
        &mut orders,
    ) {
        crew.safety.release();
        world.doing = Some("Reviving");
        return send(orders, world, profile, now);
    }
    crew.shop.tick(&world.shop, now);
    crew.repair.tick(world, now, &mut orders);
    crew.auto_cpu.tick(world, profile, now, &mut orders);
    crew.pet.held = (crew.pvp_defense.pet_gear())
        .or_else(|| crew.pvp_helper.pet_gear())
        .or_else(|| module.pet_gear());
    // Put away on a trip, unless the PvP Helper (ticking after travel) or
    // PvP Defense wants it out.
    crew.pet.out = crew.pvp_helper.take_engaged() || crew.pvp_defense.pet_out();
    crew.pet.away = module.pet_away(world) || (crew.travel.take_travelling() && !crew.pet.out);
    crew.pet.enabled = module.pet_enabled(world);
    // Its own NPC to locate, else the master's (a follower's).
    let own = module.pet_locate(world, profile);
    let for_master = (own.is_none())
        .then(|| crew.fleet_locator.pick(world, profile, now))
        .flatten();
    crew.pet.locate = own.or(for_master);
    crew.pet.tick(world, profile, now, &mut orders);
    crew.fleet_locator.tell(world, &mut crew.notes);
    super::behaviours::fleet_locator::post_wanted(module.wanted_npcs(world), &mut crew.notes);
    crew.group.manage(world, profile, now, &mut orders);
    crew.calendar.tick(world, profile, now, &mut orders);
    crew.lab.tick(world, profile, now, &mut orders);
    world.lab_busy = crew.lab.busy(profile, now);
    crew.trinity.tick(world, profile, now, &mut orders);
    crew.nova.tick(world, profile, now, &mut orders);
    crew.dispatch.tick(world, profile, now, &mut orders);
    crew.gate_dispatch.tick(world, profile, now, &mut orders);
    let given_up = module.trek_given_up();
    (crew.trek).tick(world, profile, given_up, rotation.wall, now, &mut orders);
    crew.auction.tick(world, profile, now, &mut orders);
    crew.assembly
        .tick(world, profile, now, local_time(rotation.local), &mut orders);
    crew.upgrade.tick(world, profile, now, &mut orders);
    (crew.tasks).tick(world, profile, &mut crew.shop, now, &mut orders);
    let reach = Reach {
        loadout: &mut crew.loadout,
        ask: &mut crew.ask,
        jumping: crew.travel.jumping(),
        profile: profile_name,
        shop: &mut crew.shop,
    };
    crew.custom_events
        .tick(world, profile, now, &mut orders, reach);
    // The account's view of its gate, ahead of the module's day being read below, whatever runs.
    module.gate_floor(rotation);
    // In a galaxy gate the module has the ship: it repairs and leaves by itself.
    let in_gate = module.in_gate(world);
    // On the Galaxy Gate's spin ship: it only spins where it is and switches back; nothing else
    // flies it anywhere (no safety, travel, module trip, nor anything beside).
    let spin_ship = profile.module == ModuleKind::GalaxyGate
        && super::modules::spin_ship::on_spin_ship(world, &profile.galaxy_gate);
    // The module keeps the safety off now: nothing it was escaping counts.
    let safety = !in_gate && module.safety(world);
    if !in_gate && !safety {
        crew.safety.release();
    }
    let target = match profile.module {
        ModuleKind::Palladium => palladium::travel_target(world, profile, now),
        _ => module.travel(world, profile, atlas, now),
    };
    let target = if in_gate {
        target
    } else {
        (crew.shared_danger).steer(world, profile, target)
    };
    world.detail = None;
    // As Auto Loadout's last tick left it (this one's comes below, if nothing comes first).
    world.loadout_waiting = crew.auto_loadout.waiting().map(str::to_owned);
    let captcha = crew.captcha.tick(world, profile, now, &mut orders);
    // Selling ores, the safety flees enemies only; with the hull under the repair level it
    // repairs first (a ship revived with 1,000 HP flew off to sell and died, over and over).
    let hull_low = world.hero_hull() < crate::api::fraction(profile.safety.repair_hp_below_percent);
    if crew.ore_seller.selling() && !hull_low {
        crew.safety.skip_hp_repair(now);
    }
    // Docked and not fired at, Auto Loadout goes before the safety and the Ore Seller: it doesn't
    // move a docked ship, and a repair bot it fits may be what the repair waits for.
    let fit_first = world.equip_ready && !world.under_fire() && !in_gate;
    // Safety first, then the working map, then the job; each in its ship config and formation:
    // fleeing and travelling in the run config, roaming and collecting in the roam config,
    // repairing in the repair config.
    // A captcha first: nothing else flies or fires meanwhile.
    // The PvP Helper as the module: its idle part runs too.
    let idle_module = profile.module == ModuleKind::PvpHelper;
    let mode = if captcha {
        world.doing = Some("Captcha");
        crew.safety.yield_to_captcha(world);
        None
    } else if crew.manual.jump(world, now, &mut orders) {
        // In the module's place: nothing else flies meanwhile.
        world.doing = Some("Jumping");
        crew.safety.release();
        None
    } else if spin_ship {
        world.doing = Some(profile.module.name());
        crew.safety.release();
        module.tick(world, profile, now, &mut orders);
        world.detail = module.status(profile);
        // Still, whatever the module asked.
        orders.move_to = None;
        if let Some(hero) = &world.hero {
            orders.stop = hero.motion.moving(now);
        }
        None
    } else if crew
        .anti_push
        .tick(world, profile, now, &mut orders, &mut crew.ask)
    {
        world.doing = Some("Anti-push: fleeing");
        Some(profile.configs.run)
    } else if crew.pvp_defense.tick(world, profile, now, &mut orders) {
        // An enemy player fights the hero: fought back (or fled) in the module's place.
        world.doing = Some(crew.pvp_defense.doing());
        crew.safety.release();
        orders.mode.take()
    } else if fit_first
        && !(crew.auto_loadout).tick(
            &mut crew.travel,
            &mut crew.gate_exit,
            world,
            profile,
            profile_name,
            loadout,
            atlas,
            now,
            &mut orders,
        )
    {
        world.doing = Some("Auto Loadout");
        Some(profile.configs.run)
    } else if safety && !crew.safety.tick(world, profile, now, &mut orders) {
        world.doing = Some(match crew.safety.escaping() {
            Escaping::Enemy | Escaping::Sight => "Fleeing",
            _ => "Repairing",
        });
        // Through a portal and back again.
        if let Some(map) = crew.safety.returning() {
            if crew.shared_danger.keeps_off(profile, map) {
                crew.safety.stay_here("Shared danger: keeping off");
            } else {
                world.detail = Some(format!("Returning to {}", super::world::map_name(map)));
                (crew.travel).tick_to(Some(map), world, profile, atlas, now, &mut orders);
                if crew.travel.out_of_reach() == Some(map) {
                    crew.safety.stay_here("Could not route back to");
                }
            }
        }
        crew.safety.mode(profile)
    } else if !in_gate
        && !(crew.ore_seller).tick(&mut crew.travel, world, profile, atlas, now, &mut orders)
    {
        // Off to sell ores, in the run config as travelling.
        world.doing = Some("Ore Seller");
        Some(profile.configs.run)
    } else if Manual::dock(&mut crew.travel, world, profile, atlas, now, &mut orders) {
        // Asked for by hand to change the fit: Auto Loadout waits meanwhile.
        world.doing = Some("Docking");
        Some(profile.configs.run)
    } else if !fit_first
        && !(crew.auto_loadout).tick(
            &mut crew.travel,
            &mut crew.gate_exit,
            world,
            profile,
            profile_name,
            loadout,
            atlas,
            now,
            &mut orders,
        )
    {
        world.doing = Some("Auto Loadout");
        Some(profile.configs.run)
    } else if !in_gate
        && !(crew.dock_switch).tick(&mut crew.travel, world, profile, atlas, now, &mut orders)
    {
        world.doing = Some("Dock & switch");
        Some(profile.configs.run)
    } else if !in_gate
        && !(crew.quest_giver).tick(&mut crew.travel, world, profile, atlas, now, &mut orders)
    {
        world.doing = Some("Quest giver");
        world.detail = crew.quest_giver.status();
        Some(profile.configs.run)
    } else if !(crew.urgent).tick(
        &mut crew.travel,
        &mut crew.gate_exit,
        world,
        profile,
        atlas,
        now,
        crew.rotation.urgent_refusal(),
        &mut orders,
    ) {
        world.doing = Some("Urgent quest");
        if let Some(ore) = orders.sell_for_quest.take() {
            crew.ore_seller.sell_for_quest(world, ore, now);
        }
        Some(orders.mode.take().unwrap_or(profile.configs.roam))
    } else if !(crew.travel).tick_to(target, world, profile, atlas, now, &mut orders) {
        world.doing = Some("Travelling");
        if idle_module && let Some(map) = target {
            world.detail = Some(format!("Travelling to {}", super::world::map_name(map)));
        }
        // A jump CPU's countdown is cancelled by firing: nothing on the way meanwhile.
        if crew.travel.jumping() {
            Some(profile.configs.run)
        } else {
            let mut mode = if module.on_the_way(world, profile, now, &mut orders) {
                world.detail = module.status(profile);
                orders.mode.take()
            } else {
                None
            };
            // The PvP Helper ticks after the module, the trip too; its fight mode only, not its
            // idle one, over the trip's config.
            if (crew.pvp_helper).tick(world, profile, idle_module, false, now, &mut orders) {
                mode = orders.mode.take().or(mode);
                world.detail = crew.pvp_helper.status(world);
            }
            orders.mode = None;
            let mode = mode.unwrap_or(profile.configs.run);
            // Crowd avoidance and Avoid NPCs under any module that isn't temporary: the travel
            // to the working map too.
            Some(move_away(
                crew,
                world,
                profile,
                mode,
                in_gate,
                now,
                &mut orders,
            ))
        }
    } else {
        world.doing = Some(profile.module.name());
        module.gate_exit(&crew.gate_exit);
        module.tick(world, profile, now, &mut orders);
        crew.group.hold(std::mem::take(&mut orders.invite_holds));
        if let Some(until) = orders.group_pause.take() {
            crew.group.pause(until);
        }
        world.detail = module.status(profile);
        // Enemy players fought beside the module (PvP Helper), after it as a behaviour.
        crew.pvp_helper
            .tick(world, profile, idle_module, false, now, &mut orders);
        if idle_module {
            world.detail = Some(crew.pvp_helper.module_status(world, profile));
        } else if let Some(status) = crew.pvp_helper.status(world) {
            world.detail = Some(status);
        }
        if let Some(map) = crew.travel.out_of_reach() {
            let why = format!(
                "No way to {} known (or the level's too low)",
                super::world::map_name(map)
            );
            world.detail = Some(match world.detail.take() {
                Some(status) => format!("{why} · {status}"),
                None => why,
            });
        }
        if std::mem::take(&mut orders.visit_quest_giver) {
            crew.quest_giver.visit(now, false);
            crew.quest_giver.on_map(orders.quest_giver_map.take());
            crew.quest_giver.to_take(orders.quest_giver_for.take());
        }
        if let Some(ore) = orders.sell_for_quest.take() {
            crew.ore_seller.sell_for_quest(world, ore, now);
        }
        let mode = orders.mode.take().unwrap_or(profile.configs.roam);
        // Crowd avoidance moves the hero on from the module's move, in a galaxy gate too; Avoid
        // NPCs outside one.
        Some(move_away(
            crew,
            world,
            profile,
            mode,
            in_gate,
            now,
            &mut orders,
        ))
    };
    // A flight asked for by hand goes on where the bot asks for no other move.
    if !captcha {
        Manual::follow(world, now, &mut orders);
    }
    if let Some(mode) = mode {
        crew.loadout.set(world, mode, now, &mut orders);
    }
    // After the module: what it pressed this tick isn't pressed again.
    // Deep Space Echoes keeps Orcus' assimilate to itself inside its gate.
    let orcus_held = profile.module == ModuleKind::DeepSpaceEchoes && in_gate;
    let abilities = &profile.behaviours.abilities;
    (crew.abilities).tick(world, abilities, orcus_held, now, &mut orders);
    let repairing = crew.safety.repairing(world, profile);
    // The module's hold, for the scheduler too.
    world.holds_switch = module.holds_switch(world, profile, now);
    let holds = rotation::Holds {
        temporal: temporal(world.doing),
        switch: world.holds_switch.clone(),
        repairing,
    };
    let events = RotationHold {
        quiet: rotation.owns_events(),
        boss: rotation.wants_boss(),
    };
    (crew.event_config).tick(
        world,
        profile,
        now,
        repairing,
        events,
        &mut orders,
        &mut crew.ask,
    );
    crew.rotation.tick(
        rotation,
        world,
        (profile_name, profile.module),
        module.daily(world).as_ref(),
        &crew.urgent.wants,
        holds,
        now,
        || rotation::Clock::of(rotation.local),
        &mut crew.gate_exit,
        &mut crew.ask,
    );
    if crew.rotation.take_sale_ask() {
        orders.gg.get_or_insert(GgOrder::Info);
    }
    if let Some(ship) = crew.rotation.take_activate() {
        orders.equip.push(EquipOrder::Activate(ship));
    }
    crew.human.tick(world, profile, now, &mut orders);
    if let Some(recovery) = orders.recover.take() {
        crew.ask.push(FleetAsk::Recover(recovery));
    }
    if let Some((hangar, safety)) = orders.hangar.take() {
        crew.ask.push(if safety {
            FleetAsk::Hangar(hangar)
        } else {
            FleetAsk::HangarHere(hangar)
        });
    }
    crew.ask.append(&mut orders.ask);
    if let Some(recovery) = (crew.stuck).tick(world, profile, &orders, &mut crew.gate_exit, now) {
        crew.ask.push(FleetAsk::Recover(recovery));
    }
    for (tab, since) in std::mem::take(&mut orders.shop_fresh) {
        (crew.shop).refresh_since(&tab, since, &world.shop, now, &mut orders);
    }
    if let Some(loot) = orders.buy.take()
        && let Err(why) = crew.shop.buy(&loot, &world.shop, now, &mut orders)
    {
        tracing::debug!("shop: {loot} not bought yet: {why}");
    }
    send(orders, world, profile, now)
}

/// The group automation, whatever the bot does, dead or stopped too: it goes with the session,
/// ticked while the map is up.
fn group_tick(crew: &mut Crew, world: &mut World, profile: &Profile, now: Ms, orders: &mut Orders) {
    crew.group.keep(world, now, orders);
    crew.group.tick(world, profile, now, orders);
    if let Some(recovery) = orders.recover.take() {
        crew.ask.push(FleetAsk::Recover(recovery));
    }
}

/// Out of the radiation, else Avoid NPCs (not in a galaxy gate), else crowd avoidance, after the
/// module (or its trip): its move over the module's, a crowd fled in the run config if so set;
/// the config the ship flies in.
fn move_away(
    crew: &mut Crew,
    world: &mut World,
    profile: &Profile,
    mode: ShipMode,
    in_gate: bool,
    now: Ms,
    orders: &mut Orders,
) -> ShipMode {
    if crew.radiation.tick(world, now, orders) {
        world.doing = Some("Leaving radiation");
        return mode;
    }
    if !in_gate && crew.avoid_npcs.tick(world, profile, now, orders) {
        world.doing = Some("Avoiding an NPC");
        return mode;
    }
    if !crew.crowd.tick(world, profile, now, orders) {
        return mode;
    }
    world.doing = Some("Avoiding a crowd");
    if profile.behaviours.crowd.run_config {
        profile.configs.run
    } else {
        mode
    }
}

/// What had the ship in the module's place this tick, if it's a temporary one (not the travel):
/// Auto Rotation switches nothing then.
fn temporal(doing: Option<&'static str>) -> Option<&'static str> {
    match doing? {
        "Anti-push: fleeing" => Some("Anti-push"),
        doing @ ("Captcha" | "Jumping" | "PvP Defense" | "Ore Seller" | "Auto Loadout"
        | "Docking" | "Urgent quest") => Some(doing),
        _ => None,
    }
}

/// One tick while logging out: the safety first, as ever, then the logout (see [`Logout`]) in
/// the module's place. Also says whether the logout is overdue. Destroyed, there's no ship to
/// bring anywhere (seen live: it was flown to the base from the kill screen): overdue at once, so
/// the connection just ends.
pub fn logout_tick(
    crew: &mut Crew,
    logout: &mut Logout,
    world: &mut World,
    profile: &Profile,
    now: Ms,
) -> (Vec<Message>, bool) {
    world.doing = Some("Logging out");
    if world.death.is_some() {
        return (Vec::new(), true);
    }
    let mut orders = Orders::default();
    crew.repair.tick(world, now, &mut orders);
    // No travel here: through a portal, it logs out on that side.
    crew.safety.stay_here("Logging out, not back to");
    let escaping = !crew.safety.tick(world, profile, now, &mut orders);
    if escaping && let Some(mode) = crew.safety.mode(profile) {
        crew.loadout.set(world, mode, now, &mut orders);
    }
    let overdue = logout.tick(world, profile, escaping, now, &mut orders);
    crew.human.tick(world, profile, now, &mut orders);
    (send(orders, world, profile, now), overdue)
}

/// The Clan Credit Sender, whether the bot runs, is paused, stopped or destroyed (tasks tick
/// while the session is usable).
fn clan_credits(
    crew: &mut Crew,
    world: &mut World,
    profile: &Profile,
    (now, local): (Ms, chrono::NaiveDateTime),
    orders: &mut Orders,
) {
    (crew.tasks.clan_credits).tick(world, profile, now, local, orders);
}

/// One tick for a captcha outside the bot's own tick (logging out, stopped): `Some` while the
/// captcha has the ship.
pub fn captcha_tick(
    crew: &mut Crew,
    world: &mut World,
    profile: &Profile,
    now: Ms,
) -> Option<Vec<Message>> {
    let mut orders = Orders::default();
    if !crew.captcha.tick(world, profile, now, &mut orders) {
        return None;
    }
    world.doing = Some("Captcha");
    Some(send(orders, world, profile, now))
}

/// One tick while paused, with Custom Events' "Keep firing while paused": its rules alone, for
/// manual play.
pub fn paused_tick(
    crew: &mut Crew,
    world: &mut World,
    (profile, profile_name): (&Profile, &str),
    now: Ms,
) -> Vec<Message> {
    let mut orders = Orders::default();
    let reach = Reach {
        loadout: &mut crew.loadout,
        ask: &mut crew.ask,
        jumping: false,
        profile: profile_name,
        shop: &mut crew.shop,
    };
    crew.custom_events
        .tick(world, profile, now, &mut orders, reach);
    send(orders, world, profile, now)
}

/// One tick with the bot stopped: only what was asked for by hand (a jump, a flight, a stay at
/// the dock).
pub fn manual_tick(
    crew: &mut Crew,
    world: &mut World,
    profile: &Profile,
    atlas: &Atlas,
    (now, local): (Ms, chrono::NaiveDateTime),
) -> Vec<Message> {
    let mut orders = Orders::default();
    group_tick(crew, world, profile, now, &mut orders);
    // The Auto Range Detector listens to hits whether the bot runs or not.
    (crew.auto_range).tick(world, profile.behaviours.auto_range, now);
    clan_credits(crew, world, profile, (now, local), &mut orders);
    if crew.manual.jump(world, now, &mut orders) {
        world.doing = Some("Jumping");
    } else if Manual::fly(world, now, &mut orders) {
        world.doing = Some("Moving");
    } else if Manual::dock(&mut crew.travel, world, profile, atlas, now, &mut orders) {
        world.doing = Some("Docking");
    } else if matches!(world.doing, Some("Jumping" | "Moving" | "Docking")) {
        world.doing = None;
    }
    send(orders, world, profile, now)
}

/// One tick while the bot is paused, for the PvP Helper's Attack while the bot is paused:
/// the safety first, as its tick has, then the helper, zone-bound.
pub fn pvp_helper_paused_tick(
    crew: &mut Crew,
    world: &mut World,
    profile: &Profile,
    now: Ms,
) -> Vec<Message> {
    let mut orders = Orders::default();
    crew.pet.held = crew.pvp_helper.pet_gear();
    crew.pet.out = crew.pvp_helper.take_engaged();
    crew.pet.tick(world, profile, now, &mut orders);
    // Zone-bound, no travel: through a portal, it stays on that side.
    crew.safety.stay_here("Paused, not back to");
    let mode = if !crew.safety.tick(world, profile, now, &mut orders) {
        crew.safety.mode(profile)
    } else if matches!(world.by_hand, Some(super::manual::ByHand::Jump(_))) {
        // A jump asked for by hand has the ship, a temporary module.
        None
    } else {
        (crew.pvp_helper).tick(world, profile, true, true, now, &mut orders);
        world.doing = Some("PvP Helper");
        world.detail = Some(crew.pvp_helper.describe(world));
        orders.mode.take()
    };
    if let Some(mode) = mode {
        crew.loadout.set(world, mode, now, &mut orders);
    }
    crew.human.tick(world, profile, now, &mut orders);
    send(orders, world, profile, now)
}

/// Ticks `module` alone once and gives back the messages its orders come to.
pub fn step(
    module: &mut dyn Module,
    world: &mut World,
    profile: &Profile,
    now: Ms,
) -> Vec<Message> {
    let mut orders = Orders::default();
    module.tick(world, profile, now, &mut orders);
    send(orders, world, profile, now)
}

/// The messages `orders` come to. A move goes around obstacles, waypoint by waypoint (see
/// [`pathfinder::steer`]), through the world's flight plan (which the map shows); one to about
/// where the hero already flies, or to about where it is, isn't sent. The connection sends at
/// most one move every 200 ms, as the client does.
pub fn send(orders: Orders, world: &mut World, profile: &Profile, now: Ms) -> Vec<Message> {
    let mut sent = Vec::new();
    // The logout window: cancelled, then closed; opened, then its
    // logout button (see `connection::logout_request`).
    if orders.cancel_logout {
        sent.push(Message::LogoutCancelRequest(LogoutCancelRequest {}));
        sent.push(logout_window(false));
    }
    // A move to where the hero is stops it.
    if orders.stop
        && let Some(here) = world.hero_at(now)
    {
        world.route = None;
        sent.extend(
            world
                .move_hero(here.0, here.1, now)
                .map(Message::MoveRequest),
        );
    }
    if orders.logout {
        sent.push(logout_window(true));
        sent.push(logout_request());
    }
    // The kill screen's answer, with the login the client sends along; the connection fills in
    // the session, and who it is when joined dead with no hero yet.
    if let Some(kind) = orders.revive {
        let hero = world.hero.as_ref();
        sent.push(Message::KillScreenRepairRequest(KillScreenRepairRequest {
            selection: Some(Box::new(KillScreenOptionTypeModule {
                repairTypeValue: kind,
            })),
            requestModule: Some(Box::new(LoginRequest {
                userID: hero.map_or(0, |h| h.user_id),
                factionID: hero.map_or(0, |h| i16::try_from(h.faction).unwrap_or(0)),
                ..Default::default()
            })),
        }));
    }
    if let Some(dock) = orders.instant_repair {
        sent.push(requests::asset(dock));
        sent.push(Message::InstantRepairRequest(InstantRepairRequest {
            repairAssetId: dock,
        }));
    }
    if orders.stop_firing && world.attacking.is_some() {
        sent.push(Message::AttackAbortLaserRequest(AttackAbortLaserRequest {}));
    }
    sent.extend(orders.dispatch.into_iter().flat_map(dispatch_messages));
    sent.extend(orders.windows.into_iter().flat_map(window_shown));
    sent.extend(orders.assembly.into_iter().map(assembly_message));
    for order in &orders.shop {
        if let ShopOrder::Buy { loot, .. } = order {
            // A refusal comes without the item's id: it's this one's.
            world.shop.asked = Some(loot.clone());
        }
    }
    sent.extend(orders.shop.into_iter().map(ShopOrder::message));
    sent.extend(orders.equip.into_iter().map(equip_message));
    if let Some(giver) = orders.quest_giver {
        sent.push(requests::asset(giver));
        sent.push(Message::QuestGiverApproachedRequest(
            orbiter_protocol::QuestGiverApproachedRequest {
                questGiverId: giver,
            },
        ));
    }
    sent.extend(orders.requests);
    sent.extend(orders.auction.into_iter().map(auction_message));
    sent.extend(orders.gg.map(gg_message));
    sent.extend(orders.gate_dispatch.into_iter().map(gate_message));
    sent.extend(orders.nova.map(nova_message));
    sent.extend(orders.trinity.into_iter().map(trinity_message));
    sent.extend(orders.voyagers.map(voyagers_message));
    sent.extend(orders.fiesta.into_iter().map(fiesta_message));
    sent.extend(orders.expedition.into_iter().map(ExpeditionOrder::message));
    sent.extend(orders.clan.into_iter().map(clan_message));
    for order in orders.skylab {
        if let SkylabOrder::Transport { .. } = order
            && let Some(why) = super::tasks::skylab::no_transport(world, profile, now)
        {
            tracing::warn!("skylab: transport not sent: {why}");
            world.skylab.transport_held = Some(now);
            continue;
        }
        sent.extend(skylab_messages(order, &mut world.skylab, now));
    }
    if let Some(order) = orders.lab {
        sent.extend(lab_messages(order));
    }
    sent.extend(orders.group.into_iter().map(group_message));
    // At a refinery: the trade opened, an ore's whole stack sold.
    if let Some(refinery) = orders.trade {
        sent.push(requests::asset(refinery));
        sent.push(Message::TradeRequest(TradeRequest {}));
    }
    if let Some((ore, count)) = orders.sell_ore
        && let Ok(ore) = OreType::from_i16(i16::try_from(ore).unwrap_or(-1))
    {
        sent.push(Message::TradeSellOreRequest(TradeSellOreRequest {
            toSell: Some(Box::new(OreCountModule {
                oreType: Some(Box::new(OreTypeModule { typeValue: ore })),
                count,
            })),
        }));
    }
    // The config switch; the connection adds the session.
    if let Some(config) = orders.config
        && let Some(hero) = &world.hero
    {
        sent.push(Message::LegacyModule(LegacyModule {
            message: format!("S|CFG|{config}|{}|", hero.user_id),
        }));
    }
    for item in orders.use_buttons {
        sent.push(requests::button(item));
    }
    for message in orders.legacy {
        sent.push(Message::LegacyModule(LegacyModule { message }));
    }
    // From the item bar: a one-shot item is activated,
    // a switch selected.
    for item in orders.use_items {
        let one_shot = world.menu.get(&item).is_some_and(|i| i.one_shot);
        sent.push(Message::MenuActionRequest(MenuActionRequest {
            menuItemId: item,
            actionType: if one_shot {
                MenuActionRequestActionType::ACTIVATE
            } else {
                MenuActionRequestActionType::SELECT
            },
            sourceType: SourceType::ITEM_BAR,
        }));
    }
    // The client's jump key (`KeyBoardExecuteEvent.JumpGate`): an empty request; the server
    // takes the gate the ship is at. Never while the server has the gate cooling down
    // (`World::jump_blocked_until`), whichever part of the bot asks.
    if orders.jump && now >= world.jump_blocked_until {
        sent.push(Message::JumpRequest(JumpRequest {}));
    }
    if let Some(entity) = (orders.forget_retries).and_then(|hash| world.entities.get_mut(&hash)) {
        entity.retries = 0;
    }
    // An ore is harvested, a box collected.
    if let Some(hash) = orders.collect {
        let ore = world.entities.get(&hash).is_some_and(|e| e.kind == "ore");
        if ore {
            world.note_collect(&hash, now);
            sent.push(Message::HarvestRequest(HarvestRequest { itemHash: hash }));
        } else if let Some(request) = collect_request(world, &hash, now) {
            world.note_collect(&hash, now);
            sent.push(Message::CollectBoxRequest(request));
        }
    }
    if let Some(to) = orders.out_of_map
        && world
            .hero
            .as_ref()
            .is_some_and(|h| distance(h.motion.to, to) > SAME_TARGET)
    {
        sent.extend(
            world
                .move_hero_out(to.0, to.1, now)
                .map(Message::MoveRequest),
        );
    }
    if let Some(to) = orders
        .move_to
        .filter(|_| orders.out_of_map.is_none())
        .and_then(|to| pathfinder::steer(world, profile, to, now))
        && let Some(hero) = &world.hero
    {
        let near = |(x, y): (i32, i32), limit: f64| distance((x, y), to) <= limit;
        let flying = hero.motion.moving(now);
        if !((flying && near(hero.motion.to, SAME_TARGET)) || near(hero.motion.at(now), HERE)) {
            sent.extend(world.move_hero(to.0, to.1, now).map(Message::MoveRequest));
        }
    }
    // Lock, then fire, as the Unity client: the lock's radius is its
    // ship's, the laser request's y 0 and its x never a multiple of 3.
    if let Some(lock) = orders.select {
        sent.push(Message::ShipSelectRequest(ShipSelectRequest {
            targetId: lock.target,
            targetX: lock.target_x,
            targetY: lock.target_y,
            posX: lock.pos_x,
            posY: lock.pos_y,
            clickX: lock.click_x,
            clickY: lock.click_y,
            radius: 60,
        }));
    }
    // The server doesn't confirm a gear it switches to; a gear asked for is on until a
    // `PetGearSelectCommand` says otherwise, not asked for again and again.
    for order in &orders.pet {
        match *order {
            PetOrder::Gear(id) => world.pet.gear = Some(id),
            PetOrder::Locate(_) => world.pet.gear = Some(gear::ENEMY_LOCATOR),
            _ => {}
        }
    }
    sent.extend(orders.pet.into_iter().map(pet_message));
    for item in orders.activate_items {
        sent.push(Message::MenuActionRequest(MenuActionRequest {
            menuItemId: item,
            actionType: MenuActionRequestActionType::ACTIVATE,
            sourceType: SourceType::ITEM_BAR,
        }));
    }
    // A rocket as the Unity client fires it: y negated, and the sum never a multiple of 3.
    if let Some(rocket) = orders.rocket {
        let y = -rocket.y;
        let y = if (rocket.x + y) % 3 == 0 { y + 1 } else { y };
        sent.push(Message::AttackRocketRequest(AttackRocketRequest {
            targetId: rocket.target,
            targetX: rocket.x,
            targetY: y,
        }));
    }
    sent.extend(orders.cbs.iter().map(|o| o.message()));
    if let Some(fire) = orders.fire {
        let x = if fire.x % 3 == 0 { fire.x + 1 } else { fire.x };
        sent.push(Message::AttackLaserRequest(AttackLaserRequest {
            targetId: fire.target,
            targetX: x,
            targetY: 0,
        }));
    }
    sent
}

/// The messages a dispatch order comes to; the retrievers' list again after an instant one.
fn dispatch_messages(order: DispatchOrder) -> Vec<Message> {
    let list = || {
        Message::DispatchGetRetrieverListRequest(DispatchGetRetrieverListRequest {
            statusType: DispatchGetRetrieverListCommandStatusType::IN_PROGRESS,
        })
    };
    match order {
        DispatchOrder::List => vec![list()],
        DispatchOrder::Hire(id) => vec![Message::DispatchSendRetrieverRequest(
            DispatchSendRetrieverRequest {
                dispatchId: i32::from(id),
            },
        )],
        DispatchOrder::Collect(slot) => vec![Message::DispatchCollectRetrieverRequest(
            DispatchCollectRetrieverRequest { slotId: slot },
        )],
        DispatchOrder::Instant(slot) => vec![
            Message::DispatchInstantCompleteRequest(DispatchInstantCompleteRequest {
                slotId: slot,
            }),
            list(),
        ],
    }
}

/// A window shown as on a Unity server: its frame shown, then its button pressed.
fn window_shown(window: &str) -> [Message; 2] {
    [
        Message::UIWindowUpdateRequest(UIWindowUpdateRequest {
            itemId: window.into(),
            height: 200,
            width: 200,
            posX: 0,
            posY: 0,
            maximized: true,
        }),
        requests::button(window),
    ]
}

/// The message an assembly order comes to.
fn assembly_message(order: AssemblyOrder) -> Message {
    match order {
        AssemblyOrder::Open => Message::SynthesisInventoryRequest(SynthesisInventoryRequest {}),
        AssemblyOrder::Build { recipe, amount } => {
            Message::AssemblyBuildRequest(AssemblyBuildRequest {
                recipeLootId: recipe,
                amount,
                targetItemId: 0,
            })
        }
        AssemblyOrder::Collect(recipe) => Message::AssemblyCollectRequest(AssemblyCollectRequest {
            targetItemId: 0,
            recipeLootId: recipe,
        }),
        // The amount of an upgrade is the item's upgrade level after it (a new item is 0), not
        // how many levels it goes up: the server refuses one below the item's level.
        AssemblyOrder::Upgrade { recipe, item, to } => {
            Message::AssemblyBuildRequest(AssemblyBuildRequest {
                recipeLootId: recipe,
                amount: i64::from(to - 1),
                targetItemId: item,
            })
        }
        AssemblyOrder::CollectUpgrades(keys) => {
            Message::AssemblyCollectAllRequest(AssemblyCollectAllRequest {
                allRequests: (keys.into_iter())
                    .map(|(recipe, item)| {
                        Some(Box::new(AssemblyCollectRequest {
                            targetItemId: item,
                            recipeLootId: recipe,
                        }))
                    })
                    .collect(),
            })
        }
    }
}

/// The message a hangar order comes to.
fn equip_message(order: EquipOrder) -> Message {
    use super::behaviours::auto_loadout::Move;
    tracing::debug!("equip order: {order:?}");
    match order {
        EquipOrder::List => Message::HangarListRequest(HangarListRequest {}),
        EquipOrder::Fetch(ship) => {
            Message::HangarShipEquipmentRequest(HangarShipEquipmentRequest { shipId: ship })
        }
        EquipOrder::Move(Move {
            config,
            hangar,
            on,
            drone,
            row,
            equip,
            items,
        }) => Message::HangarShipMoveItemsRequest(HangarShipMoveItemsRequest {
            slotSet: row.into(),
            droneId: drone,
            source: if equip { "inventory" } else { on }.into(),
            hangarId: hangar as i32,
            destination: if equip { on } else { "inventory" }.into(),
            items,
            index: 0,
            configId: config,
        }),
        EquipOrder::Clear { config, ship } => {
            Message::HangarShipClearConfigRequest(HangarShipClearConfigRequest {
                wipe: 0,
                configId: config,
                shipId: ship,
            })
        }
        EquipOrder::Load(ship) => {
            Message::HangarShipLoadConfigRequest(HangarShipLoadConfigRequest { shipId: ship })
        }
        EquipOrder::Save(ship) => {
            Message::HangarShipSaveConfigRequest(HangarShipSaveConfigRequest { shipId: ship })
        }
        EquipOrder::Activate(ship) => {
            Message::HangarShipActivateShipRequest(HangarShipActivateShipRequest { shipId: ship })
        }
        EquipOrder::RepairModule(item) => Message::HangarShipRepairModuleRequest(
            orbiter_protocol::HangarShipRepairModuleRequest { itemId: item },
        ),
        EquipOrder::CpuAmmo { item, ammo } => Message::HangarShipAutoBuyCpuAmmoRequest(
            orbiter_protocol::HangarShipAutoBuyCpuAmmoRequest {
                itemId: item,
                ammoLootId: ammo,
            },
        ),
        EquipOrder::SellDrone(drone) => {
            Message::HangarShipSellDroneRequest(orbiter_protocol::HangarShipSellDroneRequest {
                droneId: drone.into(),
            })
        }
    }
}

/// The message an auction order comes to.
fn auction_message(order: AuctionOrder) -> Message {
    match order {
        AuctionOrder::List => Message::AuctionListRequest(AuctionListRequest {
            auctionType: String::new(),
        }),
        AuctionOrder::Bid { loot, kind, price } => Message::AuctionBidRequest(AuctionBidRequest {
            lootId: loot,
            price,
            r#type: kind,
        }),
    }
}

/// The message a gate dispatch order comes to.
fn gate_message(order: GateOrder) -> Message {
    match order {
        GateOrder::List => Message::DispatchGetGateListRequest(DispatchGetGateListRequest {}),
        GateOrder::Send(id) => {
            Message::DispatchSendGateRequest(DispatchSendGateRequest { gateId: id })
        }
        GateOrder::Collect(id) => {
            Message::DispatchCollectGateRewardRequest(DispatchCollectGateRewardRequest {
                gateId: id,
            })
        }
    }
}

/// The message a Trinity Trials order comes to.
fn trinity_message(order: TrinityOrder) -> Message {
    match order {
        TrinityOrder::Info(kind) => {
            Message::TrinityTrialsUIRequest(TrinityTrialsUIRequest { optionalType: kind })
        }
        TrinityOrder::Upgrade { cost, amount } => {
            Message::TrinityTrialsDropLevelOptionalRequest(TrinityTrialsDropLevelOptionalRequest {
                costLootId: cost,
                costLootAmount: amount,
            })
        }
        TrinityOrder::Claim { vip } => {
            Message::TrinityTrialsClaimPassRewardRequest(TrinityTrialsClaimPassRewardRequest {
                isVip: vip,
                rewardLevel: 0,
            })
        }
        TrinityOrder::Enter {
            attribute,
            difficulty,
        } => Message::TrinityTrialsGateEnterRequest(TrinityTrialsGateEnterRequest {
            attributeType: attribute,
            difficulty,
        }),
    }
}

/// The message a P.E.T. order comes to, as the client's P.E.T. window asks. A launch says
/// launch, not toggle: a toggle sent while the server already has it out (the last launch not
/// shown yet) would call it back in.
fn pet_message(order: PetOrder) -> Message {
    match order {
        PetOrder::Gear(gear) => Message::PetGearActivationRequest(PetGearActivationRequest {
            gearTypeToActivate: PetGearType::from_i16(gear)
                .ok()
                .map(|gear| Box::new(PetGearTypeModule { typeValue: gear })),
            optParam: 0,
        }),
        PetOrder::Locate(npc) => Message::PetGearActivationRequest(PetGearActivationRequest {
            gearTypeToActivate: Some(Box::new(PetGearTypeModule {
                typeValue: PetGearType::ENEMY_LOCATOR,
            })),
            optParam: npc,
        }),
        other => Message::PetRequest(PetRequest {
            petRequestType: match other {
                PetOrder::Launch => PetRequestType::LAUNCH,
                PetOrder::PutAway => PetRequestType::DEACTIVATE,
                PetOrder::Repair => PetRequestType::REPAIR_DESTROYED_PET,
                _ => PetRequestType::HOTKEY_BUY_FUEL,
            },
        }),
    }
}

/// The message a galaxy gate builder order comes to.
fn gg_message(order: GgOrder) -> Message {
    match order {
        GgOrder::Info => Message::GalaxyGateBuilderInfoRequest(GalaxyGateBuilderInfoRequest {}),
        GgOrder::Spin {
            gate,
            amount,
            multiplier,
        } => Message::GalaxyGateBuilderMultiEnergyRequest(GalaxyGateBuilderMultiEnergyRequest {
            gateId: gate,
            spinAmount: i8::try_from(amount).unwrap_or(1),
            useMultiplier: multiplier,
        }),
        GgOrder::Place(gate) => {
            Message::GalaxyGateBuilderSetupGateRequest(GalaxyGateBuilderSetupGateRequest {
                gateId: gate,
            })
        }
    }
}

/// The message a N.O.V.A. order comes to.
fn nova_message(order: NovaOrder) -> Message {
    let (command, id) = match order {
        NovaOrder::Roster => ("getRosterList", 0),
        NovaOrder::Toggle(id) => ("updateActiveCaptain", id),
    };
    Message::CaptainActionRequest(CaptainActionRequest {
        command: command.into(),
        captainId: id,
        perkId: 0,
        upgradeLevel: 0,
    })
}

/// The message a Voyager's Ascent order comes to.
fn voyagers_message(order: VoyagersOrder) -> Message {
    match order {
        VoyagersOrder::Info => Message::VoyagersUIRequest(VoyagersUIRequest {}),
        VoyagersOrder::Enter { level, free } => {
            Message::VoyagersGateEnterRequest(VoyagersGateEnterRequest {
                instanceLevel: level,
                isFree: free,
            })
        }
    }
}

/// The message a Fiesta Gate order comes to.
fn fiesta_message(order: FiestaOrder) -> Message {
    match order {
        FiestaOrder::Info => {
            Message::Birthday2025PointRewardRequest(Birthday2025PointRewardRequest {
                openWindow: true,
            })
        }
        // Level 0: every level reached.
        FiestaOrder::Claim => {
            Message::Birthday2025ClaimRequest(Birthday2025ClaimRequest { rewardLevel: 0 })
        }
        FiestaOrder::Open(portal) => requests::asset(portal),
        FiestaOrder::Enter(tier) => {
            Message::Birthday2025GateEnterRequest(Birthday2025GateEnterRequest {
                level: crate::game::world::FiestaWindow::wire_level(tier),
            })
        }
    }
}

/// The message a clan order comes to.
fn clan_message(order: ClanOrder) -> Message {
    match order {
        ClanOrder::Record => super::clan::record(),
        ClanOrder::Payout {
            user_id,
            amount,
            reason,
        } => super::clan::payout(user_id, amount, reason),
    }
}

/// The messages a Skylab order comes to, noted as asked at `now`: the Skylab window waits on
/// the answers.
fn skylab_messages(order: SkylabOrder, skylab: &mut Skylab, now: Ms) -> Vec<Message> {
    use orbiter_protocol::{SkylabPurchaseRobotRequest, SkylabViewModuleRequest};
    let view = |skylab: &mut Skylab, module: &str| {
        skylab.views_asked.insert(module.into(), now);
        Message::SkylabViewModuleRequest(SkylabViewModuleRequest {
            moduleName: module.into(),
        })
    };
    match order {
        SkylabOrder::Refresh => {
            skylab.main_asked = Some(now);
            vec![requests::skylab("", "", 0, 0)]
        }
        SkylabOrder::Upgrade(construction) => {
            skylab.upgrade_asked = Some((construction.into(), now));
            vec![requests::skylab(construction, "upgrade", 0, 0)]
        }
        SkylabOrder::View(module) => vec![view(skylab, module)],
        SkylabOrder::BuyRobot { construction, tier } => {
            skylab.robot_bought_for = Some(construction.into());
            vec![Message::SkylabPurchaseRobotRequest(
                SkylabPurchaseRobotRequest {
                    construction: construction.into(),
                    robotType: tier,
                },
            )]
        }
        // As the game's own Send: the transport module's page opened, then the transport from
        // it in the free mode (none named).
        SkylabOrder::Transport { promerium, seprom } => {
            let page = view(skylab, TRANSPORT_MODULE);
            skylab.transport_asked = Some(now);
            vec![
                page,
                requests::skylab(TRANSPORT_MODULE, "startTransport", promerium, seprom),
            ]
        }
    }
}

/// The messages a lab order comes to: the lab asked for, a slot topped up, or both.
fn lab_messages(order: LabOrder) -> Vec<Message> {
    let mut sent = Vec::new();
    match order {
        LabOrder::Ask => sent.push(Message::LabUpdateRequest(LabUpdateRequest {})),
        order @ (LabOrder::TopUp { slot, ore, units }
        | LabOrder::AskAndTopUp { slot, ore, units }) => {
            if matches!(order, LabOrder::AskAndTopUp { .. }) {
                sent.push(Message::LabUpdateRequest(LabUpdateRequest {}));
            }
            if let (Ok(item), Ok(ore)) = (
                LabItem::from_i16(i16::try_from(slot).unwrap_or(-1)),
                OreType::from_i16(i16::try_from(ore).unwrap_or(-1)),
            ) {
                sent.push(Message::LabUpdateItemRequest(LabUpdateItemRequest {
                    itemToUpdate: Some(Box::new(LabItemModule { itemValue: item })),
                    updateWith: Some(Box::new(OreCountModule {
                        oreType: Some(Box::new(OreTypeModule { typeValue: ore })),
                        count: units,
                    })),
                }));
            }
        }
    }
    sent
}

/// The hour and the day of the week (0 Monday) of `local`.
fn local_time(local: chrono::NaiveDateTime) -> (u32, usize) {
    use chrono::{Datelike, Timelike};
    (
        local.hour(),
        local.weekday().num_days_from_monday() as usize,
    )
}

/// The message a group order comes to.
pub fn group_message(order: GroupOrder) -> Message {
    match order {
        GroupOrder::ToggleBlock => {
            Message::GroupInvitationBlockToggleRequest(GroupInvitationBlockToggleRequest {})
        }
        GroupOrder::Open(open) => Message::InvitationModeRequest(InvitationModeRequest {
            mode: Some(Box::new(InvitationModeModule {
                mode: if open {
                    InvitationMode::FREE_FOR_ALL
                } else {
                    InvitationMode::BOSS_ONLY
                },
            })),
        }),
        GroupOrder::Accept(id) => {
            Message::InvitationAcceptRequest(InvitationAcceptRequest { inviterId: id })
        }
        GroupOrder::InviteName(name) => {
            Message::InvitationCreationRequest(InvitationCreationRequest { name })
        }
        GroupOrder::InviteId(id) => {
            Message::GroupInvitationRequest(GroupInvitationRequest { candidateId: id })
        }
        GroupOrder::Leave => Message::LeaveGroupRequest(LeaveGroupRequest {}),
        GroupOrder::Kick(id) => Message::KickMemberRequest(KickMemberRequest { memberId: id }),
        GroupOrder::Lead(id) => Message::ChangeLeaderRequest(ChangeLeaderRequest { memberId: id }),
        GroupOrder::Decline(id) => {
            Message::InvitationRejectRequest(InvitationRejectRequest { inviterId: id })
        }
    }
}

#[cfg(test)]
mod equip_message_tests {
    use super::*;

    #[test]
    fn a_buy_cpus_ammo_goes_as_the_hangars_auto_buy_request() {
        let order = EquipOrder::CpuAmmo {
            item: 42,
            ammo: "ammunition_laser_ucb-100".into(),
        };
        assert_eq!(
            equip_message(order),
            Message::HangarShipAutoBuyCpuAmmoRequest(
                orbiter_protocol::HangarShipAutoBuyCpuAmmoRequest {
                    itemId: 42,
                    ammoLootId: "ammunition_laser_ucb-100".into(),
                }
            )
        );
    }
}

#[cfg(test)]
mod assembly_message_tests {
    use super::*;

    #[test]
    fn an_upgrade_asks_for_the_level_after_it_not_the_levels_up() {
        // An L4 copy (upgrade level 3) to L5 asks for upgrade level 4.
        let order = AssemblyOrder::Upgrade {
            recipe: "upgrade_upgrade-class2".into(),
            item: 89,
            to: 5,
        };
        assert_eq!(
            assembly_message(order),
            Message::AssemblyBuildRequest(AssemblyBuildRequest {
                recipeLootId: "upgrade_upgrade-class2".into(),
                amount: 4,
                targetItemId: 89,
            })
        );
    }
}

#[cfg(test)]
mod pet_message_tests {
    use super::*;

    #[test]
    fn a_launch_asks_to_launch_not_to_toggle() {
        let request = |kind| {
            Message::PetRequest(PetRequest {
                petRequestType: kind,
            })
        };
        assert_eq!(
            pet_message(PetOrder::Launch),
            request(PetRequestType::LAUNCH)
        );
        assert_eq!(
            pet_message(PetOrder::PutAway),
            request(PetRequestType::DEACTIVATE)
        );
    }
}

#[cfg(test)]
mod logout_tests {
    use crate::game::testing::with_hero;
    use orbiter_protocol::*;

    use super::*;

    /// The hub is told apart from the module's tick: a death while logging out is told, by the
    /// account on its map.
    #[test]
    fn a_death_while_logging_out_is_reported() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            userName: "hero".into(),
            mapId: 15,
            hitPoints: 1000,
            hitMax: 1000,
            ..Default::default()
        });
        let mut hub = crate::game::hub::Hub::default();
        let at = ("a", "de2", 15);
        crate::game::testing::exchange(&mut hub, at, &mut world, Default::default(), 0);
        world.apply(
            &Message::KillScreenPostCommand(KillScreenPostCommand {
                killerName: "Pusher".into(),
                cause: Some(Box::new(DestructionTypeModule {
                    cause: DestructionCause::PLAYER,
                })),
                options: vec![Some(Box::new(KillScreenOptionModule {
                    repairType: Some(Box::new(KillScreenOptionTypeModule {
                        repairTypeValue: OptionType::BASIC_REPAIR,
                    })),
                    ..Default::default()
                }))],
                ..Default::default()
            }),
            1000,
        );
        let profile = Profile::default();
        let mut crew = Crew::new(1);
        let module = module(ModuleKind::default(), 1);
        hub_tick(&mut crew, module.as_ref(), &mut world, &profile, 1000);
        let mut logout = crate::game::behaviours::logout::Logout::new(false);
        logout_tick(&mut crew, &mut logout, &mut world, &profile, 1000);
        let notes = std::mem::take(&mut crew.notes);
        crate::game::testing::exchange(&mut hub, at, &mut world, notes, 1000);
        let told: Vec<_> = (world.hub.on_server())
            .events::<crate::game::behaviours::shared_danger::Killed>()
            .map(|e| (e.value.foe.name(), e.by.user_id, e.map))
            .collect();
        assert_eq!(told, [("Pusher", 7, Some(15))]);
    }

    #[test]
    fn logging_out_on_the_kill_screen_flies_nowhere_and_ends_at_once() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            x: 5000,
            y: 5000,
            speed: 300,
            hitPoints: 1000,
            hitMax: 1000,
            ..Default::default()
        });
        world.apply(
            &Message::AssetCreateCommand(AssetCreateCommand {
                assetId: 1,
                r#type: Some(Box::new(AssetTypeModule {
                    typeValue: AssetType::COMPANY_HQ_HOME,
                })),
                posX: 1000,
                posY: 1000,
                ..Default::default()
            }),
            0,
        );
        let (mut crew, profile) = (Crew::new(1), Profile::default());
        let mut logout = Logout::default();
        let (sent, overdue) = logout_tick(&mut crew, &mut logout, &mut world, &profile, 100);
        assert!(!overdue && sent.iter().any(|m| matches!(m, Message::MoveRequest(_))));

        world.apply(&Message::KillScreenPostCommand(Default::default()), 200);
        let (sent, overdue) = logout_tick(&mut crew, &mut logout, &mut world, &profile, 300);
        assert!(overdue && sent.is_empty());
    }

    /// The group automation ticks with the session, the bot stopped too.
    #[test]
    fn stopped_the_group_automation_still_takes_an_invite() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            ..Default::default()
        });
        world.apply(
            &Message::InvitationInitializationCommand(InvitationInitializationCommand {
                inviterId: 20,
                inviterName: "Friend".into(),
                candidateId: 7,
                ..Default::default()
            }),
            0,
        );
        let (mut crew, mut profile) = (Crew::new(1), Profile::default());
        profile.group.accept_invites = true;
        let sent = manual_tick(
            &mut crew,
            &mut world,
            &profile,
            &Atlas::default(),
            (100, Default::default()),
        );
        assert!(sent.iter().any(|m| matches!(
            m,
            Message::InvitationAcceptRequest(InvitationAcceptRequest { inviterId: 20 })
        )));
    }

    /// The captcha takes over a logout and works with the bot stopped too: outside the
    /// bot's tick, the captcha has the ship until it's solved.
    #[test]
    fn a_captcha_has_the_ship_outside_the_bots_tick() {
        let mut world = with_hero(ShipInitializationCommand {
            x: 1000,
            y: 1000,
            ..Default::default()
        });
        let (mut crew, profile) = (Crew::new(1), Profile::default());
        assert!(captcha_tick(&mut crew, &mut world, &profile, 0).is_none());
        world.apply(
            &Message::CaptchaTriggerCommand(CaptchaTriggerCommand {
                posX: 5000,
                posY: 1000,
                Radius: 300,
                r#type: eCaptchaType::ALL_RED,
                redBox: 1,
                ..Default::default()
            }),
            100,
        );
        let sent = captcha_tick(&mut crew, &mut world, &profile, 200).expect("the captcha's");
        assert!(sent.iter().any(|m| matches!(m, Message::MoveRequest(_))));
        assert_eq!(world.doing, Some("Captcha"));
        world.apply(
            &Message::CaptchaResolvedCommand(CaptchaResolvedCommand {}),
            300,
        );
        assert!(captcha_tick(&mut crew, &mut world, &profile, 400).is_none());
    }
}

#[cfg(test)]
mod pvp_helper_tests {
    use orbiter_protocol::*;

    use super::*;
    use crate::game::atlas::{Atlas, Gate};

    /// On 1-1 with the working map 1-2 a gate away, an enemy player near.
    fn world() -> (World, Atlas, Profile) {
        let mut world = crate::game::testing::world_with(&[(2, 1300, "ship_goliath", 2)]);
        crate::game::testing::gate(&mut world, 9, (7000, 7000), 1);
        let mut atlas = Atlas::default();
        atlas.learn(Gate {
            map: 1,
            x: 7000,
            y: 7000,
            to: 2,
        });
        let mut profile = Profile {
            working_map: Some(2),
            ..Profile::default()
        };
        profile.behaviours.pvp_helper.enabled = true;
        profile.pvp.avoid_portals = false;
        (world, atlas, profile)
    }

    fn run(
        module: ModuleKind,
        world: &mut World,
        atlas: &Atlas,
        profile: &Profile,
    ) -> Vec<Message> {
        let mut profile = profile.clone();
        profile.module = module;
        let mut crew = Crew::new(1);
        let mut m = super::module(module, 1);
        let setup = rotation::Setup::default();
        // A few ticks: the trip asks for the run config before it flies.
        (1..=5)
            .flat_map(|i| {
                let now = i * 1000;
                tick(
                    &mut crew,
                    m.as_mut(),
                    world,
                    (&profile, "p"),
                    None,
                    &setup,
                    atlas,
                    now,
                )
            })
            .collect()
    }

    /// Crowd Avoidance applies under any module that isn't temporary, and the modules travel to the
    /// working map themselves: the trip moves away from a crowd too.
    #[test]
    fn travelling_to_the_working_map_it_avoids_a_crowd() {
        let (mut world, atlas, mut profile) = world();
        profile.behaviours.pvp_helper.enabled = false;
        profile.behaviours.crowd.enabled = true;
        profile.behaviours.crowd.count = 1;
        let sent = run(ModuleKind::NpcKiller, &mut world, &atlas, &profile);
        // Away from the player (east of the hero, which flies there at once): west, to the
        // map's margin, not to the gate.
        let to = sent.iter().find_map(|m| match m {
            Message::MoveRequest(r) => Some((r.targetX, r.targetY)),
            _ => None,
        });
        assert_eq!(to, Some((300, 1000)), "{sent:?}");
    }

    #[test]
    fn travelling_beside_a_module_it_fires_and_the_trip_goes_on() {
        let (mut world, atlas, profile) = world();
        let sent = run(ModuleKind::NpcKiller, &mut world, &atlas, &profile);
        assert_eq!(world.doing, Some("Travelling"));
        assert!(
            sent.iter()
                .any(|m| matches!(m, Message::ShipSelectRequest(r) if r.targetId == 2))
        );
        // Towards the gate, not orbiting the player.
        let to = sent.iter().find_map(|m| match m {
            Message::MoveRequest(r) => Some((r.targetX, r.targetY)),
            _ => None,
        });
        assert!(
            to.is_some_and(|(x, y)| x > 2000 && y > 2000),
            "{to:?} {sent:?}"
        );
        // Without it, the same trip.
        let (mut world, atlas, mut profile) = self::world();
        profile.behaviours.pvp_helper.enabled = false;
        let alone = run(ModuleKind::NpcKiller, &mut world, &atlas, &profile);
        let moves = |sent: &[Message]| {
            (sent.iter())
                .filter(|m| matches!(m, Message::MoveRequest(_)))
                .count()
        };
        assert_eq!(moves(&sent), moves(&alone));
    }

    /// Travel puts the P.E.T. away on every tick of a trip.
    #[test]
    fn a_trip_puts_the_pet_away() {
        let (mut world, atlas, mut profile) = world();
        world.ships.clear();
        profile.behaviours.pvp_helper.enabled = false;
        profile.module = ModuleKind::NpcKiller;
        let mut crew = Crew::new(1);
        let mut m = super::module(ModuleKind::NpcKiller, 1);
        let setup = rotation::Setup::default();
        let mut at = |crew: &mut Crew, world: &mut World, profile: &Profile, now| {
            let p = (profile, "p");
            tick(crew, m.as_mut(), world, p, None, &setup, &atlas, now);
        };
        at(&mut crew, &mut world, &profile, 1000);
        assert_eq!(world.doing, Some("Travelling"));
        at(&mut crew, &mut world, &profile, 2000);
        assert!(crew.pet.away);
        // There: out again.
        profile.working_map = Some(1);
        at(&mut crew, &mut world, &profile, 3000);
        at(&mut crew, &mut world, &profile, 4000);
        assert!(!crew.pet.away);
    }

    #[test]
    fn its_idle_module_says_where_it_travels() {
        let (mut world, atlas, mut profile) = world();
        world.ships.clear();
        run(ModuleKind::PvpHelper, &mut world, &atlas, &profile);
        assert_eq!(world.detail.as_deref(), Some("Travelling to 1-2"));
        // Off: travelling all the same, nothing fought.
        profile.behaviours.pvp_helper.enabled = false;
        let (mut world, atlas, _) = self::world();
        let sent = run(ModuleKind::PvpHelper, &mut world, &atlas, &profile);
        assert!(
            !sent
                .iter()
                .any(|m| matches!(m, Message::ShipSelectRequest(_)))
        );
    }

    #[test]
    fn paused_it_fights_zone_bound_whatever_the_module() {
        let (mut world, _, mut profile) = world();
        profile.behaviours.pvp_helper.attack_with_bot_paused = true;
        let mut crew = Crew::new(1);
        let sent = pvp_helper_paused_tick(&mut crew, &mut world, &profile, 100);
        assert_eq!(world.doing, Some("PvP Helper"));
        assert_eq!(world.detail.as_deref(), Some("attacking p2"));
        // It orbits the player: a move near it.
        assert!(
            sent.iter()
                .any(|m| matches!(m, Message::MoveRequest(r) if r.targetX < 2500))
        );
        // A jump asked for by hand has the ship.
        world.by_hand = Some(super::super::manual::ByHand::Jump(9));
        let mut crew = Crew::new(1);
        let sent = pvp_helper_paused_tick(&mut crew, &mut world, &profile, 200);
        assert!(
            !sent
                .iter()
                .any(|m| matches!(m, Message::ShipSelectRequest(_)))
        );
    }
}

#[cfg(test)]
mod clan_credits_tests {
    use orbiter_protocol::Message;

    use super::*;
    use crate::game::tasks::clan_credits::tests;

    #[test]
    fn pays_with_the_bot_stopped() {
        let mut world = tests::world(0);
        let mut profile = tests::profile(&[(tests::ANN, "Ann")]);
        profile.tasks.clan_credits.send_time = "0:00".into();
        let mut crew = Crew::new(1);
        let sent = manual_tick(
            &mut crew,
            &mut world,
            &profile,
            &Atlas::default(),
            (1000, Default::default()),
        );
        assert!(
            sent.iter()
                .any(|m| matches!(m, Message::PayoutClanRequest(_)))
        );
    }
}

#[cfg(test)]
mod spin_ship_tests {
    use orbiter_protocol::*;

    use super::*;
    use crate::game::testing::with_hero;
    use crate::game::world::GgGate;

    /// Seen live: the game put the account on the Phoenix at another station; undocked on 1-2
    /// with a nearly empty hull, a gate to run from 1-1 and the HQ near. Nothing flies it.
    #[test]
    fn on_the_spin_ship_nothing_flies_it_not_even_the_safety() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: 2,
            x: 5000,
            y: 5000,
            factionId: 1,
            speed: 300,
            hitPoints: 1000,
            hitMax: 154_000,
            ..Default::default()
        });
        world.apply(
            &Message::AssetCreateCommand(AssetCreateCommand {
                assetId: 1,
                r#type: Some(Box::new(AssetTypeModule {
                    typeValue: AssetType::COMPANY_HQ_HOME,
                })),
                posX: 1000,
                posY: 1000,
                ..Default::default()
            }),
            0,
        );
        // The login's hangars, the account on the Phoenix's; no roster yet.
        world.hangars = vec![(1, "ship_solace".into()), (2, "ship_phoenix".into())];
        world.hangar = Some(2);
        let alpha = GgGate {
            id: 1,
            lives: 3,
            ..GgGate::default()
        };
        (world.gg.info_at, world.gg.spin_cost) = (Some(0), 100);
        world.gg.gates.insert("alpha".into(), alpha);
        let mut profile = Profile {
            module: ModuleKind::GalaxyGate,
            ..Profile::default()
        };
        let row = crate::api::GateRow {
            enabled: true,
            priority: 100,
            ..Default::default()
        };
        profile.galaxy_gate.gates.insert("alpha".into(), row);
        profile.galaxy_gate.spin_ship_hangar = 2;
        profile.galaxy_gate.spin.energy_only = true;
        let mut crew = Crew::new(1);
        let mut m = super::module(profile.module, 1);
        let (atlas, setup) = (Atlas::known(), rotation::Setup::default());
        let mut tick_at = |world: &mut World, now| {
            let sent = tick(
                &mut crew,
                m.as_mut(),
                world,
                (&profile, "p"),
                None,
                &setup,
                &atlas,
                now,
            );
            assert!(
                !sent.iter().any(|m| matches!(m, Message::MoveRequest(_))),
                "{:?} {sent:?}",
                world.doing
            );
            assert_eq!(world.doing, Some("Galaxy Gate"));
        };
        for i in 1..=10 {
            tick_at(&mut world, i * 1000);
        }
        // Spins done (no energy): it switches back once docked, still flying nowhere.
        world.hangar_ships = vec![
            (10, "ship_solace".into(), false),
            (20, "ship_phoenix".into(), true),
        ];
        for i in 11..=20 {
            tick_at(&mut world, i * 1000);
        }
    }
}

/// Replays a recording into the bot, ticked every 100 ms on the profile `default` of a
/// `profiles.json`: `ORBITER_REPLAY=<file.rec> ORBITER_PROFILE=<profiles.json> cargo test -p
/// orbiter-server replay_bot -- --ignored --nocapture`. It prints what the bot does and sends
/// whenever that changes. The recording has the server's side only: what the server would have
/// answered to the bot's requests isn't in it.
#[cfg(test)]
mod replay_bot {
    use orbiter_protocol::Message;

    use super::*;

    #[test]
    #[ignore = "needs ORBITER_REPLAY and ORBITER_PROFILE"]
    fn replay_bot() {
        let read = |var| std::fs::read(std::env::var(var).expect(var)).unwrap();
        let profiles: serde_json::Value = serde_json::from_slice(&read("ORBITER_PROFILE")).unwrap();
        let profile: Profile =
            serde_json::from_value(profiles["profiles"]["default"].clone()).unwrap();
        let bytes = read("ORBITER_REPLAY");
        let header_end = bytes.iter().position(|&b| b == b'\n').unwrap();
        let mut rest = &bytes[header_end + 1..];
        let (mut world, mut crew) = (World::default(), Crew::new(1));
        let mut module = module(profile.module, 1);
        let (atlas, rotation) = (Atlas::known(), rotation::Setup::default());
        let (mut next_tick, mut last) = (0, String::new());
        while rest.len() >= 8 {
            let ms = u64::from(u32::from_be_bytes(rest[..4].try_into().unwrap()));
            let len = u32::from_be_bytes(rest[4..8].try_into().unwrap()) as usize;
            let body = &rest[8..8 + len];
            rest = &rest[8 + len..];
            while next_tick < ms {
                if world.hero.is_some() {
                    let me = (&profile, "default");
                    let sent = tick(
                        &mut crew,
                        module.as_mut(),
                        &mut world,
                        me,
                        None,
                        &rotation,
                        &atlas,
                        next_tick,
                    );
                    let at = world.hero.as_ref().map(|h| h.motion.at(next_tick));
                    let line = format!(
                        "{:?} {:?} on {:?} at {at:?}, sent {sent:?}",
                        world.doing, world.detail, world.map_id
                    );
                    if line != last {
                        println!("{next_tick}: {line}");
                        last = line;
                    }
                }
                next_tick += 100;
            }
            if let Ok(message) = Message::decode(body) {
                world.apply(&message, ms);
            }
        }
    }
}

#[cfg(test)]
mod sell_ship_tests {
    use orbiter_protocol::*;

    use super::*;
    use crate::api::{LoadoutTemplate, ModuleKind};
    use crate::game::testing::with_hero;

    /// Live: Palladium's sell ship, revived at the 3-8 base with 1,000 HP and palladium aboard,
    /// no repair bot fitted: the Ore Seller flew it off to 5-2 at once (the repair skipped while
    /// selling) and Auto Loadout, after it, never fitted the repair bot. Destroyed over and over.
    #[test]
    fn the_docked_sell_ship_on_a_low_hull_is_fitted_and_repaired_before_the_sell_trip() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: 28,
            x: 5000,
            y: 5000,
            factionId: 1,
            speed: 300,
            hitPoints: 1000,
            hitMax: 116_000,
            cargoSpace: 3000,
            cargoSpaceMax: 400,
            ..Default::default()
        });
        world.apply(
            &Message::AttributeOreCountUpdateCommand(AttributeOreCountUpdateCommand {
                oreCountList: vec![Some(Box::new(OreCountModule {
                    oreType: Some(Box::new(OreTypeModule {
                        typeValue: OreType::PALLADIUM,
                    })),
                    count: 3000,
                }))],
            }),
            0,
        );
        // Docked at the base.
        world.apply(
            &Message::AssetCreateCommand(AssetCreateCommand {
                assetId: 1,
                r#type: Some(Box::new(AssetTypeModule {
                    typeValue: AssetType::COMPANY_HQ_HOME,
                })),
                posX: 5000,
                posY: 5000,
                ..Default::default()
            }),
            0,
        );
        (world.hangars, world.hangar) = (vec![(1, String::new()), (2, String::new())], Some(2));
        world.equip_ready = true;
        let mut profile = Profile {
            module: ModuleKind::Palladium,
            ..Profile::default()
        };
        (
            profile.palladium.sell_hangars,
            profile.palladium.collect_hangars,
        ) = (vec![2], vec![1]);
        profile.ore_seller.enabled = true;
        let sell = LoadoutTemplate {
            name: "sell".into(),
            hull: None,
            context: None,
            configs: [Vec::new(), Vec::new()],
        };
        profile.palladium.sell_loadout = Some(sell.name.clone());
        let s = &mut profile.behaviours.auto_loadout;
        (s.enabled, s.settle_s) = (true, 0);
        let (atlas, setup) = (Atlas::known(), rotation::Setup::default());
        let mut crew = Crew::new(1);
        let mut m = super::module(profile.module, 1);
        let mut doing = |profile: &Profile, world: &mut World, now| {
            tick(
                &mut crew,
                m.as_mut(),
                world,
                (profile, "p"),
                Some(&sell),
                &setup,
                &atlas,
                now,
            );
            world.doing
        };
        // Docked: the sell ship's template first.
        assert_eq!(doing(&profile, &mut world, 10_000), Some("Auto Loadout"));
        // Fitted, the hull up: off to sell.
        profile.behaviours.auto_loadout.enabled = false;
        world.hero.as_mut().unwrap().hitpoints = 116_000;
        assert_eq!(doing(&profile, &mut world, 11_000), Some("Ore Seller"));
        // The hull down on the way: repaired first, the trip not going on.
        world.hero.as_mut().unwrap().hitpoints = 1000;
        doing(&profile, &mut world, 12_000);
        assert_eq!(doing(&profile, &mut world, 13_000), Some("Repairing"));
    }
}
