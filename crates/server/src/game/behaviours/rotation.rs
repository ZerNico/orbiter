//! Auto Rotation: every 2 s an account following a running plan
//! checks its rules top to bottom, and the first due one (an event on, the urgent quest offered,
//! galaxy gates) has the account run that rule's profile and module; prime time comes before
//! every rule, and with nothing due the account farms. A switch is only made at a safe moment:
//! never inside a gate, not while repairing, not before the minimum stay, a fight finished first
//! up to a while. It's temporary, never saved: the fleet puts it over the event's profile, the
//! schedule's hour and the account's own (see `fleet::resolve`), so when it ends the account is
//! back on what the schedule says for the hour.
//!
//! Gate rules (a rule kind with a `gate_key`) are due while the account's gate availability
//! has their gate open; while one is on, the rotation owns that gate (`owns`), its module's own
//! "no attempts" action skipped. A gate module that's done for the day is remembered so after
//! it's been running 45 s.
//!
//! A gate rule whose module runs without the gate being entered for the plan's while is given up
//! for a while.
//!
//! Prime time and Farming each may fly another ship (a hangar) on another profile, whose Auto
//! Loadout brings its gear; the hangar is changed by the fleet's logout path. A !primetime or
//! !farming (a button) holds that mode over the window and the
//! rules for the plan's hold, with or without a plan running. The Scheduler keeps deciding when
//! the account is online; this decides what runs then.

use crate::api::{
    AccountRotation, GateAvailability, GateSource, KristallonApotheosisSettings, ModeTarget,
    ModuleKind, RotationMode, RotationPlan, RotationRule, RotationView, RuleKind, RuleStatus,
    ShipCommand, named,
};
use crate::clock::{hhmm, in_window, parse_time};
use crate::game::bot::FleetAsk;
use crate::game::gates;
use crate::game::modules::gate::Daily;
use crate::game::modules::gate::GateExit;
use crate::game::world::{Ms, World, due, secs};
use crate::schedule::DAYS;

/// How often it looks.
pub const EVERY: Ms = 2000;
/// A hangar switch asked for again after this long, while not done.
const HANGAR_ASK_GAP: Ms = 60_000;
/// A ship activated docked is asked for again after this long, while not done.
const ACTIVATE_GAP: Ms = 12_000;
/// With nothing applied yet, a rule whose event info hasn't come is waited for this long after
/// joining, before a rule below it is chosen (the target is kept over a relog).
const INFO_GRACE: Ms = 10_000;
/// Who asks a galaxy gate run to leave.
const GATE_EXIT: &str = "Auto Rotation";
/// A gate module running this long, done for the day, is remembered so.
const DAILY_WATCH: Ms = 45_000;
/// A gate done that doesn't wait for the daily reset is looked at again after this with no plan
/// running (the plan's retry time, by default).
const RETRY_AFTER_MIN: u32 = 60;
/// A minute, in ms.
const MIN: i64 = 60_000;
/// The NPC event Curcubitors is (its text key).
const CURCUBITOR: &str = "curcubitor";

/// The spin sale known from gate info younger than this.
const DISCOUNT_STALE: Ms = 30 * 60_000;
/// No event schedule on a new connection: an event gate's rule waits this long for it.
const SCHEDULE_WAIT: Ms = 60_000;
/// While the spin sale isn't known, the gate window is asked this often.
const DISCOUNT_ASK: Ms = 60_000;
/// A rule's status while the spin sale isn't known.
const DISCOUNT_UNKNOWN: &str = "not due (gate discount not known yet - asked the server)";

/// What the rotation reads besides the world, from the fleet: the plan if one is chosen and
/// started (and found), the account's choice, the profiles there are, the hangar flown, the
/// account's hangars and whether a hangar switch failed lately (not asked for again yet); the
/// account's gate availability, the wall clock (Unix ms), this machine's local time (the fleet
/// reads the clock; the game doesn't) and the next daily reset.
#[derive(Clone, Debug, Default)]
pub struct Setup {
    pub plan: Option<RotationPlan>,
    pub account: AccountRotation,
    pub profiles: Vec<String>,
    pub active_hangar: Option<i64>,
    pub hangars: Vec<i64>,
    /// The ship in each hangar (its loot id), to find it in the game's own roster.
    pub hangar_ships: Vec<(i64, String)>,
    pub hangar_failed: bool,
    pub gates: GateAvailability,
    pub wall: i64,
    pub local: chrono::NaiveDateTime,
    pub next_reset: i64,
    /// The phases of the Kristallon Apotheosis taken part in, as the running profile's module
    /// settings say.
    pub apotheosis: KristallonApotheosisSettings,
    /// The !primetime / !farming last given, and how long it holds (the chosen plan's, running
    /// or not; else 240 min).
    pub command: Option<ShipCommand>,
    pub command_hold_min: u32,
}

impl Setup {
    /// The running plan's rules that are on.
    fn enabled_rules(&self) -> impl Iterator<Item = &RotationRule> {
        (self.plan.iter().flat_map(|p| &p.rules)).filter(|r| r.enabled)
    }

    /// A running plan has a rule on: the Event Config Changer keeps quiet (any rule but
    /// the gates').
    pub fn owns_events(&self) -> bool {
        self.enabled_rules().any(|r| !r.kind.is_gate())
    }

    /// A running plan has the rule for gate `key` on (`owns`): its module leaves what's next to
    /// the rotation when the gate's out.
    pub fn owns(&self, key: &str) -> bool {
        self.enabled_rules()
            .any(|r| r.kind.owner_key() == Some(key))
    }

    /// A running plan wants to know about the world boss.
    pub fn wants_boss(&self) -> bool {
        self.enabled_rules().any(|r| r.kind == RuleKind::WorldBoss)
    }

    /// Why `wanted`'s ship can't be flown now, if it isn't the one flown: not the account's,
    /// or its switch failed lately. Its profile is run anyway then.
    fn hangar_out_of_reach(&self, wanted: &Target) -> Option<String> {
        let hangar = wanted.hangar?;
        let active = self.active_hangar?;
        if hangar == active {
            None
        } else if !self.hangars.is_empty() && !self.hangars.contains(&hangar) {
            Some(format!("hangar {hangar} isn't one of this account's"))
        } else if self.hangar_failed {
            Some(format!(
                "hangar {hangar} was not reached - the account is in {active}; trying again later"
            ))
        } else {
            None
        }
    }
}

/// A time of the week: the day (Monday 0) and the minute of it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Clock {
    pub day: u8,
    pub minute: u32,
}

impl Clock {
    /// The time of the week `now` (local time) is.
    pub fn of(now: chrono::NaiveDateTime) -> Self {
        use chrono::{Datelike, Timelike};
        Self {
            day: now.weekday().num_days_from_monday() as u8,
            minute: now.hour() * 60 + now.minute(),
        }
    }

    /// `hours` later (or earlier): the server's clock from this one.
    pub fn shifted(self, hours: i32) -> Self {
        let week = 7 * 24 * 60;
        let at = (i64::from(self.day) * 24 * 60 + i64::from(self.minute) + i64::from(hours) * 60)
            .rem_euclid(week);
        Self {
            day: (at / (24 * 60)) as u8,
            minute: (at % (24 * 60)) as u32,
        }
    }

    /// `HH:MM`, `secs` from now.
    fn at(self, secs: Ms) -> String {
        hhmm(((u64::from(self.minute) + secs.div_ceil(60)) % (24 * 60)) as u32)
    }
}

/// The prime-time window, if the plan has one: both ends set and apart (`Window`).
pub fn window(plan: &RotationPlan) -> Option<(u32, u32)> {
    let from = parse_time(&plan.prime_time_from)?;
    let to = parse_time(&plan.prime_time_to)?;
    (from != to).then_some((from, to))
}

impl RotationMode {
    fn name(self) -> &'static str {
        match self {
            Self::PrimeTime => "Prime time",
            Self::Farming => "Farming",
        }
    }

    /// Its command, like `!primetime`.
    pub fn command(self) -> &'static str {
        match self {
            Self::PrimeTime => "!primetime",
            Self::Farming => "!farming",
        }
    }
}

/// What decides: prime time's window first, before every rule; then a
/// due rule; Farming otherwise. `None`: the rules.
pub fn mode(plan: &RotationPlan, server: Clock, rule_due: bool) -> Option<(RotationMode, String)> {
    if let Some(w) = window(plan)
        && in_window(server.minute, w)
    {
        let why = format!("prime time {}–{} server time", hhmm(w.0), hhmm(w.1));
        return Some((RotationMode::PrimeTime, why));
    }
    (!rule_due).then(|| (RotationMode::Farming, "nothing due".to_owned()))
}

/// What the fleet runs the account on (`Target`): a rule's profile and module, or a mode's
/// ship; unset parts are left to the event's, the hour's or the account's own.
#[derive(Clone, Debug, PartialEq)]
pub struct Target {
    pub profile: Option<String>,
    pub module: Option<ModuleKind>,
    pub hangar: Option<i64>,
    pub reason: String,
    pub rule: Option<RuleKind>,
    pub mode: Option<RotationMode>,
    /// A mode a !primetime / !farming holds.
    pub by_command: bool,
}

impl Target {
    /// The same switch, whatever the reason says.
    fn same(&self, other: &Self) -> bool {
        (
            &self.profile,
            self.module,
            self.hangar,
            self.rule,
            self.mode,
        ) == (
            &other.profile,
            other.module,
            other.hangar,
            other.rule,
            other.mode,
        )
    }

    fn describe(&self) -> String {
        let what = match (&self.profile, self.mode) {
            (Some(p), _) => format!("'{p}'"),
            (None, Some(RotationMode::Farming)) => "the usual profile".to_owned(),
            (None, _) => "the current profile".to_owned(),
        };
        let module = self
            .module
            .map(|m| format!(", {}", m.name()))
            .unwrap_or_default();
        format!("{what}{module} ({})", self.reason)
    }
}

/// The event the server's schedule names a gate kind's by: the kinds that open only while it runs.
fn scheduled_event(kind: RuleKind) -> Option<&'static str> {
    Some(match kind {
        RuleKind::VoyagersAscent => "Voyagers",
        RuleKind::TrinityTrials => "TrinityTrials",
        RuleKind::GauntletOfPlutus => "GauntletOfPlutus",
        RuleKind::DeepSpaceEchoes => "Expedition",
        RuleKind::VortexOfGreed => "StrikeAndExit",
        RuleKind::GalaxyTrek => "SpaceSearch",
        RuleKind::FiestaGate => "Birthday2025",
        _ => return None,
    })
}

/// Why a kind isn't on now, and whether that's only its info not known yet (kept selected
/// then, if it's the one running). `urgent`: what the Urgent quest says;
/// `local`: this clock, for when a gate opens.
fn availability(
    kind: RuleKind,
    world: &World,
    setup: &Setup,
    now: Ms,
    urgent: &Result<(), String>,
    local: Clock,
) -> Result<(), (String, bool)> {
    // Mimesis Mutiny only while its event runs, then as a gate.
    if kind == RuleKind::MimesisMutiny && !world.escort.active(now) {
        return Err(("not active".to_owned(), false));
    }
    // An event gate only while the server's schedule says its event runs; none yet on this
    // connection, waited for a minute (its gate isn't known to be open), then gone by its
    // availability.
    if let Some(event) = scheduled_event(kind) {
        match &world.schedule {
            Some(schedule) if !schedule.running(event, now) => {
                return Err(("not active".to_owned(), false));
            }
            None if now < world.map_since + SCHEDULE_WAIT => {
                return Err(("waiting for the event list".to_owned(), true));
            }
            _ => {}
        }
    }
    if let Some(key) = kind.gate_key() {
        return match setup.gates.out(key, setup.wall) {
            None => Ok(()),
            Some(out) => {
                let secs = (out.until - setup.wall).max(0) as Ms / 1000;
                Err((
                    format!("open {} ({})", local.at(secs), out.source.note()),
                    false,
                ))
            }
        };
    }
    let event = |key: Option<&str>| match world.npc_event {
        None => Err(("no event info".to_owned(), true)),
        Some(_) if key.is_some() && world.npc_event_key.as_deref() != key => {
            Err(("another event running".to_owned(), false))
        }
        on if World::event_on(on) => Ok(()),
        Some(_) => Err(("not active".to_owned(), false)),
    };
    match kind {
        RuleKind::UrgentQuest => urgent.clone().map_err(|why| (why, false)),
        RuleKind::Curcubitors => event(Some(CURCUBITOR)),
        RuleKind::NpcEvent => event(None),
        RuleKind::AgatusEvent => match world.agatus_event {
            on if World::event_on(on) => Ok(()),
            on => Err(("not active".to_owned(), on.is_none())),
        },
        RuleKind::WorldBoss if world.boss_on(now) => Ok(()),
        RuleKind::WorldBoss => Err(("not active".to_owned(), !world.boss.raid_info)),
        RuleKind::KristallonApotheosis => apotheosis(world, &setup.apotheosis, now),
        // Always: an enabled gate rule wins whenever it comes first.
        RuleKind::GalaxyGates => Ok(()),
        // Gate kinds are answered by the gate availability above.
        RuleKind::VortexOfTerror
        | RuleKind::TrinityTrials
        | RuleKind::VoyagersAscent
        | RuleKind::GauntletOfPlutus
        | RuleKind::GalaxyTrek
        | RuleKind::MimesisMutiny
        | RuleKind::DeepSpaceEchoes
        | RuleKind::VortexOfGreed
        | RuleKind::DailyQuests
        | RuleKind::FiestaGate => {
            unreachable!("a gate kind")
        }
        #[cfg(test)]
        RuleKind::TestGate => unreachable!("a gate kind"),
    }
}

