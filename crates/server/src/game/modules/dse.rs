//! The Deep Space Echoes module on the gate engine (see [`super::gate`]). Outside, the ship goes to
//! its company's X-1 and through the Deep Space Echoes portal (design 300) into the Command Hall
//! (473). There, by the server's `Expedition*` messages:
//!
//! - **The ship.** Flown to the ship selection (the hall's `EXPEDITION_HOME` asset), the roster
//!   loaded (`ExpeditionShipListRequest`), the "Preferred ship" chosen by its hangar
//!   (`ExpeditionSelectShipRequest`), another one flown put away, and it flown
//!   (`ExpeditionActivateShipRequest`). With none chosen it waits; with it destroyed in a run,
//!   it's chosen again; the whole roster destroyed, the run's reset.
//! - **The ticket.** The server asking for one (`ExpeditionShowUiCommand` `TICKET`), it's bought
//!   (`ExpeditionBuyTicketRequest`, 8,000 uridium) with "Buy entry ticket", unless that would
//!   cross the uridium reserve: then it stops.
//! - **Reset and restart.** Farm: past "Farm reset level", reset to level 1
//!   (`ExpeditionResetRequest`), then restarted at "Restart at level" (the highest offered at or
//!   below it, `ExpeditionJumpTargetLevelRequest`; the lowest if its uridium would cross the
//!   reserve). Push: restarted at the highest offered, stopped at "Push stop level". A reset the
//!   server refuses (no Travel Permit) buys one in the shop (`resource_key_access-dse`) with
//!   "Buy entry ticket", else stops; refused again, it's tried after 30 min.
//! - **The level.** Through the hall's challenge gate (clicked, retried after 30 s).
//! - **Chests.** Echo chests in the hall picked up by grade, with a key of theirs held; with
//!   "Buy keys when needed" and none held, one bought (never Legendary, never past the reserve).
//! - **Stopping.** Stopped, it leaves the hall back to X-1 with "Leave when done"
//!   (`ExpeditionBackRequest`), else waits there.
//!
//! Inside a level (its objective from `ExpeditionInfoCommand`'s winning condition, the client's
//! `window_dse_vic_con1`…`4`: destroy all, destroy one target, protect the Command Center, escort
//! the Transport Ship), the engine fights, the allies never; who first is the level type's
//! "Target order" (the attacker on the ally, the target, the Missile-Storm, the bosses); each
//! NPC's radius is the type's "Radius %" of its table radius; on timed levels (destroy one, destroy
//! all) RSB-75 on every big target with "RSB-75 on every target"; ISH-01 when a Missile-Storm fires
//! at the hero with the type's "Insta-shield on Missile-Storm fire"; protecting the ally, an NPC
//! firing at the hero within 800 first; off defense levels, with "Retreat to recharge shield in
//! storms", fighting a Missile-Storm under 25 % shield, back to 4,500 from it till 80 %. With nothing to fight on a
//! defense level it waits by the ally ("Wait distance from the ally", beside the Transport Ship
//! with "Fly beside the Transport Ship"). The server takes the ship back to the hall after.
//!
//! The maps: the hall 473, the levels 474–481, the portal 300 on X-1; from the protocol: the asset
//! (`EXPEDITION_HOME`); from the client's `game.xml`: the Command Center (405), the Transport Ship
//! (406) and the Missile-Storm (407). Guesses: a level map is also one landed on just after
//! clicking the challenge gate (see [`GateMaps`]); the challenge gate is the hall's portal that
//! isn't the leave gate, learned as the one whose click brings the `LEAVE` window; the hall's
//! portals and the X-1 portal are clicked as well as jumped; the chests are the boxes whose type
//! says `ECHO` and their colour or grade; the RSB hull is 100,000 (the setting's text); a reset
//! refused shows as a refused ticket.

use super::Collect;
use super::gate::{
    Day, EXIT_DESIGNS, Entry, FightSetup, Floor, Gate, GateKind, GateMaps, GateRun, Outside, WayOn,
};
use super::npc_killer::FightTuning;
use crate::api::{
    DeepSpaceEchoesSettings, DseBossOrder, DseDefenseOrder, DseDestroyAllOrder, DseMode, Profile,
};
use crate::game::bot::{ExpeditionOrder, Orders};
use crate::game::company::home_map;
use crate::game::geometry::{Nearest, along, distance};
use crate::game::items::ISH;
use crate::game::pathfinder::obstacles;
use crate::game::world::{DseShip, Ms, Portal, Ship, World, due};
use std::collections::BTreeMap;

/// The Deep Space Echoes module.
pub type DeepSpaceEchoes = GateRun<Dse>;

impl DeepSpaceEchoes {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Dse::new(seed), seed)
    }
}

/// Protecting the ally, an NPC shooting the hero this near is fought first.
const HERO_FIRST: f64 = 800.0;

/// Its gate key, Auto Rotation's rule's.
const KEY: &str = "deep_space_echoes";
/// The Command Hall, and the levels' maps.
pub const HALL: u32 = 473;
const LEVELS: std::ops::RangeInclusive<u32> = 474..=481;
/// The levels: their maps learned too ([`Dse::inside`]).
static GATE: Gate = Gate {
    key: KEY,
    maps: &[474, 475, 476, 477, 478, 479, 480, 481],
    entry: Entry::Own,
};
/// The portal into the hall, on X-1.
const ENTRANCE: i32 = 300;
/// The hall's ship selection (`AssetType.EXPEDITION_HOME`).
const SHIP_SELECTION: &str = "expedition_home";
/// A ticket's uridium (the setting's text).
const TICKET: i64 = 8000;
/// The Travel Permit in the shop, for a reset.
const PERMIT: &str = "resource_key_access-dse";
/// The allies and the Missile-Storm, by their NPC id (`game.xml`) or name.
const ALLIES: [(&str, &str); 2] = [("405", "Command Center"), ("406", "Transport Ship")];
const TRANSPORT: &str = "406";
const STORM: (&str, &str) = ("407", "Missile-Storm");
/// RSB-75 on a timed level's NPC with this much hull or more.
const RSB_HULL: i64 = 100_000;
/// "Retreat to recharge shield in storms": fighting a Missile-Storm with the shield below this (%),
/// the ship backs off until it's at least the second, this far from the nearest storm.
const STORM_CHARGE: (f64, f64) = (25.0, 80.0);
const STORM_CHARGE_AWAY: f64 = 4500.0;

/// Hall actions at most this often (the server's answer awaited).
const ACTION_GAP: Ms = 1500;
/// The level info asked for again this often outside while none came.
const INFO_GAP: Ms = 30_000;
/// A reset looked at again this long after the last.
const RESET_GAP: Ms = 30_000;
/// A refused reset tried again after this long (no permit to be had).
const REFUSED_WAIT: Ms = 30 * 60_000;
/// No restart levels this long after a reset: in as it is.
const JUMP_WAIT: Ms = 20_000;
/// The challenge gate clicked again after this long.
const ENTER_RETRY: Ms = 30_000;
/// A portal or the selection this near is reached; the X-1 portal clicked again after this long.
const REACH: f64 = 200.0;
const CLICK_GAP: Ms = 2500;
/// Inside, nothing done this long after landing with no NPCs.
const SPAWN_GRACE: Ms = 25_000;
/// ISH-01 at most this often.
const ISH_GAP: Ms = 1000;
/// A shop buy (a Travel Permit, an Echo key) asked for this long at most before it's given up.
const BUY_WAIT: Ms = 60_000;
/// The LEAVE window this soon after a hall portal's click is that click's.
const LEAVE_WINDOW: Ms = 10_000;

/// What a level asks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Objective {
    /// Protect the Command Center, or escort the Transport Ship.
    Defense {
        escort: bool,
    },
    KillTarget,
    KillAll,
    Unknown,
}

impl Objective {
    /// By the level's winning condition (the client's text key), else an ally on the map or the
    /// failing condition naming one.
    pub fn of(victory: &str, failure: &str, ally: bool) -> Self {
        match victory {
            "window_dse_vic_con1" => Self::KillAll,
            "window_dse_vic_con2" => Self::KillTarget,
            "window_dse_vic_con3" => Self::Defense { escort: false },
            "window_dse_vic_con4" => Self::Defense { escort: true },
            _ if ally || failure == "window_dse_fail_con2" => Self::Defense { escort: false },
            _ => Self::Unknown,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Defense { escort: false } => "defend the Command Center",
            Self::Defense { escort: true } => "escort the Transport Ship",
            Self::KillTarget => "destroy the target",
            Self::KillAll => "destroy all",
            Self::Unknown => "unknown objective",
        }
    }
}

/// Why the run's reset to level 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reset {
    AllShipsLost,
    FarmCeiling,
}

impl Reset {
    fn name(self) -> &'static str {
        match self {
            Self::AllShipsLost => "roster wiped",
            Self::FarmCeiling => "farm ceiling",
        }
    }
}

/// Where the ship's choice is (`ShipStep`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum ShipStep {
    #[default]
    Open,
    Select,
    Deactivate,
    Activate,
    Done,
}

/// An Echo chest's grade and its key: its colour and grade as box types say them, the key's booty
/// token, its loot id in the shop (none: not sold) and its uridium.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Grade {
    pub colour: &'static str,
    pub quality: &'static str,
    pub token: &'static str,
    pub shop: Option<&'static str>,
    pub price: i64,
}

