//! Urgent quest: the server's timed quest, taken at the quest
//! giver and worked by the Quest module on it alone; the ship handed back once the quest is
//! done or gone, its time ran out, or it held the ship too long.
//!
//! It takes the ship only for an offer it can do (of the kinds ticked; objectives the Quest module
//! works; room in the cargo; ten minutes left, unless taken already), and only at a calm moment:
//! not dead, not in a galaxy gate, not in a fight, the hull not low, not while Follow runs. In a
//! galaxy gate run by the Galaxy Gate module, if allowed, it asks the run to leave at the next exit
//! portal and takes the ship outside. Died twice on an offer, it's left alone. Ore a quest wants
//! sold is collected first, then the Ore Seller sells it (a quest wanting more than the hold has
//! and it collects is left).

use std::collections::BTreeSet;

use orbiter_protocol::ConditionType as C;

use crate::api::{ModuleKind, Profile, ServerRestart};
use crate::game::atlas::Atlas;
use crate::game::bot::{Module, Orders};
use crate::game::modules::QuestModule;
use crate::game::modules::gate::GateExit;
use crate::game::modules::quest::{ore_type, ores_known, workable};
use crate::game::quest_giver::QuestGiver;
use crate::game::requests;
use crate::game::said::Said;
use crate::game::travel::Travel;
use crate::game::world::{Ms, Quest, Urgent, World, due, mins};

/// An accept sent: the answer awaited this long, accepts this far apart, given up after.
const ANSWER_WAIT: Ms = 10_000;
const ACCEPT_GAP: Ms = 2000;
const ACCEPT_GIVE_UP: Ms = 300_000;
/// An offer not taken yet with less than this left is left for the next.
const MIN_LEFT: Ms = 600_000;
/// No offer taken this many minutes before the daily server restart, nor after it (a guess).
const RESTART_BEFORE: i32 = 30;
const RESTART_AFTER: i32 = 15;

/// A sale for the quest asked again after this long (the trip done, the ore still wanted).
const SALE_AGAIN: Ms = 60_000;
/// Who asks a galaxy gate run to be left.
const GATE_EXIT: &str = "Urgent quest";
/// Not wanted: the feature off.
const OFF: &str = "not available: the Urgent quest feature is off";
/// The moment in a gate whose run is asked to leave.
const EXIT_ASKED: &str = "inside a galaxy gate: asked it to leave at the next exit portal";

/// The time of day (in minutes) is within the restart window round `restart`.
fn in_restart_window(now: i32, restart: ServerRestart, before: i32, after: i32) -> bool {
    let at = i32::from(restart.hour).rem_euclid(24) * 60 + i32::from(restart.minute).rem_euclid(60);
    let since = (now - at).rem_euclid(1440);
    since <= after || since >= 1440 - before
}

/// The server's time of day, in minutes (noon in tests, away from any restart).
fn time_of_day(world: &World, now: Ms) -> i32 {
    use chrono::Timelike;
    if cfg!(test) {
        return 720;
    }
    let t = world.server_now(now).unwrap_or_default();
    (t.hour() * 60 + t.minute()) as i32
}

pub struct UrgentQuest {
    work: QuestModule,
    giver: QuestGiver,
    /// Holding the ship; the offer taken (its number) and since when, kept over hand-backs.
    holding: bool,
    clock: Option<(u32, Ms)>,
    /// Accepts sent for the offer: the first, the last.
    accepts: Option<(Ms, Ms)>,
    /// An offer refused for good, and why.
    refused: Option<(u32, String)>,
    /// Deaths on a taken offer.
    deaths: (u32, u32),
    was_dead: bool,
    said: Said,
    /// When the Ore Seller was last asked to sell for the quest.
    sale_asked: Option<Ms>,
    /// The gate run asked to leave for the quest.
    exit_asked: bool,
    /// Whether it wants the ship, or why not, as last ticked (Auto Rotation's Urgent quest
    /// rule is due when it does).
    pub wants: Result<(), String>,
}

impl UrgentQuest {
    pub fn new(seed: u64) -> Self {
        Self {
            work: QuestModule::new(seed),
            giver: QuestGiver::default(),
            holding: false,
            clock: None,
            accepts: None,
            refused: None,
            deaths: (0, 0),
            was_dead: false,
            said: Said::default(),
            sale_asked: None,
            exit_asked: false,
            wants: Err(OFF.to_owned()),
        }
    }