/// Why the Kristallon Apotheosis isn't on now: no info or stale info (kept selected), between
/// rounds, its phase over, or a phase not taken part in.
fn apotheosis(
    world: &World,
    taking_part: &KristallonApotheosisSettings,
    now: Ms,
) -> Result<(), (String, bool)> {
    use crate::game::world::ApotheosisPhase as Phase;
    let Some(a) = &world.apotheosis else {
        return Err(("no event info".to_owned(), true));
    };
    let not = |why: &str| Err((why.to_owned(), false));
    if !a.fresh(now) {
        return Err(("waiting for current event info".to_owned(), true));
    }
    match a.phase {
        Phase::Waiting => not("waiting for next round"),
        _ if a.countdown(now) == 0 => not("phase ended"),
        Phase::Collecting if !taking_part.farm_points => not("not participating in this phase"),
        Phase::Boss if !taking_part.enter_boss => not("not participating in this phase"),
        Phase::Collecting | Phase::Boss => Ok(()),
    }
}

/// Why a rule's days rule it out now.
fn days_reason(rule: &RotationRule, server: Clock) -> Option<String> {
    if rule.days.is_empty() || rule.days.contains(&server.day) {
        return None;
    }
    let today = DAYS[usize::from(server.day % 7)];
    let mut days = rule.days.clone();
    days.sort_unstable();
    Some(if days == [5, 6] {
        format!("not a weekend day - server day is {today}")
    } else {
        let names: Vec<&str> = days.iter().map(|&d| DAYS[usize::from(d % 7)]).collect();
        format!(
            "not one of its days ({}) - server day is {today}",
            names.join(", ")
        )
    })
}

/// Whether the galaxy gate spins are on sale: none while the gate info
/// hasn't come or is stale.
fn spin_sale(world: &World, now: Ms) -> Option<bool> {
    let at = world.gg.info_at?;
    (now.saturating_sub(at) <= DISCOUNT_STALE).then_some(world.gg.sale)
}

/// The rules' turn.
#[derive(Debug, Default)]
pub struct Selection {
    /// The first due rule's target.
    pub target: Option<Target>,
    /// Each rule's status.
    pub rules: Vec<RuleStatus>,
    /// A rule above the target (or, none due, any) is out only for its event info not known yet.
    pub info_missing: bool,
    /// A rule waits on the spin sale not known.
    pub sale_unknown: bool,
    /// The target's rule (its index in `rules`), unless kept only for its event info.
    pub selected: Option<usize>,
}

/// The rules' turn. `applied`: what runs now (a rule whose event info is missing
/// stays selected).
pub fn select(
    plan: &RotationPlan,
    setup: &Setup,
    world: &World,
    now: Ms,
    server: Clock,
    urgent: &Result<(), String>,
    applied: Option<&Target>,
) -> Selection {
    let mut turn = Selection::default();
    let local = server.shifted(-plan.server_offset_h);
    for rule in &plan.rules {
        let kind = rule.kind;
        let profile = named(&rule.profile).map(str::to_owned);
        let module = kind.module().or(rule.module);
        let status = if !rule.enabled {
            "disabled".to_owned()
        } else if kind.is_event() && profile.is_none() && module.is_none() {
            "no profile or module set".to_owned()
        } else if let Some(p) = profile.as_ref().filter(|p| !setup.profiles.contains(p)) {
            format!("skipped: profile '{p}' not found - set it up there first")
        } else if let Some(why) = days_reason(rule, server) {
            format!("not due ({why})")
        } else if rule.gate_discount
            && let sale = spin_sale(world, now)
            && sale != Some(true)
        {
            if sale.is_none() {
                turn.sale_unknown = true;
                DISCOUNT_UNKNOWN.to_owned()
            } else {
                "not due (no gate discount)".to_owned()
            }
        } else {
            // Ok: why it's due, and whether it's only kept for its event info.
            let reason = match availability(kind, world, setup, now, urgent, local) {
                Ok(()) if kind == RuleKind::UrgentQuest => {
                    Ok(("Urgent quest due".to_owned(), false))
                }
                Ok(()) if kind == RuleKind::GalaxyGates || kind.is_gate() => {
                    Ok((format!("{} open", kind.label()), false))
                }
                Ok(()) => Ok((format!("{} active", kind.label()), false)),
                Err((_, true)) if applied.is_some_and(|t| t.rule == Some(kind)) => Ok((
                    format!("{} - waiting for current event info", kind.label()),
                    true,
                )),
                Err((why, missing)) => {
                    turn.info_missing |= missing && turn.target.is_none();
                    Err(why)
                }
            };
            match reason {
                Err(why) => format!("not due ({why})"),
                Ok((reason, keeping)) => match &turn.target {
                    Some(first) => format!(
                        "due - after {}",
                        first.rule.map_or("another rule", RuleKind::label)
                    ),
                    None => {
                        turn.target = Some(Target {
                            profile: profile.filter(|_| kind != RuleKind::UrgentQuest),
                            module: module.filter(|_| kind != RuleKind::UrgentQuest),
                            hangar: None,
                            reason,
                            rule: Some(kind),
                            mode: None,
                            by_command: false,
                        });
                        if keeping {
                            "waiting for current event info - keeping selected".to_owned()
                        } else {
                            turn.selected = Some(turn.rules.len());
                            "due - selected".to_owned()
                        }
                    }
                },
            }
        };
        turn.rules.push(RuleStatus { kind, status });
    }
    turn
}

/// A mode's target: the account's ship for it, else the plan's config.
fn mode_target(
    plan: &RotationPlan,
    account: &AccountRotation,
    (mode, why): (RotationMode, String),
    by_command: bool,
) -> Target {
    let (ship, config): (&ModeTarget, _) = match mode {
        RotationMode::PrimeTime => (&account.prime_time, &plan.prime_time_profile),
        RotationMode::Farming => (&account.farming, &plan.default_profile),
    };
    Target {
        profile: named(&ship.profile)
            .or_else(|| named(config))
            .map(str::to_owned),
        module: plan
            .default_module
            .filter(|_| mode == RotationMode::Farming),
        hangar: ship.hangar.map(i64::from),
        reason: why,
        rule: None,
        mode: Some(mode),
        by_command,
    }
}

/// What has the ship besides the module, from the bot's tick: a behaviour in
/// the module's place, the module's own hold, the safety repairing.
#[derive(Clone, Debug, Default)]
pub struct Holds {
    pub temporal: Option<&'static str>,
    pub switch: Option<String>,
    pub repairing: bool,
}

/// What may hold a switch besides the rotation's own timing: the world and the bot's holds;
/// and what a gate run under way lets finish first: the gate, or a gate
/// module mid-run.
/// `current`: the profile and module running.
struct Floor<'a> {
    world: &'a World,
    current: &'a str,
    module: ModuleKind,
    holds: Holds,
    finishing: Option<&'static str>,
}

/// The tick's time, clock and outputs, passed on to what switches.
struct Turn<'a> {
    now: Ms,
    clock: Clock,
    gate_exit: &'a mut GateExit,
    ask: &'a mut Vec<FleetAsk>,
}

/// A gate entered as an instance: the enter-within timer runs for its rule. Every gate kind
/// but Galaxy Trek Dailies' and Daily Quests', which have no instance of their own.
fn has_instance(kind: RuleKind) -> bool {
    kind.is_gate() && !matches!(kind, RuleKind::GalaxyTrek | RuleKind::DailyQuests)
}

/// The enter-within timer of a gate rule: the time its module ran without the gate entered.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Entry {
    rule: RuleKind,
    entered: bool,
    used: Ms,
    since: Option<Ms>,
}

/// The account's Auto Rotation, in the bot's crew.
#[derive(Default)]
pub struct Rotation {
    last: Option<Ms>,
    /// What the fleet was last asked to run (none: nothing over the schedule), and when.
    applied: Option<Target>,
    switched_at: Option<Ms>,
    /// The target waiting for a safe moment, and since when (this clock's `HH:MM`).
    waiting: Option<(Target, String)>,
    fight_since: Option<Ms>,
    hangar_asked: Option<(i64, Ms)>,
    exit_asked: bool,
    /// The ship flown was looked at on startup.
    aligned: bool,
    /// The first tick on this connection.
    joined_at: Option<Ms>,
    /// Why the Urgent quest may not take the ship now; none: it may.
    refusal: Option<String>,
    /// The gate module watched for its day, and since when.
    daily_since: Option<(&'static str, Ms)>,
    entry: Option<Entry>,
    /// The ship to activate docked (sent with the bot's orders), the hangar asked for so and
    /// when, and one whose activation was refused (the logout switch then).
    activate: Option<i64>,
    activate_asked: Option<(i64, Ms)>,
    in_place_refused: Option<i64>,
    /// The command last seen (its time), the one applied (for a hold of 0) and the one that
    /// expired; and, with no plan running, what that said.
    command_seen: Option<i64>,
    command_applied: Option<i64>,
    command_expired: Option<i64>,
    expired_note: Option<String>,
    view: Option<RotationView>,
    /// The gate window asked for its spin sale (when), and an ask to send with the bot's orders.
    sale_asked: Option<Ms>,
    ask_sale: bool,
}

impl Rotation {
    /// A new connection: event info waited for afresh.
    pub fn joined(&mut self) {
        self.joined_at = None;
    }

    /// The gate window to ask for its spin sale, once.
    pub fn take_sale_ask(&mut self) -> bool {
        std::mem::take(&mut self.ask_sale)
    }

    /// The ship to activate docked, once.
    pub fn take_activate(&mut self) -> Option<i64> {
        self.activate.take()
    }

    /// Why the Urgent quest may not take the ship: a running plan where its rule didn't win.
    pub fn urgent_refusal(&self) -> Option<&str> {
        self.refusal.as_deref()
    }