pub const GRADES: [Grade; 4] = [
    Grade {
        colour: "GREEN",
        quality: "COMMON",
        token: "BKEG",
        shop: Some("resource_echo-key-green"),
        price: 80_000,
    },
    Grade {
        colour: "BLUE",
        quality: "RARE",
        token: "BKEB",
        shop: Some("resource_echo-key-blue"),
        price: 100_000,
    },
    Grade {
        colour: "PURPLE",
        quality: "EPIC",
        token: "BKEP",
        shop: Some("resource_echo-key-purple"),
        price: 150_000,
    },
    Grade {
        colour: "RED",
        quality: "LEGENDARY",
        token: "BKER",
        shop: None,
        price: 0,
    },
];

/// An Echo key asked for in the shop: its grade, since when, and when the shop said it bought
/// (its new count awaited then).
#[derive(Clone, Debug, PartialEq, Eq)]
struct KeyBuy {
    grade: usize,
    /// The chest it's for (a key bought, none other bought till its count comes or the chest
    /// goes).
    chest: String,
    since: Ms,
    bought: Option<Ms>,
}

/// The grade of an Echo chest, by its box type.
pub fn chest_grade(kind: &str) -> Option<usize> {
    let kind = kind.to_uppercase();
    if !kind.contains("ECHO") {
        return None;
    }
    GRADES
        .iter()
        .position(|g| kind.contains(g.colour) || kind.contains(g.quality))
}

/// Whether the settings want chests of this grade.
fn wanted(s: &DeepSpaceEchoesSettings, grade: usize) -> bool {
    [
        s.collect_common_chests,
        s.collect_rare_chests,
        s.collect_epic_chests,
        s.collect_legendary_chests,
    ][grade]
}

/// The level to restart at: Push the highest (50), Farm the one set.
pub fn restart_level(s: &DeepSpaceEchoesSettings) -> i32 {
    match s.mode {
        DseMode::Push => 50,
        DseMode::Farm => i32::try_from(s.farm_restart_at_level).unwrap_or(1),
    }
}

/// The restart level picked from those offered (level, uridium), for `wanted`: the highest at or
/// below it, or the lowest offered if its uridium would cross the reserve (or none is at or
/// below); whether it fell back.
pub fn pick_restart(
    offered: &[(i32, i32)],
    wanted: i32,
    uridium: i64,
    reserve: i64,
) -> Option<((i32, i32), bool)> {
    let lowest = *offered.iter().min_by_key(|(l, _)| *l)?;
    let best = (offered.iter())
        .filter(|(l, _)| *l <= wanted)
        .max_by_key(|(l, _)| *l)
        .copied()
        .unwrap_or(lowest);
    if best.1 > 0 && uridium - i64::from(best.1) < reserve && best != lowest {
        return Some((lowest, true));
    }
    Some((best, false))
}

/// The boss names (comma-separated, any part of a name), lower case.
fn boss_names(text: &str) -> Vec<String> {
    (text.split(','))
        .map(|n| n.trim().to_lowercase())
        .filter(|n| !n.is_empty())
        .collect()
}

fn is_ally(ship: &Ship) -> bool {
    ship.npc
        && ALLIES
            .iter()
            .any(|(id, name)| ship.ship_type == *id || ship.name.contains(name))
}

fn is_storm(ship: &Ship) -> bool {
    ship.npc && (ship.ship_type == STORM.0 || ship.name.contains(STORM.1))
}

/// The company's X-1 (where the portal is).
fn home(world: &World) -> Option<u32> {
    home_map(world.hero.as_ref()?.faction)
}

/// The Deep Space Echoes kind.
pub struct Dse {
    /// Stopped, and why, until the daily reset after it (its time once seen); leaving the
    /// hall (once asked), whatever "Leave when done" says (Galaxy Trek's mission done).
    halted: Option<String>,
    halted_until: Option<i64>,
    left: bool,
    leave: bool,
    reset: Option<Reset>,
    reset_at: Option<Ms>,
    /// The reset sent (for its refusal), a permit asked for in the shop since, one bought since
    /// the last reset that went through (none bought again till one does), refused until then (wall-less: the bot's clock),
    /// refusals in a row.
    reset_sent: Option<Ms>,
    permit_asked: Option<Ms>,
    permit_bought: bool,
    refused_until: Option<Ms>,
    refusals: u32,
    /// The restart level wanted after a reset, since when.
    jump_wanted: i32,
    jump_wanted_at: Ms,
    ship: ShipStep,
    activated: i64,
    /// The ship roster as it was before the last reset.
    ships_forgotten: Option<Ms>,
    /// The last hall action, info asked for, challenge gate clicked, X-1 portal clicked.
    action_at: Option<Ms>,
    info_at: Option<Ms>,
    entering_at: Option<Ms>,
    clicked_at: Option<Ms>,
    /// The hall portal last clicked (its design), and the leave gate's design once learned.
    clicked: Option<i32>,
    leave_gate: Option<i32>,
    /// The server's window and ticket answer last taken (by when they came).
    ui_seen: Option<Ms>,
    /// The run: in a level, since when; counts; the level cleared (the log's line).
    inside: bool,
    run_at: Option<Ms>,
    runs: u32,
    cleared: u32,
    level_cleared: bool,
    completion_seen: Option<Ms>,
    tickets: u32,
    keys_bought: u32,
    key_buy: Option<KeyBuy>,
    ish_at: Option<Ms>,
    /// Backing off from the Missile-Storms to recharge the shield.
    storm_charge: bool,
    maps: GateMaps,
    collect: Collect,
    /// What the level asks; where to wait with nothing to fight.
    objective: Objective,
    wait_at: Option<(i32, i32)>,
    /// Said once: the ship to choose.
    told_ship: bool,
    status: Option<String>,
}

impl Dse {
    fn new(seed: u64) -> Self {
        let mut collect = Collect::new(seed.rotate_left(11));
        collect.any_box = true;
        Self {
            halted: None,
            halted_until: None,
            left: false,
            leave: false,
            reset: None,
            reset_at: None,
            reset_sent: None,
            permit_asked: None,
            permit_bought: false,
            refused_until: None,
            refusals: 0,
            jump_wanted: 0,
            jump_wanted_at: 0,
            ship: ShipStep::Open,
            activated: 0,
            ships_forgotten: None,
            action_at: None,
            info_at: None,
            entering_at: None,
            clicked_at: None,
            clicked: None,
            leave_gate: None,
            ui_seen: None,
            inside: false,
            run_at: None,
            runs: 0,
            cleared: 0,
            level_cleared: false,
            completion_seen: None,
            tickets: 0,
            keys_bought: 0,
            key_buy: None,
            ish_at: None,
            storm_charge: false,
            maps: GateMaps::default(),
            collect,
            objective: Objective::Unknown,
            wait_at: None,
            told_ship: false,
            status: None,
        }
    }

    /// The status, not logged (the engine logs it with "Log status").
    fn show(&mut self, what: impl Into<String>) {
        self.status = Some(what.into());
    }

    /// Stops: said, and back to X-1 with "Leave when done".
    fn halt(&mut self, why: String, profile: &Profile) {
        let leave = profile.deep_space_echoes.leave_when_done;
        let suffix = if leave { " - leaving the gate" } else { "" };
        tracing::info!("{}: Stopping - {why}{suffix}", Self::NAME);
        self.halted = Some(why);
    }

    /// Going again after a stop.
    pub fn clear_halt(&mut self) {
        (self.halted, self.halted_until, self.left, self.leave) = (None, None, false, false);
    }

    /// Stopped from outside (Galaxy Trek's mission done): out of the hall back to X-1.
    pub fn finish(&mut self, why: &str) {
        if self.halted.is_none() {
            tracing::info!("{}: Stopping - {why} - leaving the gate", Self::NAME);
            self.halted = Some(why.to_owned());
        }
        self.leave = true;
    }

    fn paced(&self, now: Ms) -> bool {
        !due(self.action_at, ACTION_GAP, now)
    }

    fn in_hall(world: &World) -> bool {
        world.map_id == Some(HALL)
    }

