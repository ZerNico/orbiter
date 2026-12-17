//! The Fiesta Gate module (`Birthday2025*` on the wire) on the gate engine (see [`super::gate`]).
//!
//! Outside, each tick: back from a run, everything's reset and the gate's info asked for; while no
//! activity rewards have come, they're asked for every minute; reached ones are claimed every 10 s
//! (Auto-claim rewards). An enter request sent: the instance waited for 15 s. The gate's window
//! open: held 1.5 s, then the tier entered: the one set, only if it's unlocked and the coupons above
//! the reserve pay for it; set to the hardest available, the hardest unlocked they pay for. None:
//! it waits where it is for the daily reset, saying what's missing, and goes on as soon as the
//! coupons it last heard of pay for a tier (Auto Buy's). Else, with the Fiesta portal in sight (one the atlas says leads into the gate, or design
//! 303), the ship goes to it and jumps it, activating it as a map asset every 2.5 s, which opens the
//! window; for 10 s after, the window's waited for, still going for the portal. With no portal in
//! sight, to the company's X-1.
//!
//! Inside (maps 494 to 498, Tranquil to Mythic), the engine fights each wave, DarkBot style,
//! collecting nothing and roaming the middle with nothing to fight, the P.E.T. out; the wave is the
//! highest an NPC's name gives after its `⦓`. The server ejects the ship once the run's done. No
//! daily, no "no attempts" action; Auto Rotation's Fiesta Gate rule runs it while its event does.

use super::gate::{
    Entry, FightSetup, Floor, Gate, GateKind, GateRun, Outside, WindowEntry, wave_no,
};
use crate::api::Profile;
use crate::game::bot::{FiestaOrder, Orders};
use crate::game::company::home_map;
use crate::game::world::{DAY, FiestaWindow, Ms, Portal, Unix, World, due};

/// The Fiesta Gate module.
pub type FiestaGate = GateRun<Fiesta>;

impl FiestaGate {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Fiesta::default(), seed)
    }
}

/// The gate's maps, a tier each, Tranquil to Mythic.
pub const MAPS: [u32; 5] = [494, 495, 496, 497, 498];

/// The gate: the Fiesta portal (design 303, on X-1) opens its window.
static GATE: Gate = Gate {
    key: "fiesta_gate",
    maps: &MAPS,
    entry: Entry::Window(303),
};

/// After a jump at the portal, the window's waited for this long.
const JUMP_WAIT: Ms = 10_000;
/// The window's answered once it's been open this long.
const ENTER_DELAY: Ms = 1500;
/// The gate's info asked for at most this often while no activity rewards came.
const INFO_GAP: Ms = 60_000;
/// After an enter request, the instance waited for this long.
const ENTER_WAIT: Ms = 15_000;
/// The portal activated (its window asked for) at most this often.
const ACTIVATION_GAP: Ms = 2500;
/// Rewards claimed at most this often.
const CLAIM_GAP: Ms = 10_000;
/// An NPC's wave follows this in its name.
const WAVE_MARKER: char = '\u{2993}';

/// A tier's name.
pub fn tier_name(tier: i32) -> String {
    match tier {
        1 => "Tranquil".into(),
        2 => "Standard".into(),
        3 => "Fierce".into(),
        4 => "Savage".into(),
        5 => "Mythic".into(),
        n => format!("Tier {n}"),
    }
}

/// The tier a map of the gate's is; 0: none.
fn tier_of_map(map: u32) -> i32 {
    MAPS.iter()
        .position(|&m| m == map)
        .map_or(0, |i| i as i32 + 1)
}

/// The wave an NPC's name says it's from: the number after its last `⦓`.
fn wave_of(name: &str) -> Option<u32> {
    let (_, rest) = name.rsplit_once(WAVE_MARKER)?;
    rest.trim().parse().ok()
}

/// The coupons kept back.
fn reserve(profile: &Profile) -> i32 {
    i32::try_from(profile.fiesta_gate.coupon_reserve).unwrap_or(i32::MAX)
}

/// The tier to enter: the one set if it's unlocked and the coupons above the reserve pay for it;
/// set to the hardest available (0), the hardest unlocked they pay for; 0: none.
fn pick(profile: &Profile, w: &FiestaWindow) -> i32 {
    let budget = w.coupons.saturating_sub(reserve(profile));
    match i32::from(profile.fiesta_gate.difficulty) {
        0 => (1..=w.max_open_tier())
            .rev()
            .find(|&t| w.cost(t) <= budget)
            .unwrap_or(0),
        set if set <= w.max_open_tier() && w.cost(set) <= budget => set,
        _ => 0,
    }
}