    /// The gate run asked to leave, once.
    fn ask_exit(&mut self, gate_exit: &mut GateExit, quest: i32) {
        gate_exit.request(GATE_EXIT);
        if !self.exit_asked {
            self.exit_asked = true;
            tracing::info!(
                "urgent quest: asked the gate run to leave at its next exit portal for quest {quest}"
            );
        }
    }

    /// The gate run no longer asked to leave.
    fn drop_exit(&mut self, gate_exit: &mut GateExit) {
        gate_exit.release(GATE_EXIT);
        self.exit_asked = false;
    }

    fn say(&mut self, what: String) {
        self.said.say("urgent quest", &what);
    }

    /// The ship handed back.
    fn release(&mut self) {
        if self.holding {
            self.holding = false;
            self.work.joined();
            self.work.only = None;
            self.giver = QuestGiver::default();
            self.accepts = None;
            self.sale_asked = None;
        }
    }

    /// A new connection: nothing held.
    pub fn joined(&mut self) {
        self.release();
        self.was_dead = false;
    }

    /// Why this offer isn't one to do, for good or for now.
    fn offer_refusal(
        &mut self,
        u: &Urgent,
        world: &World,
        profile: &Profile,
        now: Ms,
    ) -> Option<String> {
        if let Some((offer, why)) = &self.refused
            && *offer == u.offer
        {
            return Some(why.clone());
        }
        let s = &profile.behaviours.urgent_quest;
        let q = &u.quest;
        let kind = |k: C, m: &str| match k {
            C::KILL_NPC | C::KILL_NPCS | C::KILL | C::KILL_ANY => {
                Some(("NPC killing", s.kill_npcs))
            }
            C::COLLECT => Some(("ore collecting", s.collect_ore)),
            C::COLLECT_LOOT if m.starts_with("resource_ore_") => {
                Some(("ore collecting", s.collect_ore))
            }
            C::COLLECT_LOOT
            | C::CARGO
            | C::COLLECT_BONUS_BOX
            | C::COLLECT_BONUS_BOX_TYPE
            | C::COLLECT_BOOTY_BOX_TYPE
            | C::COLLECT_SHIP_LOOT
            | C::COLLECT_SHIP_DESIGN_LOOT => Some(("box collecting", s.collect_boxes)),
            C::SELL_ORE => Some(("ore selling", s.sell_ore)),
            _ => None,
        };
        let died = || {
            (self.deaths.0 == u.offer && self.deaths.1 >= 2)
                .then(|| "declined: the ship died twice on it".to_owned())
        };
        let turned_off = || {
            q.conditions.values().find_map(|c| {
                let m = c.matches.first().map_or("", String::as_str);
                match kind(c.kind, m) {
                    Some((name, false)) => {
                        Some(format!("skipped: it needs {name}, which is turned off"))
                    }
                    _ => None,
                }
            })
        };
        let final_why = died()
            .or_else(turned_off)
            .or_else(|| sale_refusal(q, world, profile).map(Into::into))
            .or_else(|| {
                (!doable(q))
                    .then(|| "skipped: its objectives are not ones the Quest module works".into())
            });
        if let Some(why) = final_why {
            self.refused = Some((u.offer, why.clone()));
            return Some(why);
        }
        // Room in the cargo for the ore it collects (one, for cargo boxes).
        let ore_loot = |m: Option<&String>| m.is_some_and(|m| m.starts_with("resource_ore_"));
        let ore: i64 = (q.conditions.values())
            .filter(|c| {
                c.open()
                    && (c.kind == C::COLLECT
                        || (c.kind == C::COLLECT_LOOT && ore_loot(c.matches.first())))
            })
            .map(|c| (c.goal - c.progress).max(0))
            .sum();
        let boxes = (q.conditions.values()).any(|c| c.open() && c.kind == C::CARGO);
        let need = ore.max(i64::from(boxes));
        if let Some(hero) = &world.hero
            && hero.cargo_max > 0
            && need > i64::from(hero.cargo_max - hero.cargo)
        {
            return Some("waiting: the cargo has no room for it".into());
        }
        let taken = self.clock.is_some_and(|(offer, _)| offer == u.offer);
        if !taken && !u.running(now) && u.left(now).is_some_and(|left| left < MIN_LEFT) {
            return Some(
                "only a few minutes left on the offer: the next one is taken instead".into(),
            );
        }
        if !taken
            && !u.running(now)
            && in_restart_window(
                time_of_day(world, now),
                profile.server_restart,
                RESTART_BEFORE,
                RESTART_AFTER,
            )
        {
            return Some("the server restart is near".into());
        }
        None
    }