    /// The ship roster, unless forgotten since it came.
    fn ships<'w>(&self, world: &'w World) -> &'w [DseShip] {
        let e = &world.expedition;
        let stale = self
            .ships_forgotten
            .is_some_and(|f| e.ships_at.is_none_or(|at| at < f));
        if stale { &[] } else { &e.ships }
    }

    /// Every ship chosen destroyed.
    fn all_lost(world: &World) -> bool {
        let selected = &world.expedition.selected;
        !selected.is_empty() && selected.iter().all(|s| s.destroyed)
    }

    /// The window the server asked for, if new.
    fn new_ui(&self, world: &World) -> Option<(String, Ms)> {
        (world.expedition.ui.clone()).filter(|(_, at)| self.ui_seen.is_none_or(|s| *at > s))
    }

    /// The ticket prompt: bought, declined or the reserve reached.
    fn ticket(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        let Some((ui, at)) = self.new_ui(world) else {
            return false;
        };
        if ui != "TICKET" {
            return false;
        }
        let s = &profile.deep_space_echoes;
        if !s.auto_buy_ticket {
            self.ui_seen = Some(at);
            tracing::info!(
                "{}: Ticket prompt declined - Buy entry ticket is off",
                Self::NAME
            );
            self.halt(
                "no entry ticket and Buy entry ticket is off".into(),
                profile,
            );
            return true;
        }
        if self.paced(now) {
            return true;
        }
        self.ui_seen = Some(at);
        let uridium = world.uridium();
        if uridium - TICKET < i64::from(s.uridium_reserve) {
            let why = format!("Uridium reserve reached after {} permits", self.tickets);
            self.halt(why, profile);
            return true;
        }
        orders.expedition.push(ExpeditionOrder::BuyTicket);
        self.tickets += 1;
        self.action_at = Some(now);
        tracing::info!(
            "{}: Ticket prompt - bought permit {}",
            Self::NAME,
            self.tickets
        );
        self.show(format!(
            "Server asked for a ticket - buying permit {}",
            self.tickets
        ));
        true
    }

    /// The hall's Echo chests: one collected, or a key bought for one.
    fn chests(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        let s = &profile.deep_space_echoes;
        let held = |g: usize| held_of(world, &GRADES[g]);
        let chests: Vec<(String, usize)> = (world.entities.values())
            .filter(|e| e.kind == "box")
            .filter_map(|e| Some((e.hash.clone(), chest_grade(&e.detail)?)))
            .filter(|(_, g)| wanted(s, *g))
            .collect();
        self.collect.skip = (world.entities.values())
            .filter(|e| e.kind == "box")
            .filter(|e| !chests.iter().any(|(h, g)| *h == e.hash && held(*g) > 0))
            .map(|e| e.hash.clone())
            .collect();
        let areas = obstacles(world, profile);
        if self.collect.find(world, profile, &areas, now).is_some() {
            self.collect.step(world, profile, &areas, true, now, orders);
            self.show("Collecting hall chests");
            return true;
        }
        // None held for a chest lying there: one bought, asked for until the shop says so, its
        // new count awaited before another (or the chest gone).
        if let Some(buy) = self.key_buy.clone() {
            let grade = GRADES[buy.grade];
            let loot = grade.shop.unwrap_or_default();
            let bought = buy.bought.or_else(|| {
                let at = world.shop.bought_at(loot).filter(|&at| at >= buy.since)?;
                self.keys_bought += 1;
                let name = grade.quality[..1].to_owned() + &grade.quality[1..].to_lowercase();
                tracing::info!(
                    "{}: Bought a {name} Echo Key for the chest in the hall ({} this session)",
                    Self::NAME,
                    self.keys_bought
                );
                Some(at)
            });
            let chest = chests.iter().any(|(h, _)| *h == buy.chest);
            self.key_buy = Some(KeyBuy {
                bought,
                ..buy.clone()
            });
            match bought {
                _ if held_of(world, &grade) > 0 => self.key_buy = None,
                Some(_) if !chest => self.key_buy = None,
                Some(_) => {}
                None if now >= buy.since + BUY_WAIT => {
                    tracing::info!("{}: {loot} not bought - given up for now", Self::NAME);
                    self.key_buy = None;
                }
                None => orders.buy = Some(loot.to_owned()),
            }
            return false;
        }
        if !s.auto_buy_keys {
            return false;
        }
        let uridium = world.uridium();
        let Some((chest, grade)) = (chests.iter())
            .find(|(_, g)| held(*g) == 0 && GRADES[*g].shop.is_some())
            .cloned()
        else {
            return false;
        };
        if uridium - GRADES[grade].price < i64::from(s.uridium_reserve) {
            return false;
        }
        self.key_buy = Some(KeyBuy {
            grade,
            chest,
            since: now,
            bought: None,
        });
        orders.buy = GRADES[grade].shop.map(str::to_owned);
        false
    }

    /// The reset.
    fn reset(
        &mut self,
        world: &World,
        profile: &Profile,
        reason: Reset,
        now: Ms,
        orders: &mut Orders,
    ) {
        let s = &profile.deep_space_echoes;
        let uridium = world.uridium();
        let can_buy = uridium - TICKET >= i64::from(s.uridium_reserve);
        let refused = self.reset_sent.is_some_and(|sent| {
            (world.expedition.ticket).is_some_and(|(ok, at)| !ok && at >= sent)
        });
        if refused {
            self.reset_sent = None;
            self.refusals += 1;
            if !s.auto_buy_ticket {
                let why = format!("Reset needs a permit and buying is off ({})", reason.name());
                return self.halt(why, profile);
            }
            if !can_buy {
                let why = format!("Uridium reserve reached, cannot reset ({})", reason.name());
                return self.halt(why, profile);
            }
            if !self.permit_bought {
                tracing::warn!(
                    "{}: The server refused the reset - no Travel Permit left. Buying one",
                    Self::NAME
                );
                self.permit_asked = Some(now);
            } else {
                tracing::warn!(
                    "{}: The server refused the reset ({} in a row) - no Travel Permit left even after buying one. Trying again in 30 min",
                    Self::NAME,
                    self.refusals
                );
                // No other permit bought until a reset goes through: the reset may be refused for
                // another reason.
                self.refused_until = Some(now + REFUSED_WAIT);
            }
        }
        // The permit asked for until the shop says it's bought, then the reset again.
        if let Some(since) = self.permit_asked {
            if world.shop.bought_at(PERMIT).is_some_and(|at| at >= since) {
                tracing::info!("{}: Travel Permit bought - resetting again", Self::NAME);
                (self.permit_asked, self.permit_bought) = (None, true);
            } else if now >= since + BUY_WAIT {
                tracing::warn!(
                    "{}: No Travel Permit bought in the shop. Trying again in 30 min",
                    Self::NAME
                );
                self.permit_asked = None;
                self.refused_until = Some(now + REFUSED_WAIT);
            } else {
                orders.buy = Some(PERMIT.into());
                return self.show("Buying a Travel Permit for the reset");
            }
        }
        if let Some(until) = self.refused_until {
            if now < until {
                let min = (until - now).div_ceil(60_000);
                self.show(format!(
                    "Reset refused by the server - no permit left; next try in {min} min"
                ));
                return;
            }
            self.refused_until = None;
        }
        tracing::info!("{}: Resetting to level 1 ({})", Self::NAME, reason.name());
        self.show(format!("Resetting to level 1 ({})", reason.name()));
        orders.expedition.push(ExpeditionOrder::Reset);
        orders.expedition.push(ExpeditionOrder::Info);
        (self.reset, self.reset_at, self.reset_sent) = (None, Some(now), Some(now));
        (self.ship, self.activated, self.ships_forgotten) = (ShipStep::Open, 0, Some(now));
        (self.jump_wanted, self.jump_wanted_at) = (restart_level(s), now);
        self.action_at = Some(now);
    }

    /// The restart level after a reset; whether it took the tick.
    fn restart(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        if self.jump_wanted <= 0 {
            return false;
        }
        let e = &world.expedition;
        let fresh = e.jump_levels_at.is_some_and(|at| at >= self.jump_wanted_at);
        if !fresh || e.jump_levels.is_empty() {
            if now >= self.jump_wanted_at + JUMP_WAIT {
                self.jump_wanted = 0;
                tracing::info!("{}: No restart level offered - entering as-is", Self::NAME);
                return false;
            }
            if !self.paced(now) {
                orders.expedition.push(ExpeditionOrder::Info);
                self.action_at = Some(now);
            }
            self.show("Waiting for restart levels");
            return true;
        }
        let s = &profile.deep_space_echoes;
        let uridium = world.uridium();
        let reserve = i64::from(s.uridium_reserve);
        let Some(((level, cost), fell_back)) =
            pick_restart(&e.jump_levels, self.jump_wanted, uridium, reserve)
        else {
            return false;
        };
        if fell_back {
            tracing::info!(
                "{}: Restarting at level {level} instead: the level wanted would cross the {reserve} reserve",
                Self::NAME
            );
        }
        let paid = if cost > 0 {
            format!(" ({cost} uridium)")
        } else {
            String::new()
        };
        tracing::info!("{}: Restarting at level {level}{paid}", Self::NAME);
        self.show(format!("Restarting at level {level}{paid}"));
        orders.expedition.push(ExpeditionOrder::JumpTo(level));
        orders.expedition.push(ExpeditionOrder::Info);
        self.jump_wanted = 0;
        self.action_at = Some(now);
        true
    }

    /// The ship; whether it took the tick.
    fn ship(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        let e = &world.expedition;
        if self.ship == ShipStep::Done {
            let lost = (e.selected.iter()).any(|s| s.hangar == self.activated && s.destroyed);
            if self.activated == 0 || !lost {
                return false;
            }
            tracing::info!(
                "{}: Hangar {} destroyed - swapping to the next living ship",
                Self::NAME,
                self.activated
            );
            (self.ship, self.activated) = (ShipStep::Deactivate, 0);
        }
        let Some((&asset, at)) = (world.stations.iter())
            .find(|(_, s)| s.kind == SHIP_SELECTION)
            .map(|(id, s)| (id, (s.x, s.y)))
        else {
            self.ship = ShipStep::Done;
            return false;
        };
        let here = world.hero_at(now);
        if here.is_none_or(|h| distance(h, at) > REACH) {
            orders.move_to = Some(at);
            self.show("Flying to ship selection");
            return true;
        }
        let ships = self.ships(world);
        let hangar = profile.deep_space_echoes.ship_hangar;
        if hangar <= 0 {
            if ships.is_empty() && !self.paced(now) {
                orders.expedition.push(ExpeditionOrder::Asset(asset));
                orders.expedition.push(ExpeditionOrder::Ships);
                self.action_at = Some(now);
                self.show("Loading ships");
            } else if !ships.is_empty() {
                let why = format!(
                    "Waiting for a ship to be chosen - pick one in Settings, {} hangars loaded",
                    ships.len()
                );
                if !self.told_ship {
                    tracing::info!("{}: {why}", Self::NAME);
                    self.told_ship = true;
                }
                self.show(why);
            }
            return true;
        }
        if self.paced(now) {
            return true;
        }
        let target = Self::to_fly(world, hangar);
        match self.ship {
            ShipStep::Open => {
                if !e.selected.is_empty() && self.ships_forgotten.is_none() {
                    self.ship = ShipStep::Deactivate;
                } else if !ships.is_empty() {
                    self.ship = ShipStep::Select;
                } else {
                    self.show("Opening ship selection");
                    orders.expedition.push(ExpeditionOrder::Asset(asset));
                    orders.expedition.push(ExpeditionOrder::Ships);
                    self.action_at = Some(now);
                }
            }
            ShipStep::Select => {
                let alive: Vec<i64> = (ships.iter())
                    .filter(|s| s.hangar == hangar && !s.destroyed)
                    .map(|s| s.hangar)
                    .collect();
                if alive.is_empty() {
                    if Self::all_lost(world) || ships.iter().any(|s| s.hangar == hangar) {
                        self.reset = Some(Reset::AllShipsLost);
                        self.ship = ShipStep::Done;
                        return false;
                    }
                    self.show(format!(
                        "Waiting for a ship to be chosen - hangar {hangar} unavailable"
                    ));
                    return true;
                }
                self.show(format!("Selecting roster of {}", alive.len()));
                orders.expedition.push(ExpeditionOrder::Select(alive));
                (self.ship, self.ships_forgotten) = (ShipStep::Deactivate, None);
                self.action_at = Some(now);
            }
            ShipStep::Deactivate => {
                if e.selected_hangar != 0 && e.selected_hangar != target {
                    orders.expedition.push(ExpeditionOrder::Activate(0));
                    self.action_at = Some(now);
                }
                self.ship = ShipStep::Activate;
            }
            ShipStep::Activate | ShipStep::Done => {
                if target <= 0 {
                    self.ship = ShipStep::Done;
                    return false;
                }
                self.show(format!("Activating hangar {target}"));
                orders.expedition.push(ExpeditionOrder::Activate(target));
                (self.activated, self.ship) = (target, ShipStep::Done);
                self.action_at = Some(now);
            }
        }
        true
    }

    /// The ship to fly: the Preferred one if it's among those chosen and still flying, else the
    /// first chosen still flying; 0: none. An existing selection without it is kept (no new
    /// selection over one).
    fn to_fly(world: &World, preferred: i64) -> i64 {
        let selected = &world.expedition.selected;
        let alive = |s: &&DseShip| !s.destroyed;
        (selected.iter().filter(alive))
            .find(|s| preferred > 0 && s.hangar == preferred)
            .or_else(|| selected.iter().find(alive))
            .map_or(0, |s| s.hangar)
    }

    /// The hall's challenge gate: not the leave gate, nor a regular gate's design if another's
    /// there.
    fn challenge<'w>(&self, world: &'w World) -> Option<(i32, &'w Portal)> {
        let open = || (world.portals.iter()).filter(|(_, p)| Some(p.design) != self.leave_gate);
        open()
            .find(|(_, p)| !EXIT_DESIGNS.contains(&p.design))
            .or_else(|| open().next())
            .map(|(&id, p)| (id, p))
    }

    /// In the hall.
    fn hall(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let s = &profile.deep_space_echoes;
        // The LEAVE window after clicking a gate (not leaving): that gate's the leave gate.
        if let Some((ui, at)) = self.new_ui(world)
            && ui == "LEAVE"
        {
            self.ui_seen = Some(at);
            // Only a click just before it: the window may come for another reason.
            let clicked = (self.clicked.take()).filter(|_| {
                self.entering_at
                    .is_some_and(|t| at >= t && at < t + LEAVE_WINDOW)
            });
            if self.halted.is_none() && self.leave_gate.is_none() {
                if let Some(design) = clicked {
                    tracing::info!(
                        "{}: learned the hall's leave gate: design {design}",
                        Self::NAME
                    );
                    self.leave_gate = Some(design);
                    self.entering_at = None;
                }
            } else if self.halted.is_some() {
                orders.expedition.push(ExpeditionOrder::Back);
            }
        }
        if self.ticket(world, profile, now, orders) {
            return;
        }
        if self.chests(world, profile, now, orders) {
            return;
        }
        if self.paced(now) {
            return;
        }
        let level = world.expedition.info.as_ref().map_or(0, |i| i.cur_level);
        if self.reset.is_none() && self.halted.is_none() {
            if Self::all_lost(world) && self.ships_forgotten.is_none() {
                tracing::info!(
                    "{}: Whole roster destroyed after run {} - resetting to level 1",
                    Self::NAME,
                    self.runs
                );
                self.reset = Some(Reset::AllShipsLost);
            } else if s.mode == DseMode::Farm
                && due(self.reset_at, RESET_GAP, now)
                && level > i32::try_from(s.farm_reset_above_level).unwrap_or(i32::MAX)
            {
                self.reset = Some(Reset::FarmCeiling);
            }
        }
        if let Some(reason) = self.reset
            && self.halted.is_none()
        {
            return self.reset(world, profile, reason, now, orders);
        }
        if s.mode == DseMode::Push
            && self.halted.is_none()
            && level >= i32::try_from(s.push_stop_at_level).unwrap_or(i32::MAX)
        {
            self.halt(format!("Reached level {level}"), profile);
        }
        if let Some(why) = self.halted.clone() {
            if (s.leave_when_done || self.leave) && !self.left {
                tracing::info!("{}: Leaving Deep Space Echoes", Self::NAME);
                orders.expedition.push(ExpeditionOrder::Back);
                self.left = true;
                self.action_at = Some(now);
            }
            return self.show(format!("Stopped - {why}"));
        }
        if self.restart(world, profile, now, orders) || self.ship(world, profile, now, orders) {
            return;
        }
        let Some((id, portal)) = self.challenge(world) else {
            return self.show("Challenge gate not visible");
        };
        let at = (portal.x, portal.y);
        let here = world.hero_at(now);
        if here.is_none_or(|h| distance(h, at) > REACH) {
            orders.move_to = Some(at);
            return self.show(format!("Entering level {}", level.max(1)));
        }
        if !due(self.entering_at, ENTER_RETRY, now) {
            return;
        }
        if self.entering_at.is_some() {
            self.show("Jump timed out - retrying");
        } else {
            self.show(format!("Entering level {}", level.max(1)));
        }
        orders.jump = now >= world.jump_blocked_until;
        orders.expedition.push(ExpeditionOrder::Asset(id));
        (self.entering_at, self.clicked) = (Some(now), Some(portal.design));
        self.action_at = Some(now);
    }

    /// On X-1: to the portal into the hall and through it.
    fn entrance(&mut self, world: &World, now: Ms, orders: &mut Orders) {
        let Some((&id, portal)) = (world.portals.iter()).find(|(_, p)| p.design == ENTRANCE) else {
            return self.show("Waiting for the entrance portal");
        };
        self.show("Entering Deep Space Echoes gate");
        let at = (portal.x, portal.y);
        let Some(hero) = &world.hero else { return };
        if hero.motion.moving(now) || distance(hero.motion.at(now), at) > REACH {
            if distance(hero.motion.to, at) > REACH {
                orders.move_to = Some(at);
            }
            return;
        }
        if due(self.clicked_at, CLICK_GAP, now) {
            orders.jump = now >= world.jump_blocked_until;
            orders.expedition.push(ExpeditionOrder::Asset(id));
            self.clicked_at = Some(now);
        }
    }

    /// The ally on the map, its id and where it is.
    fn ally(world: &World, now: Ms) -> Option<(i32, (i32, i32), bool)> {
        (world.ships.values()).find(|s| is_ally(s)).map(|s| {
            (
                s.user_id,
                s.motion.at(now),
                s.ship_type == TRANSPORT || s.name.contains("Transport"),
            )
        })
    }
}

