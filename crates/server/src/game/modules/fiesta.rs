//! The Fiesta Gate module (`Birthday2025*` on the wire) on the gate engine (see [`super::gate`]).
//! Outside, the gate's info (its activity rewards) is asked for every minute until it comes,
//! reached activity rewards are claimed (Auto-claim rewards), and the ship goes to its company's
//! X-1 and jumps the Fiesta portal, opening its window there (the portal activated as a map asset);
//! the window held 1.5 s, the module enters the tier set (the hardest unlocked by default), at most
//! the hardest unlocked and the hardest the Galaxy Coupons pay for above the reserve. With none
//! paid for: "Not enough Galaxy Coupons", looked at again after 5 minutes. Inside, the engine
//! fights each wave, collecting nothing, idling in the middle of the map, the P.E.T. out; the
//! server ejects the ship once it's done.
//!
//! No daily key, no "no attempts" action, no Auto Rotation rule. The gate's maps are 494–498
//! ("Fiesta I"–"V"), taken to be the tiers in order (a guess), entered through design 303 on the
//! X-1 maps. NPCs are fought as the NPC table has them.

use super::gate::{
    ENTER_WAIT, Entry, FightSetup, Floor, Gate, GateKind, GateRun, Outside, WindowEntry, at_portal,
    wave_no,
};
use crate::api::Profile;
use crate::game::bot::{FiestaOrder, Orders};
use crate::game::company::home_map;
use crate::game::world::{FiestaWindow, Ms, World, due};

/// The Fiesta Gate module.
pub type FiestaGate = GateRun<Fiesta>;

impl FiestaGate {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Fiesta::default(), seed)
    }
}

/// The gate's maps, a tier each, Tranquil to Mythic (the order a guess).
const MAPS: [u32; 5] = [494, 495, 496, 497, 498];

/// The gate: the Fiesta portal (design 303, on X-1) opens its window.
static GATE: Gate = Gate {
    key: "fiesta_gate",
    maps: &MAPS,
    entry: Entry::Window(303),
};

/// The gate's info asked for at most this often while none came.
const INFO_GAP: Ms = 60_000;
/// Rewards claimed at most this often.
const CLAIM_GAP: Ms = 10_000;
/// At the portal, it's activated at most this often.
const OPEN_GAP: Ms = 2500;
/// With too few coupons, looked at again after this long.
const NO_COUPONS: Ms = 300_000;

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

/// The wave an NPC's name says it's from: the number after its last `⦓` (the names themselves a
/// guess).
fn wave_of(name: &str) -> Option<u32> {
    let (_, rest) = name.rsplit_once('\u{2993}')?;
    rest.trim().parse().ok()
}

/// The tier to enter: the one set (0: the hardest, Mythic), at most the hardest unlocked and paid
/// for, then lower while it costs more than the coupons above the reserve; 0: none.
fn pick(profile: &Profile, w: &FiestaWindow) -> i32 {
    let s = &profile.fiesta_gate;
    let want = match s.difficulty {
        0 => 5,
        set => i32::from(set),
    };
    let mut tier = w.affordable_tier(want);
    if tier <= 0 {
        return 0;
    }
    let budget = w.coupons - i32::try_from(s.coupon_reserve).unwrap_or(i32::MAX);
    while tier >= 1 && w.cost(tier) > budget {
        tier -= 1;
    }
    tier.max(0)
}

/// The gate, with the ship on one of its maps.
fn gate_of(world: &World) -> Option<&'static Gate> {
    world.map_id.filter(|&m| tier_of_map(m) > 0).map(|_| &GATE)
}

/// The Fiesta Gate kind: the info and claims asked for, the window answered, the run's tier.
#[derive(Default)]
pub struct Fiesta {
    info_asked: Option<Ms>,
    claimed_at: Option<Ms>,
    /// At the portal since (the window waited for), and when last activated.
    /// The portal jumped, the window answered.
    window: WindowEntry,
    opened_at: Option<Ms>,
    /// The enter request, when.
    entering: Option<Ms>,
    /// Too few coupons: looked at again then.
    no_coupons_until: Option<Ms>,
    tier: i32,
    wave: u32,
    started: Option<Ms>,
    was_inside: bool,
    /// What it says (logged by the engine with Log status).
    status: Option<String>,
}

impl Fiesta {
    /// The window, if one came within 30 s that's not been answered.
    fn ready<'w>(&self, world: &'w World, now: Ms) -> Option<&'w FiestaWindow> {
        (world.fiesta.as_ref()).filter(|w| self.window.fresh(w.at, now))
    }

    /// The status, not logged (the engine logs it with "Log status").
    fn show(&mut self, what: impl Into<String>) {
        self.status = Some(what.into());
    }

    /// After a run: ready for the next.
    fn reset(&mut self) {
        self.entering = None;
        self.window.reset();
        (self.tier, self.wave, self.started) = (0, 0, None);
    }
}