    /// Why not to take the ship right now.
    fn moment_refusal(world: &World, profile: &Profile) -> Option<&'static str> {
        let hero = world.hero.as_ref()?;
        if world.death.is_some() {
            return Some("the ship is destroyed: waiting for the revive");
        }
        if world.in_galaxy_gate() {
            return Some(if !profile.behaviours.urgent_quest.allow_in_gates {
                "inside a galaxy gate (allowed only with \"Also inside galaxy gates\")"
            } else if profile.module != ModuleKind::GalaxyGate {
                "inside a gate whose run would be lost by leaving"
            } else {
                EXIT_ASKED
            });
        }
        if profile.module == ModuleKind::Follow {
            return Some("the running module follows its master (Follow)");
        }
        let attacked = world.under_fire();
        if world.attacking.is_some() || attacked {
            return Some("in a fight: waiting for it to end");
        }
        let low = u64::from(profile.safety.repair_hp_below_percent);
        if hero.hitpoints_max > 0
            && (hero.hitpoints.max(0) as u64) * 100 < low * hero.hitpoints_max as u64
        {
            return Some("the hull is below the repair level");
        }
        None
    }

    /// `true` while it doesn't need the ship. `refusal`: why Auto Rotation's plan doesn't let
    /// it have the ship now, handed back if held.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        travel: &mut Travel,
        gate_exit: &mut GateExit,
        world: &World,
        profile: &Profile,
        atlas: &Atlas,
        now: Ms,
        refusal: Option<&str>,
        orders: &mut Orders,
    ) -> bool {
        let s = &profile.behaviours.urgent_quest;
        let offered = world
            .urgent
            .as_ref()
            .filter(|u| u.acceptable(now) || u.running(now));
        let (true, Some(u)) = (s.enabled, offered) else {
            self.wants = Err(if s.enabled {
                "no urgent quest offered".to_owned()
            } else {
                OFF.to_owned()
            });
            self.drop_exit(gate_exit);
            if self.holding {
                self.say("the quest is over: handing back".into());
            }
            self.release();
            return true;
        };
        // Deaths on a taken offer.
        let dead = world.death.is_some();
        if self.holding && dead && !self.was_dead {
            if self.deaths.0 != u.offer {
                self.deaths = (u.offer, 0);
            }
            self.deaths.1 += 1;
            tracing::info!(
                "urgent quest: the ship died on quest {} ({})",
                u.quest.id,
                self.deaths.1
            );
        }
        self.was_dead = dead;
        if let Some(why) = self.offer_refusal(u, world, profile, now) {
            self.wants = Err(why.clone());
            self.drop_exit(gate_exit);
            self.say(format!("quest {}: {why}", u.quest.id));
            self.release();
            return true;
        }
        self.wants = Ok(());
        if let Some(why) = refusal {
            self.drop_exit(gate_exit);
            let what = if self.holding {
                "handing back"
            } else {
                "waits"
            };
            self.say(format!("quest {} {what}: {why}", u.quest.id));
            self.release();
            return true;
        }
        if !self.holding {
            let refusal = Self::moment_refusal(world, profile);
            if refusal == Some(EXIT_ASKED) {
                self.ask_exit(gate_exit, u.quest.id);
            } else {
                self.drop_exit(gate_exit);
            }
            if let Some(why) = refusal {
                self.say(format!("quest {} waits: {why}", u.quest.id));
                return true;
            }
            self.holding = true;
            if self.clock.is_none_or(|(offer, _)| offer != u.offer) {
                self.clock = Some((u.offer, now));
            }
            self.say(format!("taking the ship for quest {}", u.quest.id));
        }
        let since = self.clock.map_or(now, |(_, at)| at);
        if now >= since + mins(s.give_up_min.max(1)) {
            let why = format!("gave up: it held the ship {} min", s.give_up_min.max(1));
            self.refused = Some((u.offer, why.clone()));
            self.say(format!("quest {}: {why}", u.quest.id));
            self.release();
            return true;
        }
        if u.running(now) {
            self.work_on(u, travel, world, profile, atlas, now, orders);
        } else {
            self.accept(u, travel, world, profile, atlas, now, orders);
        }
        false
    }

    /// To the quest giver, then the accept, paced.
    #[allow(clippy::too_many_arguments)]
    fn accept(
        &mut self,
        u: &Urgent,
        travel: &mut Travel,
        world: &World,
        profile: &Profile,
        atlas: &Atlas,
        now: Ms,
        orders: &mut Orders,
    ) {
        if world.quest_givers.is_empty() {
            self.giver.visit(now, false);
            self.giver.tick(travel, world, profile, atlas, now, orders);
            self.say(format!(
                "quest {}: to the quest giver to take it",
                u.quest.id
            ));
            return;
        }
        let (first, last) = self.accepts.unwrap_or((now, 0));
        if last > 0 && now >= first + ACCEPT_GIVE_UP {
            let why = "gave up: the server didn't take it in 5 min at the quest giver".to_owned();
            self.refused = Some((u.offer, why));
            return;
        }
        let in_flight = last > 0 && now < last + ANSWER_WAIT;
        if !in_flight && (last == 0 || now >= last + ACCEPT_GAP) {
            orders.request(requests::accept_urgent(u.quest.id));
            self.accepts = Some((first, now));
            self.say(format!("accepting quest {}", u.quest.id));
        }
    }

    /// The Quest module on this quest alone; objectives done but one to hand in at the giver:
    /// there.
    #[allow(clippy::too_many_arguments)]
    fn work_on(
        &mut self,
        u: &Urgent,
        travel: &mut Travel,
        world: &World,
        profile: &Profile,
        atlas: &Atlas,
        now: Ms,
        orders: &mut Orders,
    ) {
        let q = world.quests.get(&u.quest.id).unwrap_or(&u.quest);
        // Collected first; then the ore it wants sold, by the Ore Seller.
        if !workable(q)
            && let Some((ore, _)) = sale(q)
        {
            if due(self.sale_asked, SALE_AGAIN, now) {
                self.sale_asked = Some(now);
                orders.sell_for_quest = Some(ore);
            }
            self.say(format!(
                "quest {}: having the Ore Seller sell ore {ore}",
                u.quest.id
            ));
            return;
        }
        if !workable(q) {
            let hand_in =
                (q.conditions.values()).any(|c| c.open() && c.kind == C::VISIT_QUEST_GIVER);
            if hand_in && world.quest_givers.is_empty() {
                self.giver.visit(now, false);
                self.giver.tick(travel, world, profile, atlas, now, orders);
            }
            self.say(format!(
                "quest {}: objectives done, waiting for the server",
                u.quest.id
            ));
            return;
        }
        self.work.only = Some(BTreeSet::from([u.quest.id]));
        let map = self.work.travel(world, profile, atlas, now);
        if travel.tick_to(map, world, profile, atlas, now, orders) {
            self.work.tick(world, profile, now, orders);
        }
        self.say(format!("working quest {}", u.quest.id));
    }
}