    /// A tick every [`EVERY`]: what's due, and a switch to it when it's safe. `current`: the
    /// profile and module running, and its day if it's a gate module with one; `urgent`:
    /// whether the Urgent quest wants the ship, or why not; `holds`: what else has the ship.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        setup: &Setup,
        world: &World,
        (current, module): (&str, ModuleKind),
        daily: Option<&Daily>,
        urgent: &Result<(), String>,
        holds: Holds,
        now: Ms,
        clock: impl FnOnce() -> Clock,
        gate_exit: &mut GateExit,
        ask: &mut Vec<FleetAsk>,
    ) {
        if !due(self.last, EVERY, now) {
            return;
        }
        self.last = Some(now);
        let joined_at = *self.joined_at.get_or_insert(now);
        let clock = clock();
        self.record_daily(setup, daily, now, ask);
        self.align(setup, current, ask);
        let offset = setup.plan.as_ref().map_or(0, |p| p.server_offset_h);
        let held = self.command(setup, clock.shifted(offset), ask);
        let in_gate = world.in_galaxy_gate();
        let floor = Floor {
            world,
            current,
            module,
            holds,
            finishing: if in_gate {
                Some("the gate")
            } else {
                daily.filter(|d| d.mid_run).map(|d| d.name)
            },
        };
        let Some(plan) = &setup.plan else {
            let mut turn = Turn {
                now,
                clock,
                gate_exit,
                ask,
            };
            self.off(setup, floor, held, &mut turn);
            return;
        };
        let server = clock.shifted(plan.server_offset_h);
        let Selection {
            target: rule,
            mut rules,
            info_missing,
            sale_unknown,
            selected,
        } = select(
            plan,
            setup,
            world,
            now,
            server,
            urgent,
            self.applied.as_ref(),
        );
        // A rule waits on the spin sale not known: the gate window is asked (`refresh`).
        if sale_unknown && due(self.sale_asked, DISCOUNT_ASK, now) {
            self.sale_asked = Some(now);
            self.ask_sale = true;
        }
        // A held command first: a !farming with a rule due
        // lets the rules run; otherwise its mode, by command.
        let (decision, by_command) = match held {
            Some((RotationMode::Farming, _)) if rule.is_some() => (None, false),
            Some(d) => (Some(d), true),
            None => (mode(plan, server, rule.is_some()), false),
        };
        // Just joined with nothing applied: an event's info not come yet is waited for a while,
        // not passed over for a rule below it (that would then hold the minimum stay).
        let waiting_info = info_missing
            && self.applied.is_none()
            && now < joined_at + INFO_GRACE
            && decision
                .as_ref()
                .is_none_or(|(mode, _)| *mode != RotationMode::PrimeTime);
        let urgent_won = decision.is_none()
            && rule
                .as_ref()
                .is_some_and(|t| t.rule == Some(RuleKind::UrgentQuest));
        let wanted = match (decision, rule) {
            (None, Some(rule)) => rule,
            (Some((mode, why)), _) => {
                if let Some(r) = selected.map(|i| &mut rules[i]) {
                    r.status = if by_command {
                        format!("due - waiting: {} holds", mode.command())
                    } else {
                        "due - waiting: prime time".to_owned()
                    };
                }
                mode_target(plan, &setup.account, (mode, why), by_command)
            }
            (None, None) => unreachable!("Farming when no rule is due"),
        };
        // The Urgent quest's turn: governed only while the plan's rule for it
        // is on; otherwise the Urgent quest acts on its own.
        let urgent_rule = setup
            .enabled_rules()
            .find(|r| r.kind == RuleKind::UrgentQuest);
        self.refusal =
            (!urgent_won && urgent_rule.is_some()).then(|| match (&wanted.mode, &wanted.rule) {
                (Some(mode), _) if wanted.by_command => {
                    format!("Auto Rotation: {} holds", mode.command())
                }
                (Some(RotationMode::PrimeTime), _) => {
                    "Auto Rotation: prime time comes first".to_owned()
                }
                (_, Some(kind)) => format!("Auto Rotation: {} comes first", kind.label()),
                _ => {
                    let status = (rules.iter())
                        .find(|r| r.kind == RuleKind::UrgentQuest)
                        .map_or("is not due", |r| r.status.as_str());
                    format!("Auto Rotation: Urgent quest {status}")
                }
            });
        let line = if waiting_info {
            self.refusal = Some("Auto Rotation: waiting for event info".to_owned());
            self.waiting = None;
            self.pause_entry(now);
            "Waiting for event info before choosing".to_owned()
        } else if urgent_won {
            // It only clears the floor: the Urgent quest takes the ship on what runs.
            self.release_exit(gate_exit);
            self.waiting = None;
            self.pause_entry(now);
            format!("Urgent quest due - the Urgent quest behaviour takes the ship on '{current}'")
        } else {
            let want = wanted.clone();
            let mut turn = Turn {
                now,
                clock,
                gate_exit,
                ask,
            };
            let line = self.apply(plan, setup, floor, wanted, &mut turn);
            // The target in place, whatever it is (after the switch is done): a mode's or a
            // rule without an instance resets the timer, so its rule applied anew counts again.
            let in_place = self.waiting.is_none() && self.applied.as_ref() == Some(&want);
            if in_place {
                self.enter_within(plan, setup, world, module, daily, now, ask);
            } else {
                self.pause_entry(now);
            }
            line
        };
        if self.changed(&line) && plan.log_status {
            tracing::info!("auto rotation: {line}");
        }
        self.report(Some(RotationView { line, rules }), ask);
    }

    /// To `wanted`: nothing to do if it's in place, else a switch when it's safe. What it's at.
    fn apply(
        &mut self,
        plan: &RotationPlan,
        setup: &Setup,
        floor: Floor,
        wanted: Target,
        turn: &mut Turn,
    ) -> String {
        let in_place = self.applied.as_ref().is_some_and(|a| a.same(&wanted))
            && wanted.hangar.is_none_or(|h| {
                setup.active_hangar.is_none_or(|a| a == h)
                    || setup.hangar_out_of_reach(&wanted).is_some()
            });
        if !in_place {
            return self.switch(plan, setup, floor, wanted, turn);
        }
        self.release_exit(turn.gate_exit);
        self.waiting = None;
        let note = (setup.hangar_out_of_reach(&wanted))
            .map(|why| format!(" - {why}"))
            .unwrap_or_default();
        let line = format!(
            "On '{}' ({}), running {}{note}",
            floor.current,
            wanted.reason,
            floor.module.name()
        );
        self.done(wanted);
        line
    }

    /// `wanted` is in place: what a command held for it is applied.
    fn done(&mut self, wanted: Target) {
        if wanted.by_command {
            self.command_applied = self.command_seen;
        }
        self.applied = Some(wanted);
    }

    /// The command's hold: its mode and why while it holds; once it doesn't, it's
    /// said to have expired and forgotten. `server`: the server's clock, for when it ends.
    fn command(
        &mut self,
        setup: &Setup,
        server: Clock,
        ask: &mut Vec<FleetAsk>,
    ) -> Option<(RotationMode, String)> {
        let command = setup.command?;
        if self.command_seen != Some(command.at) {
            self.command_seen = Some(command.at);
            self.expired_note = None;
            // A fresh command tries the ship again at once.
            (self.hangar_asked, self.in_place_refused) = (None, None);
        }
        let hold = setup.command_hold_min;
        let name = command.mode.command();
        let holds = if hold == 0 {
            self.command_applied != Some(command.at)
        } else {
            setup.wall < command.at + i64::from(hold) * MIN
        };
        if holds {
            let until = if hold == 0 {
                "applied".to_owned()
            } else {
                let left = (command.at + i64::from(hold) * MIN - setup.wall).max(0) as Ms;
                format!("{} server time", server.at(left / 1000))
            };
            return Some((command.mode, format!("{name} until {until}")));
        }
        if self.command_expired != Some(command.at) {
            self.command_expired = Some(command.at);
            let routing = setup.plan.is_some();
            let after = if routing {
                "the window and the rules decide again"
            } else {
                "no plan running - staying as it is"
            };
            let line = if hold == 0 {
                format!("{name} applied; hold is 0, {after}")
            } else {
                format!("Command expired: {name} held {hold} min since it - {after}")
            };
            tracing::info!("auto rotation: {line}");
            if !routing {
                self.expired_note = Some(if hold == 0 {
                    format!("{name} applied, hold is 0, no plan running")
                } else {
                    format!("{name}: command expired, no plan running")
                });
            }
            ask.push(FleetAsk::CommandDone(command.at));
        }
        None
    }

    /// The enter-within timer, with the target in place; none for one
    /// without a gate rule (a mode's), the timer reset then. With a gate rule's: the time
    /// its module runs (on the floor) without the gate entered is counted, and after the
    /// plan's while its gate is given up until the retry. Inside the gate or mid-run, the rule
    /// is entered and the timer stops.
    #[allow(clippy::too_many_arguments)]
    fn enter_within(
        &mut self,
        plan: &RotationPlan,
        setup: &Setup,
        world: &World,
        module: ModuleKind,
        daily: Option<&Daily>,
        now: Ms,
        ask: &mut Vec<FleetAsk>,
    ) {
        let Some(kind) = (self.applied.as_ref())
            .and_then(|t| t.rule)
            .filter(|&k| has_instance(k))
        else {
            self.entry = None;
            return;
        };
        let entry = match &mut self.entry {
            Some(e) if e.rule == kind => e,
            slot => slot.insert(Entry {
                rule: kind,
                entered: false,
                used: 0,
                since: None,
            }),
        };
        if entry.entered {
            return;
        }
        let in_gate = world.in_galaxy_gate();
        if in_gate || daily.is_some_and(|d| d.mid_run) {
            entry.entered = true;
            return;
        }
        // Its module running, nothing else holding the floor.
        let counting = kind.module() == Some(module) && world.doing == Some(module.name());
        if !counting {
            if let Some(since) = entry.since.take() {
                entry.used += now - since;
            }
            return;
        }
        let since = *entry.since.get_or_insert(now);
        if entry.used + (now - since) < Ms::from(plan.enter_within_min) * MIN as Ms {
            return;
        }
        let Some(key) = kind.gate_key() else { return };
        let until = setup.wall + i64::from(plan.retry_after_min) * MIN;
        tracing::info!(
            "auto rotation: {} not entered within {} min - trying again in {} min",
            kind.label(),
            plan.enter_within_min,
            plan.retry_after_min
        );
        ask.push(FleetAsk::Gate(gates::unavailable_until(
            key,
            until,
            GateSource::NoAttempts,
            setup.wall,
        )));
        self.entry = None;
    }

    /// The enter-within timer stops counting for now.
    fn pause_entry(&mut self, now: Ms) {
        if let Some(entry) = &mut self.entry
            && let Some(since) = entry.since.take()
        {
            entry.used += now - since;
        }
    }

    /// The gate module running, watched 45 s, not mid-run and done for the day: its gate is
    /// remembered as done until the daily reset, or (one that doesn't reset daily) for a while.
    fn record_daily(
        &mut self,
        setup: &Setup,
        daily: Option<&Daily>,
        now: Ms,
        ask: &mut Vec<FleetAsk>,
    ) {
        let Some(d) = daily else {
            self.daily_since = None;
            return;
        };
        let since = match self.daily_since {
            Some((key, since)) if key == d.key => since,
            _ => now,
        };
        self.daily_since = Some((d.key, since));
        if now < since + DAILY_WATCH
            || d.mid_run
            || !d.complete
            || setup.gates.is_known_unavailable(d.key, setup.wall)
        {
            return;
        }
        let retry = setup
            .plan
            .as_ref()
            .map_or(RETRY_AFTER_MIN, |p| p.retry_after_min);
        let mark = if d.resets_daily {
            tracing::info!(
                "auto rotation: {} has nothing left today - remembered until the daily reset",
                d.name
            );
            gates::done_for_today(d.key, setup.next_reset, setup.wall)
        } else {
            tracing::info!(
                "auto rotation: {} stopped - looking again in {retry} min",
                d.name
            );
            let until = setup.wall + i64::from(retry) * MIN;
            gates::unavailable_until(d.key, until, GateSource::NoAttempts, setup.wall)
        };
        ask.push(FleetAsk::Gate(mark));
    }

    /// Once, when the ship flown is known (on startup): with no plan running and
    /// "On startup, load the profile of the ship being flown", a mode's ship brings its profile,
    /// loaded once as an event's would be (the schedule's next hour may replace it).
    fn align(&mut self, setup: &Setup, current: &str, ask: &mut Vec<FleetAsk>) {
        if self.aligned || setup.active_hangar.is_none() {
            return;
        }
        self.aligned = true;
        let account = &setup.account;
        if setup.plan.is_some() || !account.align_profile_on_startup {
            return;
        }
        let ships = [
            (RotationMode::PrimeTime, &account.prime_time),
            (RotationMode::Farming, &account.farming),
        ];
        let flown = ships.into_iter().find_map(|(mode, ship)| {
            let profile = named(&ship.profile)?;
            (ship.hangar.map(i64::from) == setup.active_hangar).then_some((mode, profile))
        });
        if let Some((mode, profile)) = flown.filter(|(_, p)| *p != current) {
            tracing::info!(
                "auto rotation: flying the {} ship on profile '{current}' - loading '{profile}' to match",
                mode.name()
            );
            ask.push(FleetAsk::Profile(profile.to_owned()));
        }
    }

    /// No plan running: a held command's mode still applies (the account's ship
    /// for it); otherwise what it put over the schedule goes, but for what a command left,
    /// which stays as it is.
    fn off(
        &mut self,
        setup: &Setup,
        floor: Floor,
        held: Option<(RotationMode, String)>,
        turn: &mut Turn,
    ) {
        self.refusal = None;
        self.entry = None;
        let finishing = floor.finishing;
        let mut line = match (&setup.account.plan, setup.account.running) {
            (None, _) => "Off: no plan chosen.".to_owned(),
            (Some(name), true) => format!("Plan '{name}' not found."),
            (Some(_), false) => "Stopped.".to_owned(),
        };
        if let Some(note) = &self.expired_note {
            line = format!("{line} {note}.");
        }
        line.push_str(" Ship commands still apply.");
        let commanded = held.is_some();
        if let Some(held) = held {
            // No plan: the switch waits the default minimum stay and fight, and logs as the
            // default says.
            let plan = RotationPlan {
                rules: Vec::new(),
                ..RotationPlan::default()
            };
            let wanted = mode_target(&plan, &setup.account, held, true);
            let at = self.apply(&plan, setup, floor, wanted, turn);
            line = format!("{line} {at}");
        } else {
            // The rotation's module running a gate keeps the ship until the run's over;
            // then the config's own module.
            let ours = self
                .applied
                .as_ref()
                .is_some_and(|a| !a.by_command && a.module.is_some());
            if let Some(gate) = finishing.filter(|_| ours) {
                line = format!("{line} ({gate} finishes first)");
            } else if self.applied.take_if(|a| !a.by_command).is_some() {
                turn.ask.push(FleetAsk::Rotate(None));
            }
            self.release_exit(turn.gate_exit);
            (self.waiting, self.fight_since) = (None, None);
        }
        if self.changed(&line) && commanded {
            tracing::info!("auto rotation: {line}");
        }
        self.report(
            Some(RotationView {
                line,
                rules: Vec::new(),
            }),
            turn.ask,
        );
    }