impl GateKind for Fiesta {
    /// The P.E.T. out in the gate.
    fn pet_enabled(&self, world: &World) -> Option<bool> {
        gate_of(world).is_some().then_some(true)
    }

    const NAME: &'static str = "fiesta gate";

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        gate_of(world)
    }

    fn pre_tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        self.status = None;
        let inside = self.inside(world).is_some();
        if inside {
            self.entering = None;
            let tier = world.map_id.map_or(0, tier_of_map);
            if tier > 0 {
                self.tier = tier;
            }
            self.started.get_or_insert(now);
            let npcs: Vec<_> = world.ships.values().filter(|n| n.npc).collect();
            self.wave = (npcs.iter())
                .filter_map(|n| wave_of(&n.name))
                .fold(self.wave, u32::max);
            let mut line = tier_name(self.tier);
            if self.wave > 0 {
                line += &format!(", wave {}", self.wave);
            }
            self.show(format!("{line}: Clearing, {} NPCs left", npcs.len()));
        } else {
            if self.was_inside {
                // Out again: the info asked for anew.
                let secs = self.started.map_or(0, |at| now.saturating_sub(at) / 1000);
                tracing::info!("{}: run finished after {secs}s", Self::NAME);
                self.reset();
                self.info_asked = Some(now);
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
        self.was_inside = inside;
        false
    }

    fn outside(
        &mut self,
        _world: &World,
        _profile: &Profile,
        now: Ms,
        _floor: &Floor,
        _orders: &mut Orders,
    ) -> Outside {
        if let Some(until) = self.no_coupons_until {
            if now < until {
                let secs = (until - now) / 1000;
                return Outside::Wait(format!("Not enough Galaxy Coupons, retrying in {secs}s"));
            }
            self.no_coupons_until = None;
        }
        if let Some(at) = self.entering {
            if now < at + ENTER_WAIT {
                return Outside::Wait("Entering - waiting for the instance".into());
            }
            tracing::info!("{}: no instance after the enter request", Self::NAME);
            self.reset();
        }
        // On the way (said unless something else is).
        if self.status.is_none() {
            self.show("Traveling to entry map");
        }
        Outside::Go(&GATE)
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
        // The window's open: held 1.5 s, then the tier asked for.
        if let Some(w) = self.ready(world, now) {
            if !self.window.held(now) {
                self.show("Gate ready, entering...");
                return true;
            }
            self.window.answer(w.at);
            let tier = pick(profile, w);
            if tier <= 0 {
                self.no_coupons_until = Some(now + NO_COUPONS);
                tracing::info!("{}: Not enough Galaxy Coupons", Self::NAME);
                self.show("Not enough Galaxy Coupons");
                return true;
            }
            // As the server refuses.
            if tier > w.max_open_tier() || !w.can_afford(tier) {
                tracing::info!("{}: Cannot enter gate", Self::NAME);
                self.show("Cannot enter gate");
                return true;
            }
            orders.fiesta.push(FiestaOrder::Enter(tier));
            self.reset();
            (self.entering, self.tier, self.started) = (Some(now), tier, Some(now));
            let what = format!("Entering {} ({} coupons)", tier_name(tier), w.cost(tier));
            tracing::info!("{}: {what}", Self::NAME);
            self.show(what);
            return true;
        }
        self.window.ready_at = None;
        let (Some((&id, portal)), Some(_)) = (
            (world.portals.iter()).find(|(_, p)| Entry::Window(p.design) == GATE.entry),
            world.hero.as_ref(),
        ) else {
            self.show("Traveling to entry map");
            return false;
        };
        let there = at_portal(world, portal, now);
        // At the portal, its window opened now and then: activated as a map asset by the portal's
        // id, as well as jumped.
        if there && due(self.opened_at, OPEN_GAP, now) {
            self.opened_at = Some(now);
            orders.fiesta.push(FiestaOrder::Open(id));
        }
        if let Some(why) = self.window.approach(world, Some(portal), now) {
            self.show(why);
            return true;
        }
        self.show("Jumping into Fiesta gate");
        false
    }

    /// The company's X-1; none in the gate.
    fn entry_map(&self, world: &World, _profile: &Profile) -> Option<u32> {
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
    use crate::game::modules::npc_killer::GateCombat;
    use crate::game::testing::{spawn, with_hero};
    use crate::game::world::{FiestaPoints, Portal};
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

    fn portal(world: &mut World) {
        world.portals.insert(
            7,
            Portal {
                x: 1100,
                y: 1000,
                design: 303,
            },
        );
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
        assert_eq!(wave_of("-=[ Piñata ]=-"), None);
    }

    #[test]
    fn the_tier_is_the_hardest_unlocked_and_paid_for_above_the_reserve() {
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
        // Set to Standard: no harder.
        profile.fiesta_gate.difficulty = 2;
        assert_eq!(pick(&profile, &w(100, 31)), 2);
        // A reserve of 80 out of 100: 20 to spend.
        profile.fiesta_gate.difficulty = 0;
        profile.fiesta_gate.coupon_reserve = 80;
        assert_eq!(pick(&profile, &w(100, 31)), 2);
        profile.fiesta_gate.coupon_reserve = 95;
        assert_eq!(pick(&profile, &w(100, 31)), 0);
    }

    #[test]
    fn asks_for_its_info_jumps_and_opens_the_portal_then_enters_the_tier() {
        let profile = profile();
        let mut world = world(1);
        let mut gate = FiestaGate::new(1);
        // No info yet: asked for, once a minute; the X-1 is where it goes.
        let orders = tick(&mut gate, &world, &profile, 1000);
        assert_eq!(orders.fiesta, vec![FiestaOrder::Info]);
        assert_eq!(tick(&mut gate, &world, &profile, 2000).fiesta, vec![]);
        assert_eq!(
            tick(&mut gate, &world, &profile, 61_000).fiesta,
            vec![FiestaOrder::Info]
        );
        world.fiesta_points = Some(FiestaPoints::default());
        let atlas = crate::game::atlas::Atlas::default();
        assert_eq!(gate.travel(&world, &profile, &atlas, 0), Some(1));
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Traveling to entry map")
        );
        // At the portal: jumped and activated, then the window waited for.
        portal(&mut world);
        let orders = tick(&mut gate, &world, &profile, 70_000);
        assert!(orders.jump);
        assert_eq!(orders.fiesta, vec![FiestaOrder::Open(7)]);
        let orders = tick(&mut gate, &world, &profile, 71_000);
        assert!(!orders.jump);
        assert_eq!(orders.fiesta, vec![]);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Waiting for gate window...")
        );
        assert_eq!(
            tick(&mut gate, &world, &profile, 72_500).fiesta,
            vec![FiestaOrder::Open(7)]
        );
        // The window: held 1.5 s, then the hardest tier paid for.
        window(&mut world, 35, 31, &[10, 20, 30, 40, 50], 73_000);
        assert_eq!(tick(&mut gate, &world, &profile, 73_000).fiesta, vec![]);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Gate ready, entering...")
        );
        let orders = tick(&mut gate, &world, &profile, 74_500);
        assert_eq!(orders.fiesta, vec![FiestaOrder::Enter(3)]);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Entering Fierce (30 coupons)")
        );
        // Then waiting for the instance, no jump, the window not answered again.
        let orders = tick(&mut gate, &world, &profile, 76_000);
        assert!(!orders.jump);
        assert_eq!(orders.fiesta, vec![]);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Entering - waiting for the instance")
        );
    }

    #[test]
    fn too_few_coupons_waits_5_minutes() {
        let profile = profile();
        let mut world = world(1);
        world.fiesta_points = Some(FiestaPoints::default());
        portal(&mut world);
        window(&mut world, 5, 31, &[10, 20, 30, 40, 50], 0);
        let mut gate = FiestaGate::new(1);
        tick(&mut gate, &world, &profile, 0);
        let orders = tick(&mut gate, &world, &profile, 1500);
        assert_eq!(orders.fiesta, vec![]);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Not enough Galaxy Coupons")
        );
        let orders = tick(&mut gate, &world, &profile, 61_500);
        assert!(!orders.jump);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Not enough Galaxy Coupons, retrying in 240s")
        );
        // The 5 minutes over: to the portal again.
        assert!(tick(&mut gate, &world, &profile, 301_500).jump);
    }

    #[test]
    fn inside_its_tier_and_wave_are_shown_and_out_again_the_info_is_asked_for() {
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
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Fierce, wave 3: Clearing, 1 NPCs left")
        );
        // Out: the info asked for again.
        let mut out = world(1);
        out.fiesta_points = Some(FiestaPoints::default());
        assert_eq!(gate.pet_enabled(&out), None);
        let orders = tick(&mut gate, &out, &profile, 600_000);
        assert_eq!(orders.fiesta, vec![FiestaOrder::Info]);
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
            tick(&mut gate, &world, &profile, 10_000).fiesta,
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