/// Why no tier's entered: the one set locked, or the coupons short.
fn short_of(profile: &Profile, w: &FiestaWindow) -> String {
    let set = i32::from(profile.fiesta_gate.difficulty);
    if set > w.max_open_tier() {
        return format!(
            "{} is not unlocked yet - clear {} first",
            tier_name(set),
            tier_name(w.max_open_tier())
        );
    }
    let tier = set.max(1);
    let reserve = reserve(profile).max(0);
    let kept = if reserve > 0 {
        format!(" + {reserve} reserve")
    } else {
        String::new()
    };
    format!(
        "Waiting for Galaxy Coupons: {} costs {}{kept}, have {}",
        tier_name(tier),
        w.cost(tier),
        w.coupons
    )
}

/// The Fiesta portal in sight: one the atlas says leads into the gate, else one of its design.
fn portal<'w>(world: &'w World, floor: &Floor) -> Option<(i32, &'w Portal)> {
    let into = (floor.leads.iter()).find(|(_, to)| tier_of_map(**to) > 0);
    let id = into.map(|(&id, _)| id).or_else(|| {
        (world.portals.iter())
            .find(|(_, p)| Entry::Window(p.design) == GATE.entry)
            .map(|(&id, _)| id)
    })?;
    world.portals.get(&id).map(|p| (id, p))
}

/// Where the entry stands.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum State {
    #[default]
    Idle,
    /// Going for the portal and jumping it.
    Jumping,
    /// The window's waited for (after a jump), or held before it's answered.
    WaitingWindow,
    /// The enter request sent.
    Entering,
}

/// The Fiesta Gate kind: the entry, the run's tier and wave, what it says.
#[derive(Default)]
pub struct Fiesta {
    state: State,
    /// What it says now.
    status: String,
    /// When the portal was first seen on this try.
    jump_at: Option<Ms>,
    /// The window answered, and since when it's been open.
    window: WindowEntry,
    info_asked: Option<Ms>,
    claimed_at: Option<Ms>,
    /// In the gate last tick.
    inside: bool,
    /// No tier to enter: waiting until the daily reset (wall clock), and why.
    short: Option<(Unix, String)>,
    /// Waiting for it this tick: travel nowhere.
    waiting: bool,
    activated_at: Option<Ms>,
    tier: i32,
    wave: u32,
    started: Option<Ms>,
    enter_sent: Option<Ms>,
    /// The coupons, once the window's come.
    coupons: Option<i32>,
}

impl Fiesta {
    fn show(&mut self, what: impl Into<String>) {
        self.status = what.into();
    }

    /// Back from a run: ready for the next.
    fn reset(&mut self) {
        (self.tier, self.wave, self.started, self.enter_sent) = (0, 0, None, None);
        self.state = State::Idle;
    }

    /// The portal gone for and jumped, and activated every 2.5 s.
    fn activate(&mut self, id: i32, now: Ms, orders: &mut Orders) {
        if due(self.activated_at, ACTIVATION_GAP, now) {
            self.activated_at = Some(now);
            orders.fiesta.push(FiestaOrder::Open(id));
        }
    }

    /// Outside: the rewards' info asked for and the reached ones claimed.
    fn rewards(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        if self.inside {
            // Out again: everything reset, the info asked for.
            self.inside = false;
            self.reset();
            self.info_asked = None;
            orders.fiesta.push(FiestaOrder::Info);
        }
        if world.fiesta_points.is_none() && due(self.info_asked, INFO_GAP, now) {
            self.info_asked = Some(now);
            orders.fiesta.push(FiestaOrder::Info);
        }
        if profile.fiesta_gate.auto_claim_rewards
            && world.fiesta_points.as_ref().is_some_and(|p| p.claimable())
            && due(self.claimed_at, CLAIM_GAP, now)
        {
            self.claimed_at = Some(now);
            orders.fiesta.push(FiestaOrder::Claim);
            self.show("Claiming activity rewards");
        }
    }
}