/// "Retreat to recharge shield in storms", off defense levels with a Missile-Storm about: on once
/// the hero fights one with its shield below 25 %, off again at 80 %.
fn storm_charge(latched: bool, world: &World, on: bool, objective: Objective) -> bool {
    let storms = (world.ships.values()).any(is_storm);
    let Some(hero) = world.hero.as_ref().filter(|_| on && storms) else {
        return false;
    };
    if matches!(objective, Objective::Defense { .. }) {
        return false;
    }
    let shield = hero.shield_share() * 100.0;
    let fights_storm = (world.attacking.and_then(|id| world.ships.get(&id))).is_some_and(is_storm);
    if fights_storm && shield < STORM_CHARGE.0 {
        true
    } else if shield >= STORM_CHARGE.1 {
        false
    } else {
        latched
    }
}

/// The booty keys of a grade held.
fn held_of(world: &World, grade: &Grade) -> i32 {
    world.booty_keys.get(grade.token).copied().unwrap_or(0)
}

impl GateKind for Dse {
    const NAME: &'static str = "deep space echoes";
    /// Owned by its Auto Rotation rule; no "no attempts" action.
    const RULE: Option<&'static str> = Some(KEY);

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        world
            .map_id
            .filter(|&m| LEVELS.contains(&m) || self.maps.contains(m))
            .map(|_| &GATE)
    }

    fn pre_tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        self.status = None;
        self.maps.note(
            Self::NAME,
            world,
            self.entering_at.map(|t| (t, Some(HALL))),
            now,
        );
        // The level cleared (the log's line).
        if let Some((line, _, at)) = &world.gg.completed_log
            && self.completion_seen != Some(*at)
        {
            self.completion_seen = Some(*at);
            if line == "log_msg_gg_completed_expedition" && self.inside {
                self.level_cleared = true;
            }
        }
        let inside = self.inside(world).is_some();
        let info = world.expedition.info.as_ref();
        let level = info.map_or(0, |i| i.cur_level);
        if inside && !self.inside {
            self.runs += 1;
            self.run_at = Some(now);
            (self.entering_at, self.clicked, self.level_cleared) = (None, None, false);
            // In a level: the last reset went through (none is wanted while one's refused).
            (self.permit_bought, self.refusals) = (false, 0);
            orders.expedition.push(ExpeditionOrder::Info);
            tracing::info!(
                "{}: Run {} started on map {} at level {level}",
                Self::NAME,
                self.runs,
                world.map_id.unwrap_or_default()
            );
        } else if !inside && self.inside {
            if self.level_cleared {
                self.cleared += 1;
            }
            let secs = self.run_at.map_or(0, |at| now.saturating_sub(at) / 1000);
            let how = if self.level_cleared {
                "CLEARED"
            } else {
                "ended without a clear"
            };
            tracing::info!(
                "{}: Run {} after {secs}s - {how}, {} cleared so far",
                Self::NAME,
                self.runs,
                self.cleared
            );
            orders.expedition.push(ExpeditionOrder::Info);
            orders.expedition.push(ExpeditionOrder::Ships);
            (self.run_at, self.level_cleared) = (None, false);
            self.info_at = Some(now);
        }
        self.inside = inside;
        // Outside with no level known: the info asked for now and then.
        if !inside && level == 0 && due(self.info_at, INFO_GAP, now) {
            orders.expedition.push(ExpeditionOrder::Info);
            self.info_at = Some(now);
        }
        if inside {
            let ally = Self::ally(world, now);
            let (victory, failure) = info.map_or(("", ""), |i| (&i.victory[..], &i.failure[..]));
            self.objective = Objective::of(victory, failure, ally.is_some());
            let npcs = (world.ships.values())
                .filter(|n| n.npc && !is_ally(n))
                .count();
            let left = (world.expedition.seconds_left(now))
                .map(|s| format!(" {}:{:02} left", s / 60, s % 60))
                .unwrap_or_default();
            self.status = Some(format!(
                "L{level} ({} cleared) - {}: {npcs} NPCs{left}",
                self.cleared,
                self.objective.name()
            ));
            let s = &profile.deep_space_echoes.defense;
            self.wait_at = match (self.objective, ally) {
                (Objective::Defense { .. }, Some((_, at, transport))) => {
                    let (w, h) = world.size();
                    let toward = world.middle();
                    let far = if transport && s.follow_transport {
                        f64::from(s.follow_distance)
                    } else {
                        f64::from(s.wait_distance)
                    };
                    let to = if distance(at, toward) < 1.0 {
                        at
                    } else {
                        along(at, toward, far)
                    };
                    Some((to.0.clamp(0, w), to.1.clamp(0, h)))
                }
                _ => None,
            };
        }
        false
    }

    fn outside(
        &mut self,
        world: &World,
        _profile: &Profile,
        _now: Ms,
        floor: &Floor,
        _orders: &mut Orders,
    ) -> Outside {
        // Stopped until the daily reset after it.
        if self.halted.is_some() {
            let until = *self.halted_until.get_or_insert(floor.next_reset);
            if floor.next_reset > until {
                tracing::info!("{}: Daily reset - starting again", Self::NAME);
                self.clear_halt();
            }
        }
        match &self.halted {
            Some(why) if !Self::in_hall(world) => Outside::Wait(format!("Stopped - {why}")),
            _ => Outside::Go(&GATE),
        }
    }

    fn enter(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &'static Gate,
        _floor: &Floor,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if Self::in_hall(world) {
            self.hall(world, profile, now, orders);
        } else {
            self.entrance(world, now, orders);
        }
        true
    }

    /// The company's X-1; none in the hall, or stopped.
    fn entry_map(&self, world: &World, _profile: &Profile) -> Option<u32> {
        if Self::in_hall(world) || self.halted.is_some() {
            return None;
        }
        home(world)
    }

    const SPAWN_GRACE: Ms = SPAWN_GRACE;

    /// The server takes the ship back: no portal taken inside.
    fn way_on<'w>(
        &self,
        _world: &'w World,
        _gate: &Gate,
        _leads: &BTreeMap<i32, u32>,
        _npcs: bool,
        _now: Ms,
    ) -> WayOn<'w> {
        WayOn::Wait
    }

    /// The middle of the map, or by the ally on a defense level.
    fn idle_point(&self, world: &World) -> (i32, i32) {
        self.wait_at.unwrap_or_else(|| world.middle())
    }

    /// The allies are never fought.
    fn skip_npcs(&self, world: &World, _profile: &Profile, _now: Ms) -> Vec<i32> {
        (world.ships.values())
            .filter(|s| is_ally(s))
            .map(|s| s.user_id)
            .collect()
    }

    /// Who first, by the level type's target order.
    fn target(&mut self, world: &World, profile: &Profile, _gate: &Gate, now: Ms) -> Option<i32> {
        let s = &profile.deep_space_echoes;
        let here = world.hero_at(now)?;
        let foes = || (world.ships.values()).filter(|n| n.npc && !is_ally(n));
        let nearest_to = |from: (i32, i32), pick: &dyn Fn(&Ship) -> bool| {
            foes()
                .filter(|n| pick(n))
                .nearest(from, |s| s.motion.at(now))
                .map(|n| n.user_id)
        };
        let bosses = boss_names(&s.boss_names);
        let boss = |n: &Ship| {
            let name = n.name.to_lowercase();
            bosses.iter().any(|b| name.contains(b))
        };
        match self.objective {
            Objective::Defense { .. } => match s.defense.target_order {
                DseDefenseOrder::ProtectAlly => {
                    // One shooting the hero this near first, so the hull doesn't drain into a
                    // repair; the current one kept.
                    let me = world.hero.as_ref()?.user_id;
                    let on_me =
                        |n: &Ship| n.fires_at(me) && distance(here, n.motion.at(now)) <= HERO_FIRST;
                    let current = (world.attacking.and_then(|id| world.ships.get(&id)))
                        .filter(|n| n.npc && !is_ally(n) && on_me(n))
                        .map(|n| n.user_id);
                    let (ally, at, _) = Self::ally(world, now)?;
                    (current.or_else(|| nearest_to(here, &on_me)))
                        .or_else(|| nearest_to(at, &|n| n.fires_at(ally)))
                }
                DseDefenseOrder::BossesFirst => nearest_to(here, &boss),
                DseDefenseOrder::Nearest => None,
            },
            Objective::KillTarget => match s.kill_target.target_order {
                DseBossOrder::TargetOnly => {
                    let npc = world.expedition.info.as_ref()?.condition_npc.to_string();
                    nearest_to(here, &|n| n.ship_type == npc).or_else(|| nearest_to(here, &boss))
                }
                DseBossOrder::Nearest => None,
            },
            Objective::KillAll => {
                let k = &s.kill_all;
                let storm = (k.target_order == DseDestroyAllOrder::MissileStormFirst
                    || k.boss_only)
                    .then(|| nearest_to(here, &is_storm))
                    .flatten();
                storm.or_else(|| k.boss_only.then(|| nearest_to(here, &boss)).flatten())
            }
            Objective::Unknown => None,
        }
    }

    /// The level type's radius; RSB on big targets of timed levels.
    fn fight_setup(&self, profile: &Profile) -> FightSetup {
        let s = &profile.deep_space_echoes;
        let timed = matches!(self.objective, Objective::KillTarget | Objective::KillAll);
        let radius_percent = match self.objective {
            Objective::Defense { .. } => Some(s.defense.radius_percent),
            Objective::KillTarget => Some(s.kill_target.radius_percent),
            Objective::KillAll => Some(s.kill_all.radius_percent),
            Objective::Unknown => None,
        };
        let tuning = FightTuning {
            radius_percent,
            rsb_min_hull: (timed && s.rsb_every_target).then_some(RSB_HULL),
            ..FightTuning::default()
        };
        FightSetup {
            tuning,
            ..FightSetup::default()
        }
    }

    /// Backing off to recharge the shield: 4,500 from the nearest Missile-Storm, on its side of the
    /// hero.
    fn hold(&self, world: &World, target: Option<i32>, now: Ms) -> Option<(i32, i32)> {
        if target.is_none() || !self.storm_charge {
            return None;
        }
        let here = world.hero_at(now)?;
        let storm = (world.ships.values())
            .filter(|n| is_storm(n))
            .map(|n| n.motion.at(now))
            .nearest(here, |&p| p)?;
        Some(along(storm, here, STORM_CHARGE_AWAY))
    }

    /// ISH-01 when a Missile-Storm fires at the hero; the storm charge latched or let go.
    fn after_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        _repairing: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        let s = &profile.deep_space_echoes;
        self.storm_charge = storm_charge(
            self.storm_charge,
            world,
            s.storm_shield_charge,
            self.objective,
        );
        let on = match self.objective {
            Objective::Defense { .. } => s.defense.insta_shield,
            Objective::KillTarget => s.kill_target.insta_shield,
            Objective::KillAll | Objective::Unknown => s.kill_all.insta_shield,
        };
        let Some(hero) = world.hero_id() else {
            return;
        };
        let fired = (world.ships.values()).any(|n| is_storm(n) && n.fires_at(hero));
        let ready = world.usable(ISH);
        if on && fired && ready && due(self.ish_at, ISH_GAP, now) {
            orders.use_items.push(ISH.to_owned());
            self.ish_at = Some(now);
            tracing::info!(
                "{}: Insta-shield up - a Missile-Storm is firing",
                Self::NAME
            );
        }
    }

    fn safety(&self, world: &World) -> bool {
        !Self::in_hall(world)
    }

    /// A new connection: the hall's state and a stop belonged to the last one.
    fn joined(&mut self) {
        self.clear_halt();
        (self.ship, self.activated, self.ships_forgotten) = (ShipStep::Open, 0, None);
        (
            self.action_at,
            self.entering_at,
            self.clicked,
            self.clicked_at,
        ) = (None, None, None, None);
        (
            self.reset_sent,
            self.permit_asked,
            self.key_buy,
            self.jump_wanted,
        ) = (None, None, None, 0);
        self.told_ship = false;
    }

    fn day(&self, _world: &World, _floor: &Floor) -> Option<Day> {
        Some(Day {
            name: "Deep Space Echoes",
            complete: self.halted.is_some(),
            resets_daily: true,
            ..Day::default()
        })
    }

    fn log_status(&self, profile: &Profile) -> bool {
        profile.deep_space_echoes.diagnostics
    }

    fn status(&self) -> Option<String> {
        self.status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ModuleKind;
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::Module;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{
        AssetCreateCommand, AssetType, AssetTypeModule, ExpeditionInfoCommand,
        ExpeditionJumpLevelInfoCommand, ExpeditionSelectedShipListCommand, ExpeditionShipCommand,
        ExpeditionShipListCommand, ExpeditionShowUiCommand, LegacyModule, Message,
        ShipCreateCommand, ShipInitializationCommand, UIType,
    };

    fn world(map: i32) -> World {
        with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map,
            x: 1000,
            y: 1000,
            factionId: 1,
            uridium: 1_000_000,
            ..Default::default()
        })
    }

    /// The hall with its ship selection where the hero is, and a challenge gate.
    fn hall() -> World {
        let mut world = world(HALL as i32);
        world.apply(
            &Message::AssetCreateCommand(AssetCreateCommand {
                assetId: 77,
                r#type: Some(Box::new(AssetTypeModule {
                    typeValue: AssetType::EXPEDITION_HOME,
                })),
                posX: 1000,
                posY: 1000,
                ..Default::default()
            }),
            0,
        );
        world.portals.insert(
            9,
            Portal {
                x: 1100,
                y: 1000,
                design: 301,
            },
        );
        world
    }

    fn info(world: &mut World, level: i32, victory: &str, npc: i32, now: Ms) {
        world.apply(
            &Message::ExpeditionInfoCommand(ExpeditionInfoCommand {
                curLevel: level,
                maxLevel: 50,
                victoryCondition: victory.into(),
                conditionNpcId: npc,
                ..Default::default()
            }),
            now,
        );
    }

    fn roster(world: &mut World, hangars: &[(i64, bool)], selected: bool, now: Ms) {
        let ships: Vec<_> = (hangars.iter())
            .map(|&(hangar, destroyed)| {
                Some(Box::new(ExpeditionShipCommand {
                    hangarId: hangar,
                    destroyed,
                    ..Default::default()
                }))
            })
            .collect();
        if selected {
            world.apply(
                &Message::ExpeditionSelectedShipListCommand(ExpeditionSelectedShipListCommand {
                    shipCommands: ships,
                    selectedHangarId: 0,
                }),
                now,
            );
        } else {
            world.apply(
                &Message::ExpeditionShipListCommand(ExpeditionShipListCommand {
                    shipCommands: ships,
                }),
                now,
            );
        }
    }

    fn profile(hangar: i64) -> Profile {
        let mut profile = Profile {
            module: ModuleKind::DeepSpaceEchoes,
            ..Profile::default()
        };
        profile.deep_space_echoes.ship_hangar = hangar;
        profile
    }

    fn tick(m: &mut DeepSpaceEchoes, world: &World, profile: &Profile, now: Ms) -> Orders {
        let mut orders = Orders::default();
        m.gate_floor(&Setup::default());
        m.tick(world, profile, now, &mut orders);
        orders
    }

    fn npc(world: &mut World, id: i32, kind: &str, name: &str, x: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                typeId: kind.into(),
                userName: name.into(),
                npc: true,
                x,
                y: 1000,
                ..Default::default()
            },
        );
    }

    #[test]
    fn a_levels_objective_is_its_winning_condition_text_key() {
        let of = |v| Objective::of(v, "", false);
        assert_eq!(of("window_dse_vic_con1"), Objective::KillAll);
        assert_eq!(of("window_dse_vic_con2"), Objective::KillTarget);
        assert_eq!(
            of("window_dse_vic_con3"),
            Objective::Defense { escort: false }
        );
        assert_eq!(
            of("window_dse_vic_con4"),
            Objective::Defense { escort: true }
        );
        assert_eq!(of(""), Objective::Unknown);
        assert_eq!(
            Objective::of("", "window_dse_fail_con2", false),
            Objective::Defense { escort: false }
        );
        assert_eq!(
            Objective::of("", "", true),
            Objective::Defense { escort: false }
        );
    }

    #[test]
    fn echo_chests_by_grade_and_restart_levels_by_the_reserve() {
        assert_eq!(chest_grade("ECHO_CHEST_GREEN"), Some(0));
        assert_eq!(chest_grade("echo-purple"), Some(2));
        assert_eq!(chest_grade("ECHO_LEGENDARY"), Some(3));
        assert_eq!(chest_grade("BONUS_BOX"), None);
        let offered = [(1, 0), (10, 5000), (20, 20_000)];
        assert_eq!(
            pick_restart(&offered, 15, 1_000_000, 100_000),
            Some(((10, 5000), false))
        );
        assert_eq!(
            pick_restart(&offered, 50, 1_000_000, 100_000),
            Some(((20, 20_000), false))
        );
        // Level 20 would cross the reserve: the lowest instead.
        assert_eq!(
            pick_restart(&offered, 50, 110_000, 100_000),
            Some(((1, 0), true))
        );
        assert_eq!(pick_restart(&[], 50, 0, 0), None);
    }

    #[test]
    fn booty_keys_and_the_expedition_messages_are_kept() {
        let mut w = world(HALL as i32);
        let legacy = |text: &str| {
            Message::LegacyModule(LegacyModule {
                message: text.into(),
            })
        };
        w.apply(&legacy("0|A|BKEG|3"), 0);
        w.apply(&legacy("0|A|BKER|0"), 0);
        assert_eq!(w.booty_keys.get("BKEG"), Some(&3));
        assert_eq!(w.booty_keys.get("BKER"), Some(&0));
        w.apply(
            &Message::ExpeditionShowUiCommand(ExpeditionShowUiCommand {
                r#type: UIType::TICKET,
                ..Default::default()
            }),
            5,
        );
        assert_eq!(w.expedition.ui, Some(("TICKET".into(), 5)));
        w.apply(
            &Message::ExpeditionJumpLevelInfoCommand(ExpeditionJumpLevelInfoCommand {
                levels: vec![1, 10],
                costs: vec![0, 5000],
            }),
            6,
        );
        assert_eq!(w.expedition.jump_levels, [(1, 0), (10, 5000)]);
    }

    #[test]
    fn from_x1_through_the_portal_into_the_hall() {
        let profile = profile(0);
        let mut m = DeepSpaceEchoes::new(1);
        let atlas = crate::game::atlas::Atlas::default();
        // Elsewhere: to X-1.
        assert_eq!(m.travel(&world(3), &profile, &atlas, 0), Some(1));
        let mut w = world(1);
        w.portals.insert(
            4,
            Portal {
                x: 1100,
                y: 1000,
                design: ENTRANCE,
            },
        );
        let orders = tick(&mut m, &w, &profile, 1000);
        assert!(orders.jump);
        assert_eq!(
            orders.expedition,
            [ExpeditionOrder::Info, ExpeditionOrder::Asset(4)]
        );
        assert_eq!(
            m.status(&profile).as_deref(),
            Some("Entering Deep Space Echoes gate")
        );
        // In the hall: no travel.
        assert_eq!(m.travel(&hall(), &profile, &atlas, 2000), None);
        assert!(!m.in_gate(&hall()));
    }

    #[test]
    fn the_chosen_ship_is_selected_and_flown_then_the_challenge_gate_clicked() {
        let mut w = hall();
        info(&mut w, 3, "window_dse_vic_con1", 0, 0);
        // None chosen: the roster loaded, then waited on.
        let mut m = DeepSpaceEchoes::new(1);
        let orders = tick(&mut m, &w, &profile(0), 0);
        assert_eq!(
            orders.expedition,
            [ExpeditionOrder::Asset(77), ExpeditionOrder::Ships]
        );
        roster(&mut w, &[(11, false), (12, false)], false, 100);
        tick(&mut m, &w, &profile(0), 2000);
        assert_eq!(
            m.status(&profile(0)).as_deref(),
            Some("Waiting for a ship to be chosen - pick one in Settings, 2 hangars loaded")
        );
        // Hangar 12 chosen: selected, then flown.
        let p = profile(12);
        let mut m = DeepSpaceEchoes::new(1);
        tick(&mut m, &w, &p, 0);
        let orders = tick(&mut m, &w, &p, 2000);
        assert_eq!(orders.expedition, [ExpeditionOrder::Select(vec![12])]);
        roster(&mut w, &[(12, false)], true, 2100);
        tick(&mut m, &w, &p, 4000);
        let orders = tick(&mut m, &w, &p, 6000);
        assert_eq!(orders.expedition, [ExpeditionOrder::Activate(12)]);
        // The challenge gate: clicked (and jumped), not again for 30 s.
        let orders = tick(&mut m, &w, &p, 8000);
        assert_eq!(orders.expedition, [ExpeditionOrder::Asset(9)]);
        assert!(orders.jump);
        assert_eq!(m.status(&p).as_deref(), Some("Entering level 3"));
        assert!(tick(&mut m, &w, &p, 20_000).expedition.is_empty());
        // Into a level: its map learned, the run counted.
        let inside = world(990);
        tick(&mut m, &inside, &p, 21_000);
        assert!(m.in_gate(&inside));
        assert!(m.daily(&inside).unwrap().mid_run);
    }

    #[test]
    fn a_ticket_prompt_buys_one_unless_past_the_reserve() {
        let mut w = hall();
        info(&mut w, 1, "", 0, 0);
        let ticket = Message::ExpeditionShowUiCommand(ExpeditionShowUiCommand {
            r#type: UIType::TICKET,
            ..Default::default()
        });
        w.apply(&ticket, 10);
        let mut m = DeepSpaceEchoes::new(1);
        let orders = tick(&mut m, &w, &profile(12), 100);
        assert_eq!(orders.expedition, [ExpeditionOrder::BuyTicket]);
        // Again, the reserve near: stopped, out of the hall.
        w.hero.as_mut().unwrap().uridium = 105_000;
        w.apply(&ticket, 3000);
        tick(&mut m, &w, &profile(12), 3000);
        let orders = tick(&mut m, &w, &profile(12), 5000);
        assert_eq!(orders.expedition, [ExpeditionOrder::Back]);
        assert_eq!(
            m.status(&profile(12)).as_deref(),
            Some("Stopped - Uridium reserve reached after 1 permits")
        );
        assert!(m.daily(&w).unwrap().complete);
    }

    #[test]
    fn farming_past_the_reset_level_resets_and_restarts_at_the_level_set() {
        let mut w = hall();
        info(&mut w, 41, "", 0, 0);
        let mut p = profile(12);
        p.deep_space_echoes.farm_restart_at_level = 10;
        let mut m = DeepSpaceEchoes::new(1);
        let orders = tick(&mut m, &w, &p, 1000);
        assert_eq!(
            orders.expedition,
            [ExpeditionOrder::Reset, ExpeditionOrder::Info]
        );
        w.apply(
            &Message::ExpeditionJumpLevelInfoCommand(ExpeditionJumpLevelInfoCommand {
                levels: vec![1, 5, 10, 15],
                costs: vec![0, 1000, 2000, 3000],
            }),
            2000,
        );
        let orders = tick(&mut m, &w, &p, 3000);
        assert_eq!(
            orders.expedition,
            [ExpeditionOrder::JumpTo(10), ExpeditionOrder::Info]
        );
        // Refused for want of a permit: one bought in the shop.
        let mut w = hall();
        info(&mut w, 41, "", 0, 0);
        let mut m = DeepSpaceEchoes::new(1);
        tick(&mut m, &w, &p, 1000);
        w.expedition.ticket = Some((false, 1500));
        m.kind_mut().reset = Some(Reset::FarmCeiling);
        let orders = tick(&mut m, &w, &p, 40_000);
        assert_eq!(orders.buy.as_deref(), Some(PERMIT));
        // Asked again until the shop says it's bought (a buy the shop dropped isn't one).
        let orders = tick(&mut m, &w, &p, 42_000);
        assert_eq!(orders.buy.as_deref(), Some(PERMIT));
        assert!(orders.expedition.is_empty());
        w.shop.bought.insert(PERMIT.into(), 43_000);
        let orders = tick(&mut m, &w, &p, 44_000);
        assert_eq!(orders.buy, None);
        assert_eq!(
            orders.expedition,
            [ExpeditionOrder::Reset, ExpeditionOrder::Info]
        );
        assert!(m.kind_mut().permit_bought);
        // Refused again: no second permit, the reset tried again in 30 min, and again after
        // without buying.
        w.expedition.ticket = Some((false, 45_000));
        m.kind_mut().reset = Some(Reset::FarmCeiling);
        let orders = tick(&mut m, &w, &p, 46_000);
        assert_eq!(orders.buy, None);
        assert_eq!(m.kind_mut().refused_until, Some(46_000 + REFUSED_WAIT));
        let orders = tick(&mut m, &w, &p, 46_000 + REFUSED_WAIT);
        assert_eq!(
            orders.expedition,
            [ExpeditionOrder::Reset, ExpeditionOrder::Info]
        );
        w.expedition.ticket = Some((false, 47_000 + REFUSED_WAIT));
        m.kind_mut().reset = Some(Reset::FarmCeiling);
        let orders = tick(&mut m, &w, &p, 48_000 + REFUSED_WAIT);
        assert_eq!(orders.buy, None);
        assert!(m.kind_mut().permit_asked.is_none());
        // It went through: in a level, the next refusal buys one again.
        tick(&mut m, &world(475), &p, 50_000 + REFUSED_WAIT);
        assert!(!m.kind_mut().permit_bought);
        // Never bought: given up after a minute, tried again in 30 min.
        let mut w = hall();
        info(&mut w, 41, "", 0, 0);
        let mut m = DeepSpaceEchoes::new(1);
        tick(&mut m, &w, &p, 1000);
        w.expedition.ticket = Some((false, 1500));
        m.kind_mut().reset = Some(Reset::FarmCeiling);
        tick(&mut m, &w, &p, 40_000);
        let orders = tick(&mut m, &w, &p, 100_000);
        assert_eq!(orders.buy, None);
        assert_eq!(m.kind_mut().refused_until, Some(100_000 + REFUSED_WAIT));
    }

    #[test]
    fn the_preferred_ship_is_flown_when_chosen_and_alive_else_the_first_living() {
        let mut w = hall();
        info(&mut w, 3, "", 0, 0);
        // Chosen already, hangar 11 flown: put away, the preferred 12 flown.
        w.apply(
            &Message::ExpeditionSelectedShipListCommand(ExpeditionSelectedShipListCommand {
                shipCommands: [11, 12]
                    .map(|hangar| {
                        Some(Box::new(ExpeditionShipCommand {
                            hangarId: hangar,
                            ..Default::default()
                        }))
                    })
                    .into(),
                selectedHangarId: 11,
            }),
            0,
        );
        let p = profile(12);
        let mut m = DeepSpaceEchoes::new(1);
        let mut sent = Vec::new();
        for now in (0..10).map(|i| i * 2000) {
            sent.extend(tick(&mut m, &w, &p, now).expedition);
        }
        assert_eq!(
            sent[..2],
            [ExpeditionOrder::Activate(0), ExpeditionOrder::Activate(12)]
        );
        // The preferred one destroyed: the first living chosen.
        assert_eq!(Dse::to_fly(&w, 12), 12);
        w.expedition.selected[1].destroyed = true;
        assert_eq!(Dse::to_fly(&w, 12), 11);
        assert_eq!(Dse::to_fly(&w, 0), 11);
    }

    #[test]
    fn the_leave_gate_is_learned_only_from_a_window_just_after_its_click() {
        let mut w = hall();
        info(&mut w, 3, "", 0, 0);
        let leave = Message::ExpeditionShowUiCommand(ExpeditionShowUiCommand {
            r#type: UIType::LEAVE,
            ..Default::default()
        });
        let p = profile(0);
        let mut m = DeepSpaceEchoes::new(1);
        let k = m.kind_mut();
        // Clicked long ago: the window's not its.
        (k.clicked, k.entering_at) = (Some(301), Some(0));
        w.apply(&leave, 20_000);
        tick(&mut m, &w, &p, 20_000);
        assert_eq!(m.kind_mut().leave_gate, None);
        assert_eq!(m.kind_mut().clicked, None);
        // Just clicked: learned.
        let k = m.kind_mut();
        (k.clicked, k.entering_at) = (Some(301), Some(30_000));
        w.apply(&leave, 31_000);
        tick(&mut m, &w, &p, 31_000);
        assert_eq!(m.kind_mut().leave_gate, Some(301));
    }

    #[test]
    fn a_stop_lasts_until_the_daily_reset_or_a_reconnect() {
        let mut w = hall();
        info(&mut w, 50, "", 0, 0);
        let mut p = profile(12);
        p.deep_space_echoes.mode = DseMode::Push;
        let mut m = DeepSpaceEchoes::new(1);
        let mut setup = Setup::default();
        let tick_at = |m: &mut DeepSpaceEchoes, w: &World, setup: &Setup, now| {
            let mut orders = Orders::default();
            m.gate_floor(setup);
            m.tick(w, &p, now, &mut orders);
        };
        tick_at(&mut m, &w, &setup, 1000);
        assert!(m.kind_mut().halted.is_some());
        tick_at(&mut m, &w, &setup, 3000);
        assert!(m.kind_mut().halted.is_some());
        // The next day, back at level 1.
        setup.next_reset += 24 * 3_600_000;
        info(&mut w, 1, "", 0, 4000);
        tick_at(&mut m, &w, &setup, 5000);
        assert!(m.kind_mut().halted.is_none());
        m.kind_mut().halted = Some("x".into());
        m.joined();
        assert!(m.kind_mut().halted.is_none());
    }

    #[test]
    fn push_stops_at_its_level_and_stays_in_the_hall_without_leave_when_done() {
        let mut w = hall();
        info(&mut w, 50, "", 0, 0);
        let mut p = profile(12);
        p.deep_space_echoes.mode = DseMode::Push;
        p.deep_space_echoes.leave_when_done = false;
        let mut m = DeepSpaceEchoes::new(1);
        let orders = tick(&mut m, &w, &p, 1000);
        assert!(orders.expedition.is_empty());
        assert_eq!(m.status(&p).as_deref(), Some("Stopped - Reached level 50"));
    }

    #[test]
    fn echo_chests_are_collected_with_a_key_held_and_a_key_bought_with_none() {
        let mut w = hall();
        info(&mut w, 1, "", 0, 0);
        w.apply(
            &Message::AddBoxCommand(orbiter_protocol::AddBoxCommand {
                hash: "c".into(),
                boxType: "ECHO_CHEST_BLUE".into(),
                x: 1500,
                y: 1000,
            }),
            0,
        );
        let mut p = profile(12);
        p.deep_space_echoes.auto_buy_keys = true;
        let mut m = DeepSpaceEchoes::new(1);
        let orders = tick(&mut m, &w, &p, 1000);
        assert_eq!(orders.buy.as_deref(), Some("resource_echo-key-blue"));
        assert_eq!(m.kind_mut().keys_bought, 0);
        // Bought: counted, and none asked for while its count's awaited.
        w.shop.bought.insert("resource_echo-key-blue".into(), 1500);
        assert_eq!(tick(&mut m, &w, &p, 2000).buy, None);
        assert_eq!(tick(&mut m, &w, &p, 4000).buy, None);
        assert_eq!(m.kind_mut().keys_bought, 1);
        // Its count not come in minutes: still none bought while the chest lies there.
        assert_eq!(tick(&mut m, &w, &p, 300_000).buy, None);
        assert_eq!(m.kind_mut().keys_bought, 1);
        w.booty_keys.insert("BKEB".into(), 1);
        let orders = tick(&mut m, &w, &p, 5000);
        assert!(orders.move_to.is_some() || orders.collect.is_some());
        assert_eq!(m.status(&p).as_deref(), Some("Collecting hall chests"));
    }

    #[test]
    fn inside_the_ally_is_never_fought_and_the_target_or_storm_comes_first() {
        let p = profile(12);
        let mut w = world(475);
        info(&mut w, 7, "window_dse_vic_con2", 418, 0);
        npc(&mut w, 20, "405", "-=[ Command Center ]=-", 1200);
        npc(&mut w, 21, "409", "-=[ Saimon ]=-", 1300);
        npc(&mut w, 22, "418", "-=[ Emperor Sibelon ]=-", 4000);
        let mut m = DeepSpaceEchoes::new(1);
        tick(&mut m, &w, &p, 0);
        let kind = m.kind_mut();
        assert_eq!(kind.skip_npcs(&w, &p, 0), [20]);
        assert_eq!(kind.target(&w, &p, &GATE, 0), Some(22));
        let tuning = kind.fight_setup(&p).tuning;
        assert_eq!(
            tuning,
            FightTuning {
                radius_percent: Some(100),
                rsb_min_hull: Some(RSB_HULL),
                radius: None,
                corner_radius: None,
            }
        );
        // Destroy all: the Missile-Storm first, ISH-01 when it fires at the hero.
        info(&mut w, 8, "window_dse_vic_con1", 0, 0);
        npc(&mut w, 23, "407", "-=[ Missile-Storm ]=-", 5000);
        w.ships.get_mut(&23).unwrap().laser_target = Some(1);
        w.menu.insert(
            ISH.into(),
            crate::game::world::MenuItem {
                available: true,
                activatable: true,
                ..Default::default()
            },
        );
        let orders = tick(&mut m, &w, &p, 1000);
        assert_eq!(orders.use_items, [ISH]);
        assert_eq!(m.kind_mut().target(&w, &p, &GATE, 1000), Some(23));
        assert!(
            m.status(&p)
                .unwrap()
                .starts_with("L8 (0 cleared) - destroy all: 3 NPCs")
        );
        // Defense: the one on the ally.
        info(&mut w, 9, "window_dse_vic_con3", 0, 0);
        w.ships.get_mut(&21).unwrap().laser_target = Some(20);
        tick(&mut m, &w, &p, 2000);
        assert_eq!(m.kind_mut().target(&w, &p, &GATE, 2000), Some(21));
        assert_eq!(
            m.kind_mut().fight_setup(&p).tuning,
            FightTuning {
                radius_percent: Some(70),
                rsb_min_hull: None,
                radius: None,
                corner_radius: None,
            }
        );
        // One shooting the hero within 800 first; farther, the one on the ally.
        npc(&mut w, 24, "409", "-=[ Saimon ]=-", 1700);
        w.ships.get_mut(&24).unwrap().laser_target = Some(1);
        assert_eq!(m.kind_mut().target(&w, &p, &GATE, 2000), Some(24));
        w.ships.get_mut(&24).unwrap().motion = crate::game::world::Motion::still(1900, 1000);
        assert_eq!(m.kind_mut().target(&w, &p, &GATE, 2000), Some(21));
    }

    #[test]
    fn protect_ally_fights_attackers_on_the_hero_close_by_first() {
        let p = profile(12);
        let mut w = world(475);
        info(&mut w, 9, "window_dse_vic_con3", 0, 0);
        npc(&mut w, 20, "405", "-=[ Command Center ]=-", 1200);
        npc(&mut w, 21, "409", "-=[ Saimon ]=-", 1300);
        npc(&mut w, 24, "409", "-=[ Saimon ]=-", 1600);
        npc(&mut w, 25, "409", "-=[ Saimon ]=-", 2000);
        w.ships.get_mut(&21).unwrap().laser_target = Some(20);
        w.ships.get_mut(&25).unwrap().laser_target = Some(1);
        let mut m = DeepSpaceEchoes::new(1);
        tick(&mut m, &w, &p, 0);
        // 1,000 off: the one on the ally.
        assert_eq!(m.kind_mut().target(&w, &p, &GATE, 0), Some(21));
        // 600 off, on the hero: first.
        w.ships.get_mut(&24).unwrap().laser_target = Some(1);
        assert_eq!(m.kind_mut().target(&w, &p, &GATE, 0), Some(24));
    }

    #[test]
    fn the_ship_backs_off_from_the_storms_to_recharge_its_shield() {
        let mut p = profile(12);
        p.deep_space_echoes.storm_shield_charge = true;
        let mut w = world(475);
        info(&mut w, 8, "window_dse_vic_con1", 0, 0);
        npc(&mut w, 23, "407", "-=[ Missile-Storm ]=-", 5000);
        w.attacking = Some(23);
        let shield = |w: &mut World, share: i32| {
            let hero = w.hero.as_mut().unwrap();
            (hero.shield, hero.shield_max) = (share, 100);
        };
        let mut m = DeepSpaceEchoes::new(1);
        shield(&mut w, 50);
        tick(&mut m, &w, &p, 0);
        assert_eq!(m.kind_mut().hold(&w, Some(23), 0), None);
        // Below 25 %: 4,500 from the storm, past the hero; until 80 %.
        shield(&mut w, 20);
        tick(&mut m, &w, &p, 1000);
        assert_eq!(m.kind_mut().hold(&w, Some(23), 1000), Some((500, 1000)));
        shield(&mut w, 60);
        tick(&mut m, &w, &p, 2000);
        assert_eq!(m.kind_mut().hold(&w, Some(23), 2000), Some((500, 1000)));
        shield(&mut w, 80);
        tick(&mut m, &w, &p, 3000);
        assert_eq!(m.kind_mut().hold(&w, Some(23), 3000), None);
        // Off: never.
        p.deep_space_echoes.storm_shield_charge = false;
        shield(&mut w, 10);
        tick(&mut m, &w, &p, 4000);
        assert_eq!(m.kind_mut().hold(&w, Some(23), 4000), None);
    }
}