/// Objectives the Quest module works, or only selling or handing in at the giver left.
fn doable(q: &Quest) -> bool {
    workable(q)
        || (q.conditions.values()).filter(|c| c.open()).all(|c| {
            matches!(
                c.kind,
                C::SELL_ORE
                    | C::VISIT_QUEST_GIVER
                    | C::ON_MAP
                    | C::TIMER
                    | C::HASTE
                    | C::COUNTDOWN
                    | C::REAL_TIME_HASTE
            )
        })
}

/// The ore the quest wants sold (`OreType`), and how many: its first open sell condition.
fn sale(q: &Quest) -> Option<(i32, i64)> {
    let c = (q.conditions.values()).find(|c| c.open() && c.kind == C::SELL_ORE)?;
    let ore = ore_type(c.matches.first()?)?;
    Some((ore, (c.goal - c.progress).max(0)))
}

/// Why its sale can't be done: the ore not known (the client's quest
/// texts not read yet, or an id they don't name: accepted, it would idle), the Ore Seller off,
/// or less of the ore aboard than wanted, with what the quest collects of it.
fn sale_refusal(q: &Quest, world: &World, profile: &Profile) -> Option<&'static str> {
    sale_refusal_known(q, world, profile, ores_known())
}

/// [`sale_refusal`], the ore ids `known` or not.
fn sale_refusal_known(
    q: &Quest,
    world: &World,
    profile: &Profile,
    known: bool,
) -> Option<&'static str> {
    let selling = (q.conditions.values()).any(|c| c.open() && c.kind == C::SELL_ORE);
    let Some((ore, units)) = sale(q) else {
        return selling.then_some(if known {
            "skipped: it wants an ore sold that isn't known"
        } else {
            "skipped: ore ids not known yet"
        });
    };
    if units == 0 {
        return None;
    }
    if !profile.ore_seller.enabled {
        return Some("skipped: it wants ore sold and the Ore Seller is off");
    }
    let have = world.ores.get(&ore).copied().unwrap_or(0);
    let collects: i64 = (q.conditions.values())
        .filter(|c| c.open() && c.kind == C::COLLECT)
        .filter(|c| c.matches.first().and_then(|m| ore_type(m)) == Some(ore))
        .map(|c| (c.goal - c.progress).max(0))
        .sum();
    (have + collects < units).then_some(
        "skipped: it wants ore sold that the hold doesn't have and the quest doesn't collect",
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;
    use crate::game::world::QuestCondition;
    use orbiter_protocol::ShipInitializationCommand;

    fn quest(kind: C, matches: &[&str]) -> Quest {
        let c = QuestCondition {
            id: 1,
            kind,
            matches: matches.iter().map(|m| (*m).to_owned()).collect(),
            goal: 10,
            progress: 0,
            active: true,
            completed: false,
            children: vec![],
        };
        Quest {
            id: 9,
            kind: 8,
            conditions: [(1, c)].into(),
            ..Quest::default()
        }
    }

    fn world(quest: Quest, left_s: Ms) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: 5,
            factionId: 2,
            hitPoints: 1000,
            hitMax: 1000,
            cargoSpaceMax: 100,
            ..Default::default()
        });
        world.urgent = Some(Urgent {
            quest,
            status: 1,
            ends_at: Some(left_s * 1000),
            offer: 1,
        });
        world
    }

    fn profile() -> Profile {
        let mut p = Profile::default();
        p.behaviours.urgent_quest.enabled = true;
        p
    }

    fn take(world: &World, profile: &Profile, urgent: &mut UrgentQuest) -> bool {
        let mut orders = Orders::default();
        !urgent.tick(
            &mut Travel::new(1),
            &mut GateExit::default(),
            world,
            profile,
            &Atlas::known(),
            0,
            None,
            &mut orders,
        )
    }

    #[test]
    fn no_offer_near_the_daily_server_restart() {
        let at = |h: i32, m: i32| h * 60 + m;
        let r = ServerRestart::default();
        assert!(!in_restart_window(at(4, 59), r, 30, 15));
        assert!(in_restart_window(at(5, 0), r, 30, 15));
        assert!(in_restart_window(at(5, 45), r, 30, 15));
        assert!(!in_restart_window(at(5, 46), r, 30, 15));
        // Round midnight.
        let r = ServerRestart {
            hour: 0,
            minute: 10,
        };
        assert!(in_restart_window(at(23, 50), r, 30, 15));
        assert!(in_restart_window(at(0, 20), r, 30, 15));
        assert!(!in_restart_window(at(12, 0), r, 30, 15));
    }

    #[test]
    fn takes_an_offer_it_can_do_and_leaves_the_rest() {
        crate::game::modules::quest::client_ores();
        // Kill 10 Lordakia, an hour left: taken.
        let w = world(quest(C::KILL_NPC, &["2"]), 3600);
        assert!(take(&w, &profile(), &mut UrgentQuest::new(1)));
        // NPC killing turned off: left, for good.
        let mut p = profile();
        p.behaviours.urgent_quest.kill_npcs = false;
        let mut urgent = UrgentQuest::new(1);
        assert!(!take(&w, &p, &mut urgent));
        assert!(urgent.refused.is_some());
        // 10 Prometium to sell: not without the Ore Seller, nor without the ore aboard.
        let mut w = world(quest(C::SELL_ORE, &["1"]), 3600);
        assert!(!take(&w, &profile(), &mut UrgentQuest::new(1)));
        let mut p = profile();
        p.ore_seller.enabled = true;
        assert!(!take(&w, &p, &mut UrgentQuest::new(1)));
        w.ores.insert(0, 20);
        assert!(take(&w, &p, &mut UrgentQuest::new(1)));
        // Five minutes left: the next one.
        let w = world(quest(C::KILL_NPC, &["2"]), 300);
        assert!(!take(&w, &profile(), &mut UrgentQuest::new(1)));
        // Prometium for more than the cargo holds: waits.
        let mut q = quest(C::COLLECT, &["1"]);
        q.conditions.get_mut(&1).unwrap().goal = 500;
        let w = world(q, 3600);
        assert!(!take(&w, &profile(), &mut UrgentQuest::new(1)));
        // Turned off: never.
        let w = world(quest(C::KILL_NPC, &["2"]), 3600);
        assert!(!take(&w, &Profile::default(), &mut UrgentQuest::new(1)));
    }

    #[test]
    fn an_ore_sale_is_refused_while_its_ore_is_not_known() {
        crate::game::modules::quest::client_ores();
        let mut p = profile();
        p.ore_seller.enabled = true;
        let mut w = world(quest(C::SELL_ORE, &["1"]), 3600);
        w.ores.insert(0, 20);
        let q = quest(C::SELL_ORE, &["1"]);
        assert_eq!(sale_refusal_known(&q, &w, &p, true), None);
        // The quest texts not read yet: the ids mean nothing.
        let unknown = quest(C::SELL_ORE, &["99"]);
        assert_eq!(
            sale_refusal_known(&unknown, &w, &p, false),
            Some("skipped: ore ids not known yet")
        );
        assert_eq!(
            sale_refusal_known(&unknown, &w, &p, true),
            Some("skipped: it wants an ore sold that isn't known")
        );
        // No sale in it: nothing to refuse.
        let kill = quest(C::KILL_NPC, &["2"]);
        assert_eq!(sale_refusal_known(&kill, &w, &p, false), None);
        // Taken, it would idle: not taken.
        let w = world(unknown, 3600);
        assert!(!take(&w, &p, &mut UrgentQuest::new(1)));
    }

    #[test]
    fn inside_a_galaxy_gate_only_if_allowed_asking_the_run_to_leave() {
        let mut w = world(quest(C::KILL_NPC, &["2"]), 3600);
        w.map_id = Some(51);
        let tick = |p: &Profile, urgent: &mut UrgentQuest, exit: &mut GateExit| {
            let mut orders = Orders::default();
            !urgent.tick(
                &mut Travel::new(1),
                exit,
                &w,
                p,
                &Atlas::known(),
                0,
                None,
                &mut orders,
            )
        };
        // Not allowed: waits, asking nothing.
        let mut p = profile();
        p.module = ModuleKind::GalaxyGate;
        let (mut urgent, mut exit) = (UrgentQuest::new(1), GateExit::default());
        assert!(!tick(&p, &mut urgent, &mut exit));
        assert!(!exit.wants_exit());
        // Allowed, another module on the map: its run would be lost.
        p.behaviours.urgent_quest.allow_in_gates = true;
        p.module = ModuleKind::NpcKiller;
        assert!(!tick(&p, &mut urgent, &mut exit));
        assert!(!exit.wants_exit());
        // Allowed, the Galaxy Gate module's run: asked to leave; let go once out of the gate.
        p.module = ModuleKind::GalaxyGate;
        assert!(!tick(&p, &mut urgent, &mut exit));
        assert_eq!(exit.owners(), ["Urgent quest"]);
        let mut w = w.clone();
        w.map_id = Some(1);
        let mut orders = Orders::default();
        let free = urgent.tick(
            &mut Travel::new(1),
            &mut exit,
            &w,
            &p,
            &Atlas::known(),
            0,
            None,
            &mut orders,
        );
        assert!(!free);
        assert!(!exit.wants_exit());
    }

    #[test]
    fn a_running_rotation_plan_lets_it_take_the_ship_only_on_its_turn() {
        let w = world(quest(C::KILL_NPC, &["2"]), 3600);
        let mut urgent = UrgentQuest::new(1);
        let mut tick = |refusal| {
            let mut orders = Orders::default();
            let exit = &mut GateExit::default();
            let atlas = Atlas::known();
            !(urgent.tick(
                &mut Travel::new(1),
                exit,
                &w,
                &profile(),
                &atlas,
                0,
                refusal,
                &mut orders,
            ))
        };
        // Another rule's turn: it wants the ship, but waits.
        assert!(!tick(Some("Auto Rotation: NPC event (any) comes first")));
        // Its turn: taken; another rule due: handed back.
        assert!(tick(None));
        assert!(!tick(Some("Auto Rotation: prime time comes first")));
        assert_eq!(urgent.wants, Ok(()));
        assert!(!urgent.holding);
    }
}