impl GateKind for Fiesta {
    const NAME: &'static str = "fiesta gate";

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        world.map_id.filter(|&m| tier_of_map(m) > 0).map(|_| &GATE)
    }

    fn pre_tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        self.coupons = world.fiesta.as_ref().map(|w| w.coupons);
        if self.inside(world).is_none() {
            self.rewards(world, profile, now, orders);
            return false;
        }
        self.inside = true;
        let tier = world.map_id.map_or(0, tier_of_map);
        if tier > 0 {
            self.tier = tier;
        }
        self.started.get_or_insert(now);
        let npcs = world.ships.values().filter(|n| n.npc);
        self.wave = npcs
            .clone()
            .filter_map(|n| wave_of(&n.name))
            .fold(self.wave, u32::max);
        // Until the engine's step says more.
        self.show(format!("Clearing, {} NPCs left", npcs.count()));
        false
    }

    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        floor: &Floor,
        _orders: &mut Orders,
    ) -> Outside {
        // No tier to enter: waiting for the daily reset, unless the coupons pay for one now.
        self.waiting = false;
        if let Some((until, why)) = &self.short
            && floor.wall < *until
            && world.fiesta.as_ref().is_none_or(|w| pick(profile, w) <= 0)
        {
            let why = format!("{why} - looking again after the daily reset");
            self.waiting = true;
            self.show(why);
            return Outside::Took;
        }
        self.short = None;
        if self.state == State::Entering
            && let Some(at) = self.enter_sent
        {
            if now.saturating_sub(at) < ENTER_WAIT {
                self.show("Entering - waiting for the instance");
                return Outside::Took;
            }
            // No instance: the entry starts over.
            self.reset();
        }
        self.show("Traveling to entry map");
        Outside::Go(&GATE)
    }

    fn enter(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &'static Gate,
        floor: &Floor,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        // The window's open: held 1.5 s, then the tier asked for.
        if let Some(w) = (world.fiesta.as_ref()).filter(|w| self.window.fresh(w.at, now)) {
            let since = *self.window.ready_at.get_or_insert(now);
            if now.saturating_sub(since) < ENTER_DELAY {
                self.state = State::WaitingWindow;
                self.show("Gate ready, entering...");
                return true;
            }
            self.window.ready_at = None;
            let tier = pick(profile, w);
            if tier <= 0 {
                let why = short_of(profile, w);
                if self.short.as_ref().is_none_or(|(_, said)| *said != why) {
                    tracing::info!("{}: {why}", Self::NAME);
                }
                let reset = if floor.next_reset > floor.wall {
                    floor.next_reset
                } else {
                    floor.wall + DAY
                };
                self.short = Some((reset, why.clone()));
                self.waiting = true;
                self.state = State::Idle;
                self.show(why);
                return true;
            }
            // As the server refuses: the window's tried again while it's open.
            if tier > w.max_open_tier() || !w.can_afford(tier) {
                self.state = State::Idle;
                self.show("Cannot enter gate");
                return true;
            }
            orders.fiesta.push(FiestaOrder::Enter(tier));
            self.window.answer(w.at);
            self.state = State::Entering;
            self.show(format!(
                "Entering {} ({} coupons)",
                tier_name(tier),
                w.cost(tier)
            ));
            (self.tier, self.started, self.enter_sent) = (tier, Some(now), Some(now));
            return true;
        }
        self.window.ready_at = None;
        let portal = portal(world, floor).filter(|_| world.hero.is_some());
        if matches!(self.state, State::WaitingWindow | State::Jumping) {
            if self
                .jump_at
                .is_some_and(|at| now.saturating_sub(at) < JUMP_WAIT)
            {
                self.show("Waiting for gate window...");
                return match portal {
                    // Still gone for and jumped (the engine).
                    Some((id, _)) => {
                        self.activate(id, now, orders);
                        false
                    }
                    None => true,
                };
            }
            self.state = State::Idle;
        }
        if let Some((id, _)) = portal {
            self.state = State::Jumping;
            self.show("Jumping into Fiesta gate");
            self.jump_at = Some(now);
            self.activate(id, now, orders);
            return false;
        }
        self.show("Traveling to entry map");
        false
    }

    /// The portal [`portal`] finds.
    fn entry_portal<'w>(
        &mut self,
        world: &'w World,
        _gate: &Gate,
        floor: &Floor,
    ) -> Option<&'w Portal> {
        portal(world, floor).map(|(_, p)| p)
    }

    /// The company's X-1; none in the gate, nor while waiting for the daily reset.
    fn entry_map(&self, world: &World, _profile: &Profile) -> Option<u32> {
        if self.waiting {
            return None;
        }
        home_map(world.hero.as_ref()?.faction)
    }

    fn wave(&self, _world: &World, _gate: &Gate) -> Option<i16> {
        wave_no(self.wave)
    }

    fn log_status(&self, profile: &Profile) -> bool {
        profile.fiesta_gate.log_status
    }

    fn fight_setup(&self, profile: &Profile) -> FightSetup {
        FightSetup::darkbot(profile.fiesta_gate.corner_rule)
    }

    /// The P.E.T. out in the gate.
    fn pet_enabled(&self, world: &World) -> Option<bool> {
        self.inside(world).is_some().then_some(true)
    }

    /// Fighting: the target (or "acquiring") and the NPCs; otherwise the NPCs left.
    fn after_inside(
        &mut self,
        world: &World,
        _profile: &Profile,
        _gate: &Gate,
        repairing: bool,
        _now: Ms,
        _orders: &mut Orders,
    ) {
        let npcs = world.ships.values().filter(|n| n.npc).count();
        if repairing || npcs == 0 {
            return self.show(format!("Clearing, {npcs} NPCs left"));
        }
        let target = (world.selected.or(world.attacking))
            .and_then(|id| world.ships.get(&id))
            .filter(|n| n.npc)
            .map_or("acquiring", |n| n.name.as_str());
        self.show(format!("{target} | {npcs} NPCs"));
    }

    /// The wave (`W3`), the tier, the coupons, then what it's at.
    fn status(&self) -> Option<String> {
        let mut head = Vec::new();
        if self.wave > 0 {
            head.push(format!("W{}", self.wave));
        }
        if self.tier > 0 {
            head.push(format!("[{}]", tier_name(self.tier)));
        }
        if let Some(coupons) = self.coupons {
            head.push(format!("\u{29c9}{coupons}"));
        }
        let head = head.join(" ");
        match (head.is_empty(), self.status.is_empty()) {
            (_, true) if head.is_empty() => None,
            (_, true) => Some(head),
            (true, false) => Some(self.status.clone()),
            (false, false) => Some(format!("{head}: {}", self.status)),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ModuleKind;
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::Module;
    use crate::game::modules::npc_killer::GateCombat;
    use crate::game::testing::{spawn, with_hero};
    use crate::game::world::FiestaPoints;
    use orbiter_protocol::{
        Birthday2025GateRewardCommand, Birthday2025GateWindowCommand, Message, ShipCreateCommand,
        ShipInitializationCommand,
    };

    fn world(map: i32) -> World {
        with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map,
            x: 1000,
            y: 1000,
            factionId: 1,
            ..Default::default()
        })
    }

    /// A window: the coupons, the tiers unlocked (bits), each tier's cost (Tranquil first).
    fn window(world: &mut World, coupons: i32, unlocked: i32, costs: &[i32], now: Ms) {
        let level = |(i, &cost): (usize, &i32)| {
            Some(Box::new(Birthday2025GateRewardCommand {
                level: 1 << i,
                costAmount: cost,
                ..Default::default()
            }))
        };
        world.apply(
            &Message::Birthday2025GateWindowCommand(Birthday2025GateWindowCommand {
                curLootAmount: coupons,
                curLevel: unlocked,
                commandList: costs.iter().enumerate().map(level).collect(),
            }),
            now,
        );
    }

    fn profile() -> Profile {
        Profile {
            module: ModuleKind::FiestaGate,
            ..Profile::default()
        }
    }

    fn tick(gate: &mut FiestaGate, world: &World, profile: &Profile, now: Ms) -> Orders {
        let mut orders = Orders::default();
        gate.gate_floor(&Setup::default());
        gate.tick(world, profile, now, &mut orders);
        orders
    }

    fn status(gate: &FiestaGate, profile: &Profile) -> String {
        gate.status(profile).unwrap_or_default()
    }

    /// The Fiesta portal, a way from the hero.
    fn portal_at(world: &mut World, x: i32) {
        world.portals.insert(
            7,
            Portal {
                x,
                y: 1000,
                design: 303,
            },
        );
    }

    /// Outside with the rewards' info in: on the X-1, at the portal.
    fn at_portal() -> World {
        let mut world = world(1);
        world.fiesta_points = Some(FiestaPoints::default());
        portal_at(&mut world, 1100);
        world
    }

    #[test]
    fn it_always_fights_darkbot_style_the_corner_rule_optional() {
        let mut p = profile();
        assert_eq!(
            Fiesta::default().fight_setup(&p).combat,
            GateCombat::DarkBot { corner: true }
        );
        p.fiesta_gate.corner_rule = false;
        assert_eq!(
            Fiesta::default().fight_setup(&p).combat,
            GateCombat::DarkBot { corner: false }
        );
    }

    #[test]
    fn tiers_by_name_bit_and_map() {
        assert_eq!(tier_name(1), "Tranquil");
        assert_eq!(tier_name(5), "Mythic");
        assert_eq!(tier_name(0), "Tier 0");
        assert_eq!(FiestaWindow::wire_level(1), 1);
        assert_eq!(FiestaWindow::wire_level(5), 16);
        assert_eq!(FiestaWindow::wire_level(6), 0);
        assert_eq!(tier_of_map(494), 1);
        assert_eq!(tier_of_map(498), 5);
        assert_eq!(tier_of_map(1), 0);
        assert_eq!(wave_of("-=[ Piñata ]=- \u{2993}12"), Some(12));
        assert_eq!(wave_of("-=[ Piñata ]=- \u{2993} 3 "), Some(3));
        assert_eq!(wave_of("-=[ Piñata ]=-"), None);
    }

    #[test]
    fn hardest_available_is_the_hardest_unlocked_paid_for_and_a_set_tier_only_itself() {
        let w = |coupons, unlocked| FiestaWindow {
            coupons,
            unlocked,
            costs: vec![(1, 10), (2, 20), (4, 30), (8, 40), (16, 50)],
            at: 0,
        };
        // Up to Fierce unlocked (bits 1, 2, 4): the hardest of those paid for.
        assert_eq!(w(100, 7).max_open_tier(), 3);
        assert_eq!(w(0, 0).max_open_tier(), 1);
        let mut profile = profile();
        assert_eq!(pick(&profile, &w(100, 7)), 3);
        assert_eq!(pick(&profile, &w(25, 31)), 2);
        assert_eq!(pick(&profile, &w(5, 31)), 0);
        assert_eq!(
            short_of(&profile, &w(5, 31)),
            "Waiting for Galaxy Coupons: Tranquil costs 10, have 5"
        );
        // Set to Standard: that one, never another.
        profile.fiesta_gate.difficulty = 2;
        assert_eq!(pick(&profile, &w(100, 31)), 2);
        assert_eq!(pick(&profile, &w(15, 31)), 0);
        assert_eq!(
            short_of(&profile, &w(15, 31)),
            "Waiting for Galaxy Coupons: Standard costs 20, have 15"
        );
        // Set to Savage with up to Fierce unlocked: nothing.
        profile.fiesta_gate.difficulty = 4;
        assert_eq!(pick(&profile, &w(100, 7)), 0);
        assert_eq!(
            short_of(&profile, &w(100, 7)),
            "Savage is not unlocked yet - clear Fierce first"
        );
        // A reserve of 80 out of 100: 20 to spend.
        profile.fiesta_gate.difficulty = 0;
        profile.fiesta_gate.coupon_reserve = 80;
        assert_eq!(pick(&profile, &w(100, 31)), 2);
        profile.fiesta_gate.coupon_reserve = 95;
        assert_eq!(pick(&profile, &w(100, 31)), 0);
        assert_eq!(
            short_of(&profile, &w(100, 31)),
            "Waiting for Galaxy Coupons: Tranquil costs 10 + 95 reserve, have 100"
        );
    }

    #[test]
    fn asks_for_its_info_every_minute_until_it_comes_and_goes_to_its_x1() {
        let profile = profile();
        let mut world = world(2);
        let mut gate = FiestaGate::new(1);
        assert_eq!(
            tick(&mut gate, &world, &profile, 1000).fiesta,
            vec![FiestaOrder::Info]
        );
        assert_eq!(tick(&mut gate, &world, &profile, 2000).fiesta, vec![]);
        assert_eq!(
            tick(&mut gate, &world, &profile, 61_001).fiesta,
            vec![FiestaOrder::Info]
        );
        assert_eq!(status(&gate, &profile), "Traveling to entry map");
        let atlas = crate::game::atlas::Atlas::default();
        assert_eq!(gate.travel(&world, &profile, &atlas, 0), Some(1));
        world.fiesta_points = Some(FiestaPoints::default());
        assert_eq!(tick(&mut gate, &world, &profile, 200_000).fiesta, vec![]);
    }

    #[test]
    fn goes_for_the_portal_activating_it_then_waits_10_s_for_the_window_still_jumping() {
        let profile = profile();
        let mut world = at_portal();
        portal_at(&mut world, 3000);
        let mut gate = FiestaGate::new(1);
        // In sight, far: gone for, activated already.
        let orders = tick(&mut gate, &world, &profile, 0);
        assert_eq!(orders.fiesta, vec![FiestaOrder::Open(7)]);
        assert!(orders.move_to.is_some());
        assert_eq!(status(&gate, &profile), "Jumping into Fiesta gate");
        // The window waited for, still going for it; activated every 2.5 s.
        let orders = tick(&mut gate, &world, &profile, 1000);
        assert_eq!(orders.fiesta, vec![]);
        assert!(orders.move_to.is_some());
        assert_eq!(status(&gate, &profile), "Waiting for gate window...");
        assert_eq!(
            tick(&mut gate, &world, &profile, 2500).fiesta,
            vec![FiestaOrder::Open(7)]
        );
        // At it: jumped.
        portal_at(&mut world, 1100);
        assert!(tick(&mut gate, &world, &profile, 4000).jump);
        // 10 s over: a new try.
        tick(&mut gate, &world, &profile, 10_000);
        assert_eq!(status(&gate, &profile), "Jumping into Fiesta gate");
    }

    #[test]
    fn a_portal_the_atlas_says_leads_into_the_gate_is_its_whatever_its_design() {
        let mut world = at_portal();
        world.portals.clear();
        world.portals.insert(
            8,
            Portal {
                x: 1100,
                y: 1000,
                design: 1,
            },
        );
        let floor = Floor {
            leads: [(8, 496)].into(),
            ..Floor::default()
        };
        assert_eq!(portal(&world, &floor).map(|(id, _)| id), Some(8));
        assert_eq!(portal(&world, &Floor::default()).map(|(id, _)| id), None);
        // Design 303: the portal, whatever the atlas knows.
        portal_at(&mut world, 1100);
        assert_eq!(portal(&world, &Floor::default()).map(|(id, _)| id), Some(7));
    }

    #[test]
    fn the_window_held_1_5_s_then_the_tier_entered_and_the_instance_waited_for_15_s() {
        let profile = profile();
        let mut world = at_portal();
        let mut gate = FiestaGate::new(1);
        tick(&mut gate, &world, &profile, 0);
        window(&mut world, 35, 31, &[10, 20, 30, 40, 50], 1000);
        let orders = tick(&mut gate, &world, &profile, 1000);
        assert!(!orders.jump);
        assert_eq!(orders.fiesta, vec![]);
        assert_eq!(
            status(&gate, &profile),
            "\u{29c9}35: Gate ready, entering..."
        );
        let orders = tick(&mut gate, &world, &profile, 2500);
        assert_eq!(orders.fiesta, vec![FiestaOrder::Enter(3)]);
        assert_eq!(
            status(&gate, &profile),
            "[Fierce] \u{29c9}35: Entering Fierce (30 coupons)"
        );
        // Waiting for the instance: no jump, the window not answered again.
        let orders = tick(&mut gate, &world, &profile, 10_000);
        assert!(!orders.jump);
        assert_eq!(orders.fiesta, vec![]);
        assert_eq!(
            status(&gate, &profile),
            "[Fierce] \u{29c9}35: Entering - waiting for the instance"
        );
        // None after 15 s: the portal again.
        let orders = tick(&mut gate, &world, &profile, 17_500);
        assert!(orders.jump);
        assert_eq!(
            status(&gate, &profile),
            "\u{29c9}35: Jumping into Fiesta gate"
        );
    }

    fn tick_at(gate: &mut FiestaGate, world: &World, wall: i64, now: Ms) -> Orders {
        let setup = Setup {
            wall,
            next_reset: 24 * 3_600_000,
            ..Setup::default()
        };
        let mut orders = Orders::default();
        gate.gate_floor(&setup);
        gate.tick(world, &profile(), now, &mut orders);
        orders
    }

    #[test]
    fn too_few_coupons_waits_where_it_is_for_the_daily_reset() {
        let profile = profile();
        let mut world = at_portal();
        window(&mut world, 5, 31, &[10, 20, 30, 40, 50], 0);
        let mut gate = FiestaGate::new(1);
        tick_at(&mut gate, &world, 0, 0);
        let orders = tick_at(&mut gate, &world, 1500, 1500);
        assert_eq!(orders.fiesta, vec![]);
        let short = "Waiting for Galaxy Coupons: Tranquil costs 10, have 5";
        assert_eq!(status(&gate, &profile), format!("\u{29c9}5: {short}"));
        // Hours on: still waiting, no jump, no travel.
        let orders = tick_at(&mut gate, &world, 3_600_000, 3_600_000);
        assert!(!orders.jump);
        assert_eq!(
            status(&gate, &profile),
            format!("\u{29c9}5: {short} - looking again after the daily reset")
        );
        let atlas = crate::game::atlas::Atlas::default();
        assert_eq!(gate.travel(&world, &profile, &atlas, 3_600_000), None);
        // The daily reset: to the portal again.
        let day = 24 * 3_600_000;
        assert!(tick_at(&mut gate, &world, day, day as Ms).jump);
    }

    #[test]
    fn coupons_bought_while_waiting_go_on_at_once() {
        let mut world = at_portal();
        window(&mut world, 5, 31, &[10, 20, 30, 40, 50], 0);
        let mut gate = FiestaGate::new(1);
        tick_at(&mut gate, &world, 0, 0);
        tick_at(&mut gate, &world, 1500, 1500);
        assert!(!tick_at(&mut gate, &world, 60_000, 60_000).jump);
        // Enough for Tranquil now: on to the portal before the reset.
        window(&mut world, 12, 31, &[10, 20, 30, 40, 50], 70_000);
        assert!(tick_at(&mut gate, &world, 120_000, 120_000).jump);
    }

    #[test]
    fn inside_its_tier_wave_and_fight_are_shown_and_out_again_all_starts_over() {
        let profile = profile();
        let mut gate = FiestaGate::new(1);
        let mut inside = world(496);
        spawn(
            &mut inside,
            ShipCreateCommand {
                userId: 9,
                userName: "-=[ Piñata ]=- \u{2993}3".into(),
                npc: true,
                x: 1300,
                y: 1000,
                ..Default::default()
            },
        );
        let orders = tick(&mut gate, &inside, &profile, 1000);
        assert_eq!(orders.fiesta, vec![]);
        assert!(gate.in_gate(&inside));
        assert_eq!(gate.pet_enabled(&inside), Some(true));
        assert_eq!(
            gate.travel(&inside, &profile, &Default::default(), 1000),
            None
        );
        assert!(status(&gate, &profile).starts_with("W3 [Fierce]: "));
        inside.selected = Some(9);
        tick(&mut gate, &inside, &profile, 2000);
        assert_eq!(
            status(&gate, &profile),
            "W3 [Fierce]: -=[ Piñata ]=- \u{2993}3 | 1 NPCs"
        );
        // Out: the info asked for again, the tier and wave gone.
        let mut out = world(1);
        out.fiesta_points = Some(FiestaPoints::default());
        assert_eq!(gate.pet_enabled(&out), None);
        let orders = tick(&mut gate, &out, &profile, 600_000);
        assert_eq!(orders.fiesta, vec![FiestaOrder::Info]);
        assert_eq!(status(&gate, &profile), "Traveling to entry map");
        assert!(gate.daily(&out).is_none());
    }

    #[test]
    fn reached_rewards_are_claimed_every_10_s_unless_off() {
        let mut profile = profile();
        let mut world = world(1);
        world.fiesta_points = Some(FiestaPoints {
            reward_level: 2,
            claimed: vec![1],
        });
        let mut gate = FiestaGate::new(1);
        assert_eq!(
            tick(&mut gate, &world, &profile, 0).fiesta,
            vec![FiestaOrder::Claim]
        );
        assert_eq!(tick(&mut gate, &world, &profile, 5000).fiesta, vec![]);
        assert_eq!(
            tick(&mut gate, &world, &profile, 10_001).fiesta,
            vec![FiestaOrder::Claim]
        );
        // All claimed, or claiming off: none.
        world.fiesta_points.as_mut().unwrap().claimed = vec![1, 2];
        assert_eq!(tick(&mut gate, &world, &profile, 30_000).fiesta, vec![]);
        world.fiesta_points.as_mut().unwrap().claimed = vec![];
        profile.fiesta_gate.auto_claim_rewards = false;
        assert_eq!(tick(&mut gate, &world, &profile, 40_000).fiesta, vec![]);
    }
}