    /// `line` isn't the one shown.
    fn changed(&self, line: &str) -> bool {
        self.view.as_ref().map(|v| v.line.as_str()) != Some(line)
    }

    fn report(&mut self, view: Option<RotationView>, ask: &mut Vec<FleetAsk>) {
        if self.view != view {
            self.view.clone_from(&view);
            ask.push(FleetAsk::RotationStatus(view));
        }
    }

    /// To `wanted`, if nothing's in the way; what it's at. `current`: the profile and module
    /// running.
    fn switch(
        &mut self,
        plan: &RotationPlan,
        setup: &Setup,
        Floor {
            world,
            current,
            module,
            holds,
            ..
        }: Floor,
        wanted: Target,
        turn: &mut Turn,
    ) -> String {
        let (now, clock) = (turn.now, turn.clock);
        let since = match &self.waiting {
            Some((t, since)) if t.same(&wanted) => since.clone(),
            _ => {
                // Another switch: its fight wait counted anew.
                self.fight_since = None;
                clock.at(0)
            }
        };
        self.waiting = Some((wanted.clone(), since.clone()));
        let what = format!("switch to {}", wanted.describe());
        // A gate run asked to leave stays asked until the switch is made: out of the gate, its
        // module would otherwise enter the next one.
        let in_gate = world.in_galaxy_gate();
        let fighting = world.attacking.is_some() || world.under_fire();
        if !fighting {
            self.fight_since = None;
        }
        // The minimum stay holds a switch of profile or ship only, not one a command asks for:
        // another module on the same profile goes at once. A target without a profile goes back to
        // the usual one, a switch only from a profile of the rotation's.
        let same_profile = match wanted.profile.as_deref() {
            Some(p) => p.eq_ignore_ascii_case(current),
            None => (self.applied.as_ref()).is_none_or(|a| a.profile.is_none()),
        };
        let same_ship = wanted
            .hangar
            .is_none_or(|h| setup.active_hangar.is_none_or(|a| a == h));
        let stays = !(wanted.by_command || same_profile && same_ship);
        let blocked = if world.hero.is_none() {
            Some("hero not valid".to_owned())
        } else if world.death.is_some() {
            Some("hero destroyed".to_owned())
        } else if in_gate {
            Some(self.leave_gate(plan, setup, &wanted, module, turn.gate_exit))
        } else if let Some(name) = holds.temporal {
            Some(format!("{name} holds the floor"))
        } else if let Some(why) = holds.switch {
            Some(why)
        } else if holds.repairing {
            Some("repairing".to_owned())
        } else if let Some(left) = (self.switched_at)
            .filter(|_| stays)
            .map(|at| (at + secs(plan.min_stay_s)).saturating_sub(now))
            .filter(|&left| left > 0)
        {
            Some(format!("minimum stay, until {}", clock.at(left / 1000)))
        } else if fighting {
            let from = *self.fight_since.get_or_insert(now);
            let end = from + secs(plan.max_combat_wait_s);
            (now < end).then(|| {
                format!(
                    "finishing the fight (up to {})",
                    clock.at((end - now) / 1000)
                )
            })
        } else {
            None
        };
        if let Some(why) = blocked {
            return format!("Waiting to {what}: {why} (due since {since})");
        }
        // A mode's ship first: the fleet logs out, switches the hangar and logs back in. One out
        // of reach: its profile anyway, the ship asked for again once the failure's wait is over.
        let out_of_reach = setup.hangar_out_of_reach(&wanted);
        if let (Some(hangar), Some(active)) = (wanted.hangar, setup.active_hangar)
            && hangar != active
            && out_of_reach.is_none()
        {
            let mode = wanted.mode.map_or("", RotationMode::name);
            if let Some(how) = self.in_place(setup, world, hangar, now, turn.ask) {
                return format!("Switching to {mode} ({}): {how}", wanted.reason);
            }
            if self
                .hangar_asked
                .is_none_or(|(h, at)| h != hangar || now >= at + HANGAR_ASK_GAP)
            {
                self.hangar_asked = Some((hangar, now));
                turn.ask.push(FleetAsk::Hangar(hangar));
            }
            return format!("Switching to {mode} ({}): hangar {hangar}", wanted.reason);
        }
        if plan.log_status {
            tracing::info!("auto rotation: switching to {}", wanted.describe());
        }
        turn.ask.push(FleetAsk::Rotate(Some(wanted.clone())));
        self.release_exit(turn.gate_exit);
        // The minimum stay counts from the last switch of profile.
        if !same_profile {
            self.switched_at = Some(now);
        }
        self.fight_since = None;
        self.waiting = None;
        let note = out_of_reach
            .map(|why| format!(" - {why}"))
            .unwrap_or_default();
        let line = format!("Switched: {}{note}", wanted.describe());
        self.done(wanted);
        line
    }

    /// Docked, where the ship can be changed in the game (`HangarShipActivateShipRequest`): the
    /// ship in `hangar` activated there, found in the game's roster by its loot id. What it's at;
    /// none: not here (not docked, the ship not found, or refused here before), so the fleet's
    /// logout switch.
    fn in_place(
        &mut self,
        setup: &Setup,
        world: &World,
        hangar: i64,
        now: Ms,
        ask: &mut Vec<FleetAsk>,
    ) -> Option<String> {
        if self.in_place_refused == Some(hangar) || !world.equip_ready {
            return None;
        }
        let (_, loot) = setup.hangar_ships.iter().find(|(id, _)| *id == hangar)?;
        if let Some((asked, at)) = self.activate_asked
            && asked == hangar
            && let Some((ok, flying, when)) = &world.ship_activated
            && *when >= at
        {
            if *ok && flying.eq_ignore_ascii_case(loot) {
                ask.push(FleetAsk::HangarActivated(hangar));
                return Some(format!("hangar {hangar} activated here"));
            }
            tracing::info!(
                "auto rotation: the hangar there cannot activate a ship - the next try logs out"
            );
            (self.in_place_refused, self.activate_asked) = (Some(hangar), None);
            return None;
        }
        let mut ships =
            (world.hangar_ships.iter()).filter(|(_, l, _)| l.eq_ignore_ascii_case(loot));
        let (Some((ship, _, _)), None) = (ships.next(), ships.next()) else {
            return None;
        };
        if (self.activate_asked).is_none_or(|(h, at)| h != hangar || now >= at + ACTIVATE_GAP) {
            tracing::info!("auto rotation: docked, which can change ships - switching here");
            self.activate = Some(*ship);
            self.activate_asked = Some((hangar, now));
        }
        Some(format!("at a station, switching to hangar {hangar} here"))
    }

    /// The gate run isn't asked to leave (any more).
    fn release_exit(&mut self, gate_exit: &mut GateExit) {
        gate_exit.release(GATE_EXIT);
        self.exit_asked = false;
    }

    /// Inside a gate nothing switches; the run is asked to leave at its next exit portal unless
    /// the rule of the module running (`module`; or, for a mode, the account) says to finish it:
    /// the rule whose kind runs that module, whoever started it.
    fn leave_gate(
        &mut self,
        plan: &RotationPlan,
        setup: &Setup,
        wanted: &Target,
        module: ModuleKind,
        gate_exit: &mut GateExit,
    ) -> String {
        let finish = if let Some(rule) = (plan.rules.iter())
            .find(|r| r.kind.module() == Some(module))
            .filter(|r| !r.leave_early)
        {
            Some(format!("Leave early is off for {}", rule.kind.label()))
        } else if wanted.mode.is_some() && !setup.account.leave_gate_early {
            Some("Leave a gate early is off".to_owned())
        } else {
            None
        };
        match finish {
            Some(why) => {
                self.release_exit(gate_exit);
                format!("inside a gate - {why}; the run finishes first")
            }
            None => {
                gate_exit.request(GATE_EXIT);
                if !self.exit_asked {
                    self.exit_asked = true;
                    tracing::info!(
                        "auto rotation: asked the gate run to leave at its next exit portal"
                    );
                }
                "inside a gate; asked it to leave at the next exit portal".to_owned()
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::atlas::GG_MAPS;
    use crate::game::testing::with_hero;
    use orbiter_protocol::{ShipInitializationCommand, WindowType};

    fn world() -> World {
        with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: 1,
            ..Default::default()
        })
    }

    fn setup(plan: RotationPlan) -> Setup {
        Setup {
            plan: Some(plan),
            account: AccountRotation {
                plan: Some("plan".into()),
                running: true,
                ..AccountRotation::default()
            },
            profiles: vec!["event".into(), "gates".into(), "prime".into()],
            ..Setup::default()
        }
    }

    fn enable(plan: &mut RotationPlan, kind: RuleKind, profile: &str) {
        let rule = plan.rules.iter_mut().find(|r| r.kind == kind).unwrap();
        rule.enabled = true;
        rule.profile = Some(profile.into());
    }

    const MON_NOON: Clock = Clock {
        day: 0,
        minute: 12 * 60,
    };
    const NO_URGENT: Result<(), String> = Err(String::new());

    fn status(rules: &[RuleStatus], kind: RuleKind) -> &str {
        &rules.iter().find(|r| r.kind == kind).unwrap().status
    }

    #[test]
    fn the_first_due_rule_wins_and_galaxy_gates_is_always_due() {
        let mut plan = RotationPlan::default();
        // The gates last but the Vortex of Greed, Daily Quests and the Fiesta Gate.
        let last: Vec<_> = plan.rules.iter().rev().take(4).map(|r| r.kind).collect();
        assert_eq!(
            last,
            [
                RuleKind::FiestaGate,
                RuleKind::DailyQuests,
                RuleKind::VortexOfGreed,
                RuleKind::GalaxyGates
            ]
        );
        enable(&mut plan, RuleKind::NpcEvent, "event");
        enable(&mut plan, RuleKind::GalaxyGates, "gates");
        let setup = setup(plan.clone());
        let mut world = world();
        // No event: the gates.
        let Selection { target, rules, .. } =
            select(&plan, &setup, &world, 0, MON_NOON, &NO_URGENT, None);
        let target = target.unwrap();
        assert_eq!(target.rule, Some(RuleKind::GalaxyGates));
        assert_eq!(target.module, Some(ModuleKind::GalaxyGate));
        assert_eq!(
            status(&rules, RuleKind::NpcEvent),
            "not due (no event info)"
        );
        assert_eq!(status(&rules, RuleKind::AgatusEvent), "disabled");
        // The event on: it comes first.
        world.npc_event = Some((WindowType::STANDARD, 600));
        let Selection { target, rules, .. } =
            select(&plan, &setup, &world, 0, MON_NOON, &NO_URGENT, None);
        assert_eq!(target.unwrap().profile.as_deref(), Some("event"));
        assert_eq!(
            status(&rules, RuleKind::GalaxyGates),
            "due - after NPC event (any)"
        );
        // Moved below the gates, it never wins.
        plan.rules.retain(|r| r.kind != RuleKind::NpcEvent);
        let mut npc = RotationRule::new(RuleKind::NpcEvent);
        (npc.enabled, npc.profile) = (true, Some("event".into()));
        plan.rules.push(npc);
        let Selection { target, .. } = select(&plan, &setup, &world, 0, MON_NOON, &NO_URGENT, None);
        assert_eq!(target.unwrap().rule, Some(RuleKind::GalaxyGates));
    }

    #[test]
    fn days_profiles_and_missing_info() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::AgatusEvent, "missing");
        enable(&mut plan, RuleKind::GalaxyGates, "gates");
        let gates = plan
            .rules
            .iter_mut()
            .find(|r| r.kind == RuleKind::GalaxyGates);
        gates.unwrap().days = vec![5, 6];
        let mut npc = plan
            .rules
            .iter_mut()
            .find(|r| r.kind == RuleKind::NpcEvent)
            .unwrap();
        npc.enabled = true;
        npc = plan
            .rules
            .iter_mut()
            .find(|r| r.kind == RuleKind::WorldBoss)
            .unwrap();
        (npc.enabled, npc.profile, npc.days) = (true, Some("event".into()), vec![0, 2]);
        let setup = setup(plan.clone());
        let world = world();
        let Selection { target, rules, .. } =
            select(&plan, &setup, &world, 0, MON_NOON, &NO_URGENT, None);
        assert_eq!(target, None);
        assert_eq!(
            status(&rules, RuleKind::AgatusEvent),
            "skipped: profile 'missing' not found - set it up there first"
        );
        assert_eq!(
            status(&rules, RuleKind::NpcEvent),
            "no profile or module set"
        );
        assert_eq!(
            status(&rules, RuleKind::GalaxyGates),
            "not due (not a weekend day - server day is Mon)"
        );
        assert_eq!(status(&rules, RuleKind::WorldBoss), "not due (not active)");
        let wed = Clock { day: 2, ..MON_NOON };
        let tue = Clock { day: 1, ..MON_NOON };
        let Selection { rules, .. } = select(&plan, &setup, &world, 0, tue, &NO_URGENT, None);
        assert_eq!(
            status(&rules, RuleKind::WorldBoss),
            "not due (not one of its days (Mon, Wed) - server day is Tue)"
        );
        // The world boss running, its info not come yet on this connection: kept selected.
        let running = Target {
            profile: Some("event".into()),
            module: None,
            hangar: None,
            reason: String::new(),
            rule: Some(RuleKind::WorldBoss),
            mode: None,
            by_command: false,
        };
        let Selection { target, rules, .. } =
            select(&plan, &setup, &world, 0, wed, &NO_URGENT, Some(&running));
        assert_eq!(target.unwrap().rule, Some(RuleKind::WorldBoss));
        assert_eq!(
            status(&rules, RuleKind::WorldBoss),
            "waiting for current event info - keeping selected"
        );
    }

    #[test]
    fn prime_time_comes_before_every_rule_and_may_cross_midnight() {
        let mut plan = RotationPlan::default();
        assert_eq!(
            mode(&plan, MON_NOON, false).unwrap().0,
            RotationMode::Farming
        );
        assert_eq!(mode(&plan, MON_NOON, true), None);
        (plan.prime_time_from, plan.prime_time_to) = ("22:30".into(), "02:00".into());
        let at = |h: u32, m: u32| Clock {
            day: 3,
            minute: h * 60 + m,
        };
        let (m, why) = mode(&plan, at(23, 0), true).unwrap();
        assert_eq!(
            (m, why.as_str()),
            (
                RotationMode::PrimeTime,
                "prime time 22:30–02:00 server time"
            )
        );
        assert_eq!(
            mode(&plan, at(1, 59), true).unwrap().0,
            RotationMode::PrimeTime
        );
        assert_eq!(mode(&plan, at(2, 0), true), None);
        assert_eq!(
            mode(&plan, at(22, 29), false).unwrap().0,
            RotationMode::Farming
        );
        // The server two hours ahead: 21:00 here is 23:00 there; Sunday late is Monday.
        assert_eq!(at(21, 0).shifted(2), at(23, 0));
        let sun = Clock {
            day: 6,
            minute: 23 * 60,
        };
        assert_eq!(sun.shifted(2), Clock { day: 0, minute: 60 });
        assert_eq!(
            Clock { day: 0, minute: 30 }.shifted(-1),
            Clock {
                day: 6,
                minute: 23 * 60 + 30
            }
        );
        // No window: equal ends, or one blank or wrong.
        plan.prime_time_to = "22:30".into();
        assert_eq!(window(&plan), None);
        plan.prime_time_to = "24:00".into();
        assert_eq!(window(&plan), None);
    }

    #[test]
    fn a_gate_discount_rule_waits_for_the_spin_sale() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::GalaxyGates, "gates");
        let gates = plan
            .rules
            .iter_mut()
            .find(|r| r.kind == RuleKind::GalaxyGates);
        gates.unwrap().gate_discount = true;
        let setup = setup(plan.clone());
        let mut world = world();
        let Selection { target, rules, .. } =
            select(&plan, &setup, &world, 0, MON_NOON, &NO_URGENT, None);
        assert_eq!(target, None);
        assert_eq!(status(&rules, RuleKind::GalaxyGates), DISCOUNT_UNKNOWN);
        // Not known: the gate window is asked, again a minute later.
        let (mut rotation, mut exit) = (Rotation::default(), GateExit::default());
        tick(&mut rotation, &setup, &world, false, 0, &mut exit);
        assert!(rotation.take_sale_ask());
        assert!(!rotation.take_sale_ask());
        tick(&mut rotation, &setup, &world, false, 30, &mut exit);
        assert!(!rotation.take_sale_ask());
        tick(&mut rotation, &setup, &world, false, 60, &mut exit);
        assert!(rotation.take_sale_ask());
        // Known: no sale, then a sale; stale after 30 min.
        world.gg.info_at = Some(60_000);
        let Selection { rules, .. } =
            select(&plan, &setup, &world, 60_000, MON_NOON, &NO_URGENT, None);
        assert_eq!(
            status(&rules, RuleKind::GalaxyGates),
            "not due (no gate discount)"
        );
        world.gg.sale = true;
        let Selection { target, .. } =
            select(&plan, &setup, &world, 60_000, MON_NOON, &NO_URGENT, None);
        assert_eq!(target.unwrap().rule, Some(RuleKind::GalaxyGates));
        let late = 60_000 + DISCOUNT_STALE + 1;
        let Selection { rules, .. } =
            select(&plan, &setup, &world, late, MON_NOON, &NO_URGENT, None);
        assert_eq!(status(&rules, RuleKind::GalaxyGates), DISCOUNT_UNKNOWN);
    }

    /// Ticks the rotation once, `secs` in; what it asked of the fleet, and its line.
    fn tick(
        rotation: &mut Rotation,
        setup: &Setup,
        world: &World,
        repairing: bool,
        secs: u64,
        exit: &mut GateExit,
    ) -> (Vec<FleetAsk>, String) {
        let holds = Holds {
            repairing,
            ..Holds::default()
        };
        tick_with(rotation, setup, world, holds, secs, exit)
    }

    /// As [`tick`], with what else has the ship.
    fn tick_with(
        rotation: &mut Rotation,
        setup: &Setup,
        world: &World,
        holds: Holds,
        secs: u64,
        exit: &mut GateExit,
    ) -> (Vec<FleetAsk>, String) {
        let running = ("farm", ModuleKind::Collect);
        tick_as(rotation, setup, (world, running), holds, secs, exit)
    }

    /// As [`tick_with`], on `running`'s profile and module.
    fn tick_as(
        rotation: &mut Rotation,
        setup: &Setup,
        (world, running): (&World, (&str, ModuleKind)),
        holds: Holds,
        secs: u64,
        exit: &mut GateExit,
    ) -> (Vec<FleetAsk>, String) {
        let mut ask = Vec::new();
        let now = secs * 1000;
        rotation.tick(
            setup,
            world,
            running,
            None,
            &NO_URGENT,
            holds,
            now,
            || MON_NOON,
            exit,
            &mut ask,
        );
        let line = rotation.view.as_ref().unwrap().line.clone();
        ask.retain(|a| !matches!(a, FleetAsk::RotationStatus(_)));
        (ask, line)
    }

    fn rotated(ask: &[FleetAsk]) -> Option<Option<String>> {
        ask.iter().find_map(|a| match a {
            FleetAsk::Rotate(t) => Some(t.as_ref().and_then(|t| t.profile.clone())),
            _ => None,
        })
    }

    #[test]
    fn switches_only_at_safe_moments() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::NpcEvent, "event");
        plan.prime_time_profile = Some("prime".into());
        let mut setup = setup(plan);
        let mut world = world();
        let mut exit = GateExit::default();
        let mut rotation = Rotation::default();
        world.npc_event = Some((WindowType::STANDARD, 0));
        // Nothing due, no Farming config: nothing over the schedule.
        let (ask, line) = tick(&mut rotation, &setup, &world, false, 0, &mut exit);
        assert_eq!(rotated(&ask), Some(None));
        assert!(line.starts_with("Switched: the usual profile"), "{line}");
        // The event starts while repairing: it waits.
        world.npc_event = Some((WindowType::STANDARD, 600));
        let (ask, line) = tick(&mut rotation, &setup, &world, true, 2, &mut exit);
        assert_eq!(rotated(&ask), None);
        assert!(line.ends_with("repairing (due since 12:00)"), "{line}");
        // Then a fight, finished first up to 60 s (no minimum stay: no profile switched yet).
        world.attacking = Some(9);
        let (ask, line) = tick(&mut rotation, &setup, &world, false, 4, &mut exit);
        assert_eq!(rotated(&ask), None);
        assert!(line.contains("finishing the fight (up to 12:01)"), "{line}");
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 64, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("event".into())));
        // Already there: nothing more asked.
        let (ask, line) = tick(&mut rotation, &setup, &world, false, 66, &mut exit);
        assert_eq!(ask, vec![]);
        assert!(
            line.starts_with("On 'farm' (NPC event (any) active)"),
            "{line}"
        );
        // Prime time starts while in a gate: no switch, the run asked to leave.
        world.attacking = None;
        let plan = setup.plan.as_mut().unwrap();
        (plan.prime_time_from, plan.prime_time_to) = ("11:00".into(), "13:00".into());
        world.map_id = Some(GG_MAPS[0]);
        let (ask, line) = tick(&mut rotation, &setup, &world, false, 400, &mut exit);
        assert_eq!(rotated(&ask), None);
        assert!(exit.wants_exit(), "{line}");
        // Out of it: prime time's profile, the exit no longer asked.
        world.map_id = Some(1);
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 402, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("prime".into())));
        assert!(!exit.wants_exit());
        // Stopped: back to the schedule at once.
        setup.plan = None;
        setup.account.running = false;
        let (ask, line) = tick(&mut rotation, &setup, &world, false, 404, &mut exit);
        assert_eq!(rotated(&ask), Some(None));
        assert_eq!(line, "Stopped. Ship commands still apply.");
    }

    #[test]
    fn the_minimum_stay_holds_a_switch_of_profile_only() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::NpcEvent, "event");
        enable(&mut plan, RuleKind::GalaxyGates, "event");
        let npc = plan.rules.iter_mut().find(|r| r.kind == RuleKind::NpcEvent);
        npc.unwrap().module = Some(ModuleKind::NpcKiller);
        plan.prime_time_profile = Some("prime".into());
        let mut setup = setup(plan);
        let mut world = world();
        world.npc_event = Some((WindowType::STANDARD, 600));
        let mut rotation = Rotation::default();
        let at = |r: &mut Rotation, setup: &Setup, world: &World, current, secs| {
            let mut exit = GateExit::default();
            let running = (current, ModuleKind::Collect);
            tick_as(
                r,
                setup,
                (world, running),
                Holds::default(),
                secs,
                &mut exit,
            )
        };
        let (ask, _) = at(&mut rotation, &setup, &world, "farm", 0);
        assert_eq!(rotated(&ask), Some(Some("event".into())));
        // The event over, the gates on the same profile: their module at once.
        world.npc_event = Some((WindowType::STANDARD, 0));
        let (ask, line) = at(&mut rotation, &setup, &world, "event", 2);
        assert_eq!(rotated(&ask), Some(Some("event".into())), "{line}");
        assert_eq!(
            rotation.applied.as_ref().unwrap().module,
            Some(ModuleKind::GalaxyGate)
        );
        // Prime time's own profile: held for the minimum stay since the last profile switch.
        let plan = setup.plan.as_mut().unwrap();
        (plan.prime_time_from, plan.prime_time_to) = ("11:00".into(), "13:00".into());
        let (ask, line) = at(&mut rotation, &setup, &world, "event", 4);
        assert_eq!(rotated(&ask), None);
        assert!(line.contains("minimum stay, until 12:02"), "{line}");
        let (ask, _) = at(&mut rotation, &setup, &world, "event", 120);
        assert_eq!(rotated(&ask), Some(Some("prime".into())));
        // A command isn't held by it (the account's prime-time ship on another profile).
        setup.account.prime_time.profile = Some("gates".into());
        setup.command = Some(ShipCommand {
            mode: RotationMode::PrimeTime,
            at: setup.wall,
        });
        setup.command_hold_min = 10;
        let (ask, _) = at(&mut rotation, &setup, &world, "prime", 122);
        assert_eq!(rotated(&ask), Some(Some("gates".into())));
    }

    #[test]
    fn a_behaviour_in_the_modules_place_or_the_modules_hold_waits() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::NpcEvent, "event");
        let setup = setup(plan);
        let mut world = world();
        world.npc_event = Some((WindowType::STANDARD, 600));
        let mut exit = GateExit::default();
        let mut rotation = Rotation::default();
        let holds = Holds {
            temporal: Some("Ore Seller"),
            ..Holds::default()
        };
        let (ask, line) = tick_with(&mut rotation, &setup, &world, holds, 0, &mut exit);
        assert_eq!(rotated(&ask), None);
        assert!(
            line.ends_with("Ore Seller holds the floor (due since 12:00)"),
            "{line}"
        );
        let holds = Holds {
            switch: Some("Palladium is on the sell ship - waiting for the switch back".into()),
            ..Holds::default()
        };
        let (ask, line) = tick_with(&mut rotation, &setup, &world, holds, 2, &mut exit);
        assert_eq!(rotated(&ask), None);
        assert!(line.contains("waiting for the switch back (due"), "{line}");
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 4, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("event".into())));
    }

    #[test]
    fn leave_early_is_the_rule_of_the_module_running() {
        let mut plan = RotationPlan {
            prime_time_profile: Some("prime".into()),
            prime_time_from: "11:00".into(),
            prime_time_to: "13:00".into(),
            ..RotationPlan::default()
        };
        let gates = plan
            .rules
            .iter_mut()
            .find(|r| r.kind == RuleKind::GalaxyGates);
        gates.unwrap().leave_early = false;
        let setup = setup(plan);
        let mut world = world();
        world.map_id = Some(GG_MAPS[0]);
        let mut exit = GateExit::default();
        let mut rotation = Rotation::default();
        // The hour's own Galaxy Gates module in a gate: its rule (off) says finish the run.
        let running = ("farm", ModuleKind::GalaxyGate);
        let (ask, line) = tick_as(
            &mut rotation,
            &setup,
            (&world, running),
            Holds::default(),
            0,
            &mut exit,
        );
        assert_eq!(rotated(&ask), None);
        assert!(
            line.contains("Leave early is off for Galaxy Gates"),
            "{line}"
        );
        assert!(!exit.wants_exit());
        // Another module there: asked to leave.
        let running = ("farm", ModuleKind::Collect);
        tick_as(
            &mut rotation,
            &setup,
            (&world, running),
            Holds::default(),
            2,
            &mut exit,
        );
        assert!(exit.wants_exit());
    }

    #[test]
    fn stopped_while_its_gate_module_runs_a_gate_the_run_finishes_first() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::GalaxyGates, "gates");
        let mut setup = setup(plan);
        let mut world = world();
        let mut exit = GateExit::default();
        let mut rotation = Rotation::default();
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 0, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("gates".into())));
        world.map_id = Some(GG_MAPS[0]);
        (setup.plan, setup.account.running) = (None, false);
        let (ask, line) = tick(&mut rotation, &setup, &world, false, 2, &mut exit);
        assert_eq!(rotated(&ask), None);
        assert_eq!(
            line,
            "Stopped. Ship commands still apply. (the gate finishes first)"
        );
        // Out of it: back to the config's own module.
        world.map_id = Some(1);
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 4, &mut exit);
        assert_eq!(rotated(&ask), Some(None));
    }

    #[test]
    fn a_mode_with_a_ship_switches_the_hangar_first() {
        let mut setup = setup(RotationPlan::default());
        setup.account.farming = ModeTarget {
            hangar: Some(7),
            profile: Some("gates".into()),
        };
        setup.active_hangar = Some(3);
        let mut rotation = Rotation::default();
        let mut exit = GateExit::default();
        let (ask, line) = tick(&mut rotation, &setup, &world(), false, 0, &mut exit);
        assert_eq!(ask, vec![FleetAsk::Hangar(7)]);
        assert_eq!(line, "Switching to Farming (nothing due): hangar 7");
        // Asked again only after a while.
        let (ask, _) = tick(&mut rotation, &setup, &world(), false, 2, &mut exit);
        assert_eq!(ask, vec![]);
        setup.active_hangar = Some(7);
        let (ask, _) = tick(&mut rotation, &setup, &world(), false, 4, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("gates".into())));
    }

    #[test]
    fn a_gate_run_asked_to_leave_stays_asked_until_the_switch() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::GalaxyGates, "gates");
        plan.prime_time_profile = Some("prime".into());
        let mut setup = setup(plan);
        let mut world = world();
        let mut exit = GateExit::default();
        let mut rotation = Rotation::default();
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 0, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("gates".into())));
        // Prime time in a gate: asked to leave.
        let plan = setup.plan.as_mut().unwrap();
        (plan.prime_time_from, plan.prime_time_to) = ("11:00".into(), "13:00".into());
        world.map_id = Some(GG_MAPS[0]);
        tick(&mut rotation, &setup, &world, false, 10, &mut exit);
        assert!(exit.wants_exit());
        // Out, but the minimum stay holds the switch: still asked, so no next gate is entered.
        world.map_id = Some(1);
        let (ask, line) = tick(&mut rotation, &setup, &world, false, 20, &mut exit);
        assert_eq!(rotated(&ask), None);
        assert!(line.contains("minimum stay"), "{line}");
        assert!(exit.wants_exit());
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 120, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("prime".into())));
        assert!(!exit.wants_exit());
        // Stopped: never left asked.
        world.map_id = Some(GG_MAPS[0]);
        let plan = setup.plan.as_mut().unwrap();
        (plan.prime_time_from, plan.prime_time_to) = (String::new(), String::new());
        tick(&mut rotation, &setup, &world, false, 300, &mut exit);
        assert!(exit.wants_exit());
        setup.plan = None;
        tick(&mut rotation, &setup, &world, false, 302, &mut exit);
        assert!(!exit.wants_exit());
    }

    #[test]
    fn just_joined_it_waits_for_event_info_before_a_rule_below() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::NpcEvent, "event");
        enable(&mut plan, RuleKind::GalaxyGates, "gates");
        let setup = setup(plan);
        let mut world = world();
        let mut exit = GateExit::default();
        let mut rotation = Rotation::default();
        let (ask, line) = tick(&mut rotation, &setup, &world, false, 100, &mut exit);
        assert_eq!(rotated(&ask), None);
        assert_eq!(line, "Waiting for event info before choosing");
        // It comes: the event, not the gates.
        world.npc_event = Some((WindowType::STANDARD, 600));
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 104, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("event".into())));
        // It doesn't come: the gates after a while.
        let mut rotation = Rotation::default();
        world.npc_event = None;
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 100, &mut exit);
        assert_eq!(rotated(&ask), None);
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 110, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("gates".into())));
    }

    #[test]
    fn a_ship_out_of_reach_still_brings_its_profile() {
        let mut setup = setup(RotationPlan::default());
        setup.account.farming = ModeTarget {
            hangar: Some(7),
            profile: Some("gates".into()),
        };
        (setup.active_hangar, setup.hangars) = (Some(3), vec![3, 5]);
        let mut rotation = Rotation::default();
        let mut exit = GateExit::default();
        let (ask, line) = tick(&mut rotation, &setup, &world(), false, 0, &mut exit);
        assert_eq!(
            ask,
            vec![FleetAsk::Rotate(Some(rotation.applied.clone().unwrap()))]
        );
        assert_eq!(rotated(&ask), Some(Some("gates".into())));
        assert!(
            line.ends_with("hangar 7 isn't one of this account's"),
            "{line}"
        );
        let (ask, line) = tick(&mut rotation, &setup, &world(), false, 2, &mut exit);
        assert_eq!(ask, vec![]);
        assert!(line.starts_with("On 'farm' (nothing due)"), "{line}");
        // One of its hangars, but its switch failed lately: the same until that's over.
        (setup.hangars, setup.hangar_failed) = (vec![3, 7], true);
        let (ask, line) = tick(&mut rotation, &setup, &world(), false, 4, &mut exit);
        assert_eq!(ask, vec![]);
        assert!(line.ends_with("trying again later"), "{line}");
        setup.hangar_failed = false;
        let (ask, _) = tick(&mut rotation, &setup, &world(), false, 200, &mut exit);
        assert_eq!(ask, vec![FleetAsk::Hangar(7)]);
    }

    #[test]
    fn on_startup_the_ship_flown_brings_its_profile_once() {
        let mut setup = setup(RotationPlan::default());
        (setup.plan, setup.account.running) = (None, false);
        setup.account.prime_time = ModeTarget {
            hangar: Some(7),
            profile: Some("prime".into()),
        };
        let mut rotation = Rotation::default();
        let mut exit = GateExit::default();
        // The ship not known yet: nothing.
        let (ask, _) = tick(&mut rotation, &setup, &world(), false, 0, &mut exit);
        assert_eq!(ask, vec![]);
        // Known: its profile once, as an event's would be, not a lasting rotation target.
        setup.active_hangar = Some(7);
        let (ask, _) = tick(&mut rotation, &setup, &world(), false, 2, &mut exit);
        assert_eq!(ask, vec![FleetAsk::Profile("prime".into())]);
        let (ask, _) = tick(&mut rotation, &setup, &world(), false, 4, &mut exit);
        assert_eq!(ask, vec![]);
        // Started and stopped: no second time.
        setup.plan = Some(RotationPlan::default());
        tick(&mut rotation, &setup, &world(), false, 6, &mut exit);
        setup.plan = None;
        let (ask, _) = tick(&mut rotation, &setup, &world(), false, 8, &mut exit);
        assert_eq!(ask, vec![FleetAsk::Rotate(None)]);
    }

    #[test]
    fn the_urgent_quest_takes_the_ship_only_when_its_rule_wins() {
        let mut plan = RotationPlan::default();
        plan.rules[0].enabled = true;
        enable(&mut plan, RuleKind::NpcEvent, "event");
        let mut setup = setup(plan);
        let mut world = world();
        world.npc_event = Some((WindowType::STANDARD, 600));
        let mut rotation = Rotation::default();
        let tick = |rotation: &mut Rotation, setup: &Setup, urgent: Result<(), String>, s| {
            let mut ask = Vec::new();
            let clock = MON_NOON;
            let current = ("farm", ModuleKind::Collect);
            let mut exit = GateExit::default();
            rotation.tick(
                setup,
                &world,
                current,
                None,
                &urgent,
                Holds::default(),
                s,
                || clock,
                &mut exit,
                &mut ask,
            );
        };
        // Offered: it wins over the event.
        tick(&mut rotation, &setup, Ok(()), 0);
        assert_eq!(rotation.urgent_refusal(), None);
        // None offered: the event's rule wins, the quest waits.
        tick(
            &mut rotation,
            &setup,
            Err("no urgent quest offered".into()),
            2000,
        );
        assert_eq!(
            rotation.urgent_refusal(),
            Some("Auto Rotation: NPC event (any) comes first")
        );
        // Its rule below the event's: the event first even with a quest offered.
        let plan = setup.plan.as_mut().unwrap();
        let event = (plan.rules.iter())
            .position(|r| r.kind == RuleKind::NpcEvent)
            .unwrap();
        plan.rules.swap(0, event);
        tick(&mut rotation, &setup, Ok(()), 4000);
        assert_eq!(
            rotation.urgent_refusal(),
            Some("Auto Rotation: NPC event (any) comes first")
        );
        // Nothing else due, none offered: its rule's status.
        let plan = setup.plan.as_mut().unwrap();
        plan.rules
            .iter_mut()
            .for_each(|r| r.enabled &= r.kind != RuleKind::NpcEvent);
        let none = || Err("no urgent quest offered".to_owned());
        tick(&mut rotation, &setup, none(), 6000);
        assert_eq!(
            rotation.urgent_refusal(),
            Some("Auto Rotation: Urgent quest not due (no urgent quest offered)")
        );
        // Its rule off: the plan doesn't govern it, it acts on its own.
        let plan = setup.plan.as_mut().unwrap();
        plan.rules
            .iter_mut()
            .for_each(|r| r.enabled &= r.kind != RuleKind::UrgentQuest);
        enable(plan, RuleKind::NpcEvent, "event");
        tick(&mut rotation, &setup, Ok(()), 8000);
        assert_eq!(rotation.urgent_refusal(), None);
        // No plan: it acts on its own.
        setup.plan = None;
        tick(&mut rotation, &setup, Ok(()), 10_000);
        assert_eq!(rotation.urgent_refusal(), None);
    }

    /// A plan with the test gate's rule on, above Galaxy Gates.
    fn gate_plan() -> RotationPlan {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::GalaxyGates, "gates");
        let mut rule = RotationRule::new(RuleKind::TestGate);
        (rule.enabled, rule.profile) = (true, Some("event".into()));
        plan.rules.insert(0, rule);
        plan
    }

    const H: i64 = 3600 * 1000;

    #[test]
    fn a_gate_rule_is_due_while_its_gate_is_open_and_owns_it() {
        let plan = gate_plan();
        let mut setup = setup(plan.clone());
        setup.wall = 10 * H;
        assert!(setup.owns("test_gate"));
        assert!(!setup.owns("other"));
        // Galaxy Gates counts for the Event Config Changer's quiet, an event gate's rule doesn't.
        assert!(setup.owns_events());
        let mut gate_only = plan.clone();
        gate_only.rules.retain(|r| r.kind == RuleKind::TestGate);
        assert!(!super::tests::setup(gate_only).owns_events());
        let world = world();
        let Selection { target, rules, .. } =
            select(&plan, &setup, &world, 0, MON_NOON, &NO_URGENT, None);
        assert_eq!(target.unwrap().rule, Some(RuleKind::TestGate));
        assert_eq!(status(&rules, RuleKind::TestGate), "due - selected");
        // Done for today: Galaxy Gates instead, the gate's rule saying when it opens.
        let mark = gates::done_for_today("test_gate", 13 * H, 10 * H);
        setup.gates.apply(&mark, setup.wall);
        let Selection { target, rules, .. } =
            select(&plan, &setup, &world, 0, MON_NOON, &NO_URGENT, None);
        assert_eq!(target.unwrap().rule, Some(RuleKind::GalaxyGates));
        assert_eq!(
            status(&rules, RuleKind::TestGate),
            "not due (open 15:00 (done today))"
        );
        // Open again after.
        setup.wall = 13 * H;
        let Selection { target, .. } = select(&plan, &setup, &world, 0, MON_NOON, &NO_URGENT, None);
        assert_eq!(target.unwrap().rule, Some(RuleKind::TestGate));
        // Its rule off: not owned.
        let mut plan = plan;
        plan.rules[0].enabled = false;
        assert!(!super::tests::setup(plan).owns("test_gate"));
    }

    #[test]
    fn mimesis_mutiny_is_due_only_while_its_event_runs() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::GalaxyGates, "gates");
        enable(&mut plan, RuleKind::MimesisMutiny, "event");
        let mimesis = plan
            .rules
            .iter()
            .position(|r| r.kind == RuleKind::MimesisMutiny);
        let rule = plan.rules.remove(mimesis.unwrap());
        plan.rules.insert(0, rule);
        let setup = setup(plan.clone());
        let mut world = world();
        let Selection { target, rules, .. } =
            select(&plan, &setup, &world, 0, MON_NOON, &NO_URGENT, None);
        assert_eq!(target.unwrap().rule, Some(RuleKind::GalaxyGates));
        assert_eq!(
            status(&rules, RuleKind::MimesisMutiny),
            "not due (not active)"
        );
        // A freighter due in 10 min: on.
        world.escort.next_spawn = 600;
        let Selection { target, .. } = select(&plan, &setup, &world, 0, MON_NOON, &NO_URGENT, None);
        assert_eq!(target.unwrap().rule, Some(RuleKind::MimesisMutiny));
        // Counted down to 0: off again; in a session: on.
        let Selection { target, .. } =
            select(&plan, &setup, &world, 600_000, MON_NOON, &NO_URGENT, None);
        assert_eq!(target.unwrap().rule, Some(RuleKind::GalaxyGates));
        world.escort.in_session = true;
        let Selection { target, .. } =
            select(&plan, &setup, &world, 600_000, MON_NOON, &NO_URGENT, None);
        assert_eq!(target.unwrap().rule, Some(RuleKind::MimesisMutiny));
    }

    #[test]
    fn an_event_gate_is_due_only_while_the_schedule_runs_its_event() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::GalaxyGates, "gates");
        enable(&mut plan, RuleKind::TrinityTrials, "event");
        let at = (plan.rules.iter()).position(|r| r.kind == RuleKind::TrinityTrials);
        let rule = plan.rules.remove(at.unwrap());
        plan.rules.insert(0, rule);
        let setup = setup(plan.clone());
        let mut world = world();
        let due = |world: &World, now| {
            select(&plan, &setup, world, now, MON_NOON, &NO_URGENT, None)
                .target
                .unwrap()
                .rule
        };
        // No schedule yet on this connection (as after a map change, the old one's not carried
        // on): waited for a minute from the map's arrival, the gate not jumped to meanwhile;
        // then the gate's own availability decides.
        world.map_since = 5000;
        assert_eq!(due(&world, 5000), Some(RuleKind::GalaxyGates));
        let rules = select(&plan, &setup, &world, 5000, MON_NOON, &NO_URGENT, None).rules;
        assert_eq!(
            status(&rules, RuleKind::TrinityTrials),
            "not due (waiting for the event list)"
        );
        // Kept while it's the one running.
        let running = Target {
            profile: Some("event".into()),
            module: Some(ModuleKind::TrinityTrials),
            hangar: None,
            reason: String::new(),
            rule: Some(RuleKind::TrinityTrials),
            mode: None,
            by_command: false,
        };
        let kept = select(
            &plan,
            &setup,
            &world,
            5000,
            MON_NOON,
            &NO_URGENT,
            Some(&running),
        );
        assert_eq!(kept.target.unwrap().rule, Some(RuleKind::TrinityTrials));
        assert_eq!(due(&world, 65_000), Some(RuleKind::TrinityTrials));
        world.map_since = 0;
        // Running (any case), 60 s left: on, and off once counted down.
        world.schedule = Some(crate::game::world::Schedule {
            events: vec![("Expedition".into(), 0), ("trinitytrials".into(), 60)],
            at: 0,
        });
        assert_eq!(due(&world, 59_000), Some(RuleKind::TrinityTrials));
        assert_eq!(due(&world, 60_000), Some(RuleKind::GalaxyGates));
        // Not in the schedule: not active.
        world.schedule.as_mut().unwrap().events.remove(1);
        let rules = select(&plan, &setup, &world, 0, MON_NOON, &NO_URGENT, None).rules;
        assert_eq!(
            status(&rules, RuleKind::TrinityTrials),
            "not due (not active)"
        );
    }

    #[test]
    fn the_fiesta_gate_runs_its_module_while_its_event_runs() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::GalaxyGates, "gates");
        enable(&mut plan, RuleKind::FiestaGate, "event");
        let at = (plan.rules.iter()).position(|r| r.kind == RuleKind::FiestaGate);
        let rule = plan.rules.remove(at.unwrap());
        plan.rules.insert(0, rule);
        let mut setup = setup(plan.clone());
        let mut world = world();
        world.schedule = Some(crate::game::world::Schedule {
            events: vec![("Birthday2025".into(), 3600)],
            at: 0,
        });
        let pick = |world: &World, setup: &Setup| {
            select(&plan, setup, world, 1000, MON_NOON, &NO_URGENT, None)
                .target
                .unwrap()
        };
        let target = pick(&world, &setup);
        assert_eq!(target.rule, Some(RuleKind::FiestaGate));
        assert_eq!(target.module, Some(ModuleKind::FiestaGate));
        // Out of coupons (its gate out until the reset): the gates.
        setup.gates.gates.insert(
            "fiesta_gate".into(),
            crate::api::GateOut {
                until: setup.wall + H,
                source: crate::api::GateSource::DailyDone,
                at: setup.wall,
            },
        );
        assert_eq!(pick(&world, &setup).rule, Some(RuleKind::GalaxyGates));
        // The event over: not active.
        setup.gates.gates.clear();
        world.schedule.as_mut().unwrap().events.clear();
        assert_eq!(pick(&world, &setup).rule, Some(RuleKind::GalaxyGates));
    }

    #[test]
    fn a_gate_module_done_for_the_day_is_remembered_after_45_s() {
        let mut setup = setup(gate_plan());
        (setup.wall, setup.next_reset) = (10 * H, 24 * H);
        let mut rotation = Rotation::default();
        let mut exit = GateExit::default();
        let mut daily = Daily {
            name: "Test gate",
            key: "test_gate",
            complete: true,
            mid_run: true,
            resets_daily: true,
        };
        let tick = |rotation: &mut Rotation, setup: &Setup, daily: &Daily, secs: u64| {
            let mut ask = Vec::new();
            let mut exit = GateExit::default();
            rotation.tick(
                setup,
                &world(),
                ("farm", ModuleKind::Collect),
                Some(daily),
                &NO_URGENT,
                Holds::default(),
                secs * 1000,
                || MON_NOON,
                &mut exit,
                &mut ask,
            );
            ask.into_iter()
                .filter_map(|a| match a {
                    FleetAsk::Gate(m) => Some(m),
                    _ => None,
                })
                .collect::<Vec<_>>()
        };
        assert_eq!(tick(&mut rotation, &setup, &daily, 0), vec![]);
        // Mid-run: never.
        assert_eq!(tick(&mut rotation, &setup, &daily, 50), vec![]);
        daily.mid_run = false;
        assert_eq!(
            tick(&mut rotation, &setup, &daily, 52),
            vec![gates::done_for_today("test_gate", 24 * H, 10 * H)]
        );
        // Kept: not again.
        setup.gates.apply(
            &gates::done_for_today("test_gate", 24 * H, 10 * H),
            setup.wall,
        );
        assert_eq!(tick(&mut rotation, &setup, &daily, 54), vec![]);
        // One that doesn't reset daily: looked at again in an hour.
        let mut rotation = Rotation::default();
        setup.gates = GateAvailability::default();
        daily.resets_daily = false;
        tick(&mut rotation, &setup, &daily, 0);
        let marks = tick(&mut rotation, &setup, &daily, 46);
        assert_eq!(marks[0].out.map(|o| o.until), Some(11 * H));
        // Another module meanwhile: watched afresh.
        let mut rotation = Rotation::default();
        tick(&mut rotation, &setup, &daily, 0);
        rotation.tick(
            &setup,
            &world(),
            ("farm", ModuleKind::Collect),
            None,
            &NO_URGENT,
            Holds::default(),
            20_000,
            || MON_NOON,
            &mut exit,
            &mut Vec::new(),
        );
        assert_eq!(tick(&mut rotation, &setup, &daily, 46), vec![]);
    }

    #[test]
    fn a_gate_module_mid_run_holds_the_switch() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::NpcEvent, "event");
        let setup = setup(plan);
        let mut world = world();
        world.npc_event = Some((WindowType::STANDARD, 600));
        let daily = Daily {
            name: "Test gate",
            key: "test_gate",
            complete: false,
            mid_run: true,
            resets_daily: true,
        };
        let mut rotation = Rotation::default();
        let mut ask = Vec::new();
        rotation.tick(
            &setup,
            &world,
            ("farm", ModuleKind::Collect),
            Some(&daily),
            &NO_URGENT,
            Holds {
                switch: Some("Test gate is mid-run".into()),
                ..Holds::default()
            },
            0,
            || MON_NOON,
            &mut GateExit::default(),
            &mut ask,
        );
        assert_eq!(rotated(&ask), None);
        let line = &rotation.view.as_ref().unwrap().line;
        assert!(
            line.ends_with("Test gate is mid-run (due since 12:00)"),
            "{line}"
        );
    }

    #[test]
    fn plans_keep_every_kind_once_in_order() {
        let plan = RotationPlan {
            rules: vec![
                RotationRule::new(RuleKind::GalaxyGates),
                RotationRule::new(RuleKind::NpcEvent),
                RotationRule::new(RuleKind::GalaxyGates),
            ],
            ..RotationPlan::default()
        }
        .normalised();
        let kinds: Vec<RuleKind> = plan.rules.iter().map(|r| r.kind).collect();
        assert_eq!(
            kinds,
            [
                RuleKind::UrgentQuest,
                RuleKind::VortexOfTerror,
                RuleKind::TrinityTrials,
                RuleKind::VoyagersAscent,
                RuleKind::GauntletOfPlutus,
                RuleKind::GalaxyTrek,
                RuleKind::Curcubitors,
                RuleKind::AgatusEvent,
                RuleKind::WorldBoss,
                RuleKind::KristallonApotheosis,
                RuleKind::MimesisMutiny,
                RuleKind::DeepSpaceEchoes,
                RuleKind::GalaxyGates,
                RuleKind::NpcEvent,
                RuleKind::VortexOfGreed,
                RuleKind::DailyQuests,
                RuleKind::FiestaGate,
            ]
        );
    }

    #[test]
    fn kristallon_apotheosis_is_on_in_a_phase_taken_part_in_and_owned_by_its_rule() {
        use orbiter_protocol::{ApotheosisProgressCommand, Message, Phase};
        let mut world = World::default();
        let mut setup = Setup::default();
        let on = |world: &World, setup: &Setup, now: Ms| {
            availability(
                RuleKind::KristallonApotheosis,
                world,
                setup,
                now,
                &Ok(()),
                MON_NOON,
            )
        };
        assert_eq!(on(&world, &setup, 0), Err(("no event info".into(), true)));
        let said = |world: &mut World, phase, remaining| {
            world.apply(
                &Message::ApotheosisProgressCommand(ApotheosisProgressCommand {
                    phase,
                    remainingSeconds: remaining,
                    ..Default::default()
                }),
                0,
            );
        };
        said(&mut world, Phase::COLLECTING, 600);
        assert_eq!(on(&world, &setup, 1000), Ok(()));
        assert_eq!(
            on(&world, &setup, 46_000),
            Err(("waiting for current event info".into(), true))
        );
        setup.apotheosis.farm_points = false;
        assert_eq!(
            on(&world, &setup, 1000),
            Err(("not participating in this phase".into(), false))
        );
        said(&mut world, Phase::BOSS, 10);
        assert_eq!(on(&world, &setup, 1000), Ok(()));
        assert_eq!(
            on(&world, &setup, 10_000),
            Err(("phase ended".into(), false))
        );
        said(&mut world, Phase::WAITING, 600);
        assert_eq!(
            on(&world, &setup, 1000),
            Err(("waiting for next round".into(), false))
        );
        // Its rule owns it by its id; no gate key, so it's no gate.
        assert!(!RuleKind::KristallonApotheosis.is_gate());
        let mut rule = RotationRule::new(RuleKind::KristallonApotheosis);
        rule.enabled = true;
        setup.plan = Some(RotationPlan {
            rules: vec![rule],
            ..RotationPlan::default()
        });
        assert!(setup.owns("kristallon_apotheosis"));
        assert!(!setup.owns("mimesis_mutiny"));
    }

    /// Ticks with `module` running on the floor, `secs` in; the gate marks asked for.
    fn tick_on(
        rotation: &mut Rotation,
        setup: &Setup,
        world: &World,
        module: ModuleKind,
        secs: u64,
    ) -> Vec<gates::GateMark> {
        let mut ask = Vec::new();
        rotation.tick(
            setup,
            world,
            ("event", module),
            None,
            &NO_URGENT,
            Holds::default(),
            secs * 1000,
            || MON_NOON,
            &mut GateExit::default(),
            &mut ask,
        );
        ask.into_iter()
            .filter_map(|a| match a {
                FleetAsk::Gate(m) => Some(m),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn a_gate_not_entered_in_time_is_given_up_until_the_retry() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::VortexOfTerror, "event");
        (plan.enter_within_min, plan.retry_after_min) = (20, 90);
        let mut setup = setup(plan);
        setup.wall = 10 * H;
        let vot = ModuleKind::VortexOfTerror;
        let mut world = world();
        world.doing = Some(vot.name());
        let mut rotation = Rotation::default();
        // Switched to it at 0; its module runs 19 min: nothing yet.
        assert_eq!(tick_on(&mut rotation, &setup, &world, vot, 0), vec![]);
        assert_eq!(tick_on(&mut rotation, &setup, &world, vot, 2), vec![]);
        assert_eq!(tick_on(&mut rotation, &setup, &world, vot, 19 * 60), vec![]);
        // Something else holds the floor 10 min: not counted.
        world.doing = Some("Auto Loadout");
        assert_eq!(
            tick_on(&mut rotation, &setup, &world, vot, 19 * 60 + 2),
            vec![]
        );
        world.doing = Some(vot.name());
        assert_eq!(tick_on(&mut rotation, &setup, &world, vot, 29 * 60), vec![]);
        assert_eq!(
            tick_on(&mut rotation, &setup, &world, vot, 29 * 60 + 56),
            vec![]
        );
        // 20 min counted: given up for 90.
        let marks = tick_on(&mut rotation, &setup, &world, vot, 29 * 60 + 58);
        assert_eq!(
            marks,
            vec![gates::unavailable_until(
                "vortex_of_terror",
                10 * H + 90 * MIN,
                GateSource::NoAttempts,
                10 * H
            )]
        );
        // Entered in time: never.
        let mut rotation = Rotation::default();
        tick_on(&mut rotation, &setup, &world, vot, 0);
        tick_on(&mut rotation, &setup, &world, vot, 2);
        world.map_id = Some(GG_MAPS[0]);
        tick_on(&mut rotation, &setup, &world, vot, 4);
        world.map_id = Some(1);
        assert_eq!(tick_on(&mut rotation, &setup, &world, vot, 60 * 60), vec![]);
        // Farming in between (the rule off a while): its rule applied anew counts again.
        let on = |setup: &mut Setup, enabled| {
            let plan = setup.plan.as_mut().unwrap();
            plan.default_profile = Some("event".into());
            let rule = (plan.rules.iter_mut()).find(|r| r.kind == RuleKind::VortexOfTerror);
            rule.unwrap().enabled = enabled;
        };
        on(&mut setup, false);
        tick_on(&mut rotation, &setup, &world, vot, 61 * 60);
        assert_eq!(rotation.entry, None);
        on(&mut setup, true);
        let marks: Vec<_> = (62..100)
            .flat_map(|min| tick_on(&mut rotation, &setup, &world, vot, min * 60))
            .collect();
        assert_eq!(marks.len(), 1);
    }

    #[test]
    fn a_gate_done_that_does_not_reset_daily_waits_the_plans_retry() {
        let mut plan = gate_plan();
        plan.retry_after_min = 30;
        let mut setup = setup(plan);
        setup.wall = 10 * H;
        let daily = Daily {
            name: "Test gate",
            key: "test_gate",
            complete: true,
            mid_run: false,
            resets_daily: false,
        };
        let mut rotation = Rotation::default();
        let mut marks = Vec::new();
        for secs in [0, 46] {
            let mut ask = Vec::new();
            rotation.tick(
                &setup,
                &world(),
                ("farm", ModuleKind::Collect),
                Some(&daily),
                &NO_URGENT,
                Holds::default(),
                secs * 1000,
                || MON_NOON,
                &mut GateExit::default(),
                &mut ask,
            );
            marks.extend(ask.into_iter().filter_map(|a| match a {
                FleetAsk::Gate(m) => m.out.map(|o| o.until),
                _ => None,
            }));
        }
        assert_eq!(marks, vec![10 * H + 30 * MIN]);
    }

    fn command(mode: RotationMode, at: i64) -> Option<ShipCommand> {
        Some(ShipCommand { mode, at })
    }

    #[test]
    fn a_primetime_command_holds_over_the_rules_until_it_expires() {
        let mut plan = RotationPlan::default();
        plan.rules[0].enabled = true;
        enable(&mut plan, RuleKind::NpcEvent, "event");
        plan.prime_time_profile = Some("prime".into());
        plan.command_timeout_min = 60;
        let mut setup = setup(plan);
        (setup.wall, setup.command_hold_min) = (10 * H, 60);
        setup.command = command(RotationMode::PrimeTime, 10 * H);
        let mut world = world();
        world.npc_event = Some((WindowType::STANDARD, 600));
        let mut rotation = Rotation::default();
        let mut exit = GateExit::default();
        let (ask, line) = tick(&mut rotation, &setup, &world, false, 0, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("prime".into())));
        assert!(
            line.contains("(!primetime until 13:00 server time)"),
            "{line}"
        );
        let rules = &rotation.view.as_ref().unwrap().rules;
        assert_eq!(
            status(rules, RuleKind::NpcEvent),
            "due - waiting: !primetime holds"
        );
        assert_eq!(
            rotation.urgent_refusal(),
            Some("Auto Rotation: !primetime holds")
        );
        // An hour on: it expires, forgotten by the fleet, and the event's rule runs.
        setup.wall = 11 * H;
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 200, &mut exit);
        assert!(ask.contains(&FleetAsk::CommandDone(10 * H)), "{ask:?}");
        assert_eq!(rotated(&ask), Some(Some("event".into())));
    }

    #[test]
    fn a_farming_command_lets_a_due_rule_through() {
        let mut plan = RotationPlan::default();
        enable(&mut plan, RuleKind::NpcEvent, "event");
        (plan.prime_time_from, plan.prime_time_to) = ("11:00".into(), "13:00".into());
        plan.prime_time_profile = Some("prime".into());
        let mut setup = setup(plan);
        (setup.wall, setup.command_hold_min) = (10 * H, 240);
        setup.command = command(RotationMode::Farming, 10 * H);
        let mut world = world();
        world.npc_event = Some((WindowType::STANDARD, 0));
        let mut exit = GateExit::default();
        // Prime time's window, but !farming holds: Farming.
        let mut rotation = Rotation::default();
        let (_, line) = tick(&mut rotation, &setup, &world, false, 0, &mut exit);
        assert!(line.starts_with("Switched: the usual profile"), "{line}");
        assert!(line.contains("!farming until"), "{line}");
        // A rule due: the rule, prime time still closed.
        world.npc_event = Some((WindowType::STANDARD, 600));
        let mut rotation = Rotation::default();
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 0, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("event".into())));
    }

    #[test]
    fn a_hold_of_0_switches_once() {
        let plan = RotationPlan {
            prime_time_profile: Some("prime".into()),
            ..RotationPlan::default()
        };
        let mut setup = setup(plan);
        (setup.wall, setup.command_hold_min) = (10 * H, 0);
        setup.command = command(RotationMode::PrimeTime, 10 * H);
        let mut rotation = Rotation::default();
        let mut exit = GateExit::default();
        let (ask, line) = tick(&mut rotation, &setup, &world(), false, 0, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("prime".into())));
        assert!(line.contains("!primetime until applied"), "{line}");
        // Applied: forgotten, and the plan decides again (nothing due: Farming, after the stay).
        let (ask, _) = tick(&mut rotation, &setup, &world(), false, 2, &mut exit);
        assert_eq!(ask, vec![FleetAsk::CommandDone(10 * H)]);
        setup.command = None;
        let (ask, _) = tick(&mut rotation, &setup, &world(), false, 200, &mut exit);
        assert_eq!(rotated(&ask), Some(None));
    }

    #[test]
    fn without_a_plan_a_command_flies_the_accounts_ship_and_it_stays() {
        let mut setup = setup(RotationPlan::default());
        (setup.plan, setup.account.running) = (None, false);
        setup.account.prime_time = ModeTarget {
            hangar: None,
            profile: Some("prime".into()),
        };
        (setup.wall, setup.command_hold_min) = (10 * H, 30);
        let mut rotation = Rotation::default();
        let mut exit = GateExit::default();
        let (ask, line) = tick(&mut rotation, &setup, &world(), false, 0, &mut exit);
        assert_eq!(ask, vec![]);
        assert_eq!(line, "Stopped. Ship commands still apply.");
        setup.command = command(RotationMode::PrimeTime, 10 * H);
        let (ask, line) = tick(&mut rotation, &setup, &world(), false, 2, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("prime".into())));
        assert!(
            line.starts_with("Stopped. Ship commands still apply. Switched: 'prime'"),
            "{line}"
        );
        // Expired: it stays on prime time's profile, and says so.
        setup.wall = 10 * H + 30 * MIN;
        let (ask, _) = tick(&mut rotation, &setup, &world(), false, 4, &mut exit);
        assert_eq!(ask, vec![FleetAsk::CommandDone(10 * H)]);
        setup.command = None;
        let (ask, line) = tick(&mut rotation, &setup, &world(), false, 6, &mut exit);
        assert_eq!(ask, vec![]);
        assert_eq!(
            line,
            "Stopped. !primetime: command expired, no plan running. Ship commands still apply."
        );
    }

    #[test]
    fn docked_the_ship_is_activated_in_the_game_else_the_logout_switch() {
        let mut setup = setup(RotationPlan::default());
        setup.account.farming = ModeTarget {
            hangar: Some(7),
            profile: Some("gates".into()),
        };
        setup.active_hangar = Some(3);
        setup.hangar_ships = vec![(3, "ship_goliath".into()), (7, "ship_citadel".into())];
        let mut world = world();
        world.equip_ready = true;
        world.hangar_ships = vec![
            (100, "ship_goliath".into(), true),
            (200, "ship_citadel".into(), false),
        ];
        let mut rotation = Rotation::default();
        let mut exit = GateExit::default();
        let (ask, line) = tick(&mut rotation, &setup, &world, false, 0, &mut exit);
        assert_eq!(ask, vec![]);
        assert_eq!(rotation.take_activate(), Some(200));
        assert_eq!(
            line,
            "Switching to Farming (nothing due): at a station, switching to hangar 7 here"
        );
        // Not again before 12 s.
        tick(&mut rotation, &setup, &world, false, 2, &mut exit);
        assert_eq!(rotation.take_activate(), None);
        // Done: the fleet's told, then the profile once the hangar's the active one.
        world.ship_activated = Some((true, "ship_citadel".into(), 3000));
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 4, &mut exit);
        assert_eq!(ask, vec![FleetAsk::HangarActivated(7)]);
        setup.active_hangar = Some(7);
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 6, &mut exit);
        assert_eq!(rotated(&ask), Some(Some("gates".into())));
        // Refused there: the logout switch.
        let mut rotation = Rotation::default();
        setup.active_hangar = Some(3);
        world.ship_activated = None;
        tick(&mut rotation, &setup, &world, false, 0, &mut exit);
        assert_eq!(rotation.take_activate(), Some(200));
        world.ship_activated = Some((false, "ship_goliath".into(), 1000));
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 2, &mut exit);
        assert_eq!(ask, vec![FleetAsk::Hangar(7)]);
        // Undocked: the logout switch.
        let mut rotation = Rotation::default();
        world.equip_ready = false;
        let (ask, _) = tick(&mut rotation, &setup, &world, false, 0, &mut exit);
        assert_eq!(ask, vec![FleetAsk::Hangar(7)]);
    }
}
