//! A visit to the quest giver: to the company's
//! home map, to the giver's station until the server says it's in range (or 100 near), then
//! the giver opened (`MapAssetActivationRequest` with `QuestGiverApproachedRequest`), once per
//! visit. There the server lists every quest; what an available one asks for is asked, one a
//! second (as a player looks through them; for the Quest module only its quests to take), and the Quest module's quests to take are taken,
//! 2 s apart, while there are slots, best fit first (see [`pick`]). Asked for by hand (the account's Quests tab: it stays 2
//! min, for quests to be taken by hand) or by the Quest module (it leaves once done).

use std::collections::BTreeSet;

use super::atlas::Atlas;
use super::bot::Orders;
use super::said::Said;
use super::travel::Travel;
use super::world::{Ms, World, map_name};
use crate::api::Profile;
use crate::game::company::HOME_MAPS;
use crate::game::geometry::distance;
use crate::game::requests;

/// The company home maps: 1-1, 2-1, 3-1.
/// Near enough to open it, and when to fly closer.
const IN_RANGE: f64 = 100.0;
const MOVE_OVER: f64 = 60.0;
/// A visit not done in this long is given up; once there, it stays this long, for quests to
/// be taken (they're taken only in its range).
const GIVE_UP: Ms = 600_000;
const STAY: Ms = 120_000;
/// Asking about a quest, and taking one, this often at most; the list awaited this long.
const INFO_GAP: Ms = 1000;
const ACCEPT_GAP: Ms = 2000;
/// A quest asked about, its answer awaited this long at most.
const INFO_WAIT: Ms = 5000;
const SETTLE: Ms = 5000;
/// The giver's list not come this long after opening it: opened again; at most this long waited.
const LIST_AGAIN: Ms = 10_000;
const LIST_WAIT: Ms = 30_000;
/// After the list came, this long for the rest of it (the offers can come after the running ones).
const LIST_SETTLE: Ms = 3000;

#[derive(Default)]
pub struct QuestGiver {
    /// Visits asked for by hand count (the crew's own, not another behaviour's).
    by_hand: bool,
    /// The visit asked for: since when; when it got there.
    since: Option<Ms>,
    there: Option<Ms>,
    /// Asked by hand (it stays); quests asked about and taken on this visit, when last.
    manual: bool,
    asked: BTreeSet<i32>,
    taken: BTreeSet<i32>,
    last: Ms,
    /// Visits asked for by hand, handled so far (the world counts them).
    handled: u32,
    said: Said,
    /// The map whose giver is visited (a mission center's), the home map's otherwise.
    map: Option<u32>,
    /// The quest the visit is to take (another module's): held already, it's over.
    quest: Option<i32>,
    /// Opened again, its list not having come.
    reopened: bool,
}

impl QuestGiver {
    /// The crew's: visits asked for by hand count too.
    pub fn by_hand() -> Self {
        Self {
            by_hand: true,
            ..Self::default()
        }
    }

    /// A visit asked for: by hand, or by the Quest module.
    pub fn visit(&mut self, now: Ms, manual: bool) {
        self.since.get_or_insert(now);
        self.manual |= manual;
    }

    /// The visit is to the giver on this map (the home map's: `None`).
    pub fn on_map(&mut self, map: Option<u32>) {
        self.map = map;
    }

    /// The visit is to take this quest.
    pub fn to_take(&mut self, quest: Option<i32>) {
        self.quest = quest;
    }

    /// What the visit is at, for the status.
    pub fn status(&self) -> Option<String> {
        let what = self.said.get()?;
        Some(match self.map {
            Some(map) => format!("the {} quest giver: {what}", map_name(map)),
            None => format!("the quest giver: {what}"),
        })
    }

    /// Joined another game server (a jump to a map on another one): the visit goes on, what was
    /// seen and done at the giver and the asks counted (the old world's) start afresh.
    pub fn joined(&mut self) {
        let (since, manual, map, quest) = (self.since, self.manual, self.map, self.quest);
        *self = Self {
            by_hand: self.by_hand,
            since,
            manual,
            map,
            quest,
            ..Self::default()
        };
    }

    pub fn visiting(&self) -> bool {
        self.since.is_some()
    }

    fn say(&mut self, what: &str) {
        self.said.say("quest giver", what);
    }

    fn done(&mut self) {
        (self.since, self.there, self.manual, self.reopened) = (None, None, false, false);
        self.said.forget();
        (self.map, self.quest) = (None, None);
        self.asked.clear();
        self.taken.clear();
    }

    /// At the giver now (quests can be taken).
    pub fn there(&self) -> bool {
        self.there.is_some()
    }

    /// `true` while it doesn't need the ship.
    pub fn tick(
        &mut self,
        travel: &mut Travel,
        world: &World,
        profile: &Profile,
        atlas: &Atlas,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if self.by_hand && world.giver_asks != self.handled {
            self.handled = world.giver_asks;
            self.visit(now, true);
        }
        let Some(since) = self.since else {
            return true;
        };
        let Some(hero) = &world.hero else {
            return true;
        };
        if self.there.is_none() && now >= since + GIVE_UP {
            self.say("not reached in 10 min: given up");
            self.done();
            return true;
        }
        // Asked for a quest that turned out to be held (the quests came after the ask).
        if let Some(quest) = self.quest.filter(|q| world.quests.contains_key(q)) {
            tracing::info!("quest giver: quest {quest} is held already: not needed");
            self.done();
            return true;
        }
        let home = (hero.faction as usize)
            .checked_sub(1)
            .and_then(|i| HOME_MAPS.get(i));
        let Some(home) = self.map.or(home.copied()) else {
            return true;
        };
        if !travel.tick_to(Some(home), world, profile, atlas, now, orders) {
            self.say("travelling to its map");
            return false;
        }
        // No way there known (or the level's too low): given up, so the ship isn't left idle.
        if world.map_id != Some(home) {
            self.say("no way to its map known: given up");
            self.done();
            return true;
        }
        let giver =
            (world.stations.iter()).find(|(_, s)| s.kind == "questgiver" && (s.x, s.y) != (0, 0));
        let Some((&id, giver)) = giver else {
            self.say("looking for it on the map");
            return false;
        };
        let here = hero.motion.at(now);
        let away = distance(here, (giver.x, giver.y));
        if !world.quest_givers.contains(&id) && away > IN_RANGE {
            self.say("flying to it");
            if away > MOVE_OVER {
                orders.move_to = Some((giver.x, giver.y));
            }
            return false;
        }
        let there = *self.there.get_or_insert_with(|| {
            orders.quest_giver = Some(id);
            now
        });
        if now < there + SETTLE {
            self.say("there: opened it");
            return false;
        }
        // Its list (the offers) not come since it was opened: waited for, the giver opened again.
        if world.quest_list_at.is_none_or(|at| at < there) && now < there + LIST_WAIT {
            if now >= there + LIST_AGAIN && !self.reopened {
                self.reopened = true;
                orders.quest_giver = Some(id);
                orders.request(requests::quest_list());
                tracing::info!("quest giver: its list didn't come, opening it again");
            }
            self.say("there: waiting for its list");
            return false;
        }
        self.say("there: reading its offers");
        if world.quest_list_at.is_some_and(|at| now < at + LIST_SETTLE) {
            return false;
        }
        // The Quest module's quests to take (with "Take event quests" the event quests on offer
        // too), available, while there are slots: the best fit.
        // Event quests taken once what they ask is known (one on a gate's map is left), so every
        // one on offer is asked about.
        let mut ticked = Vec::new();
        let mut asking = Vec::new();
        if profile.module == crate::api::ModuleKind::Quest {
            ticked.extend_from_slice(&profile.quest.take);
            if profile.quest.take_events {
                ticked.extend(super::modules::quest::events_to_take(world));
                asking.extend(super::modules::quest::events_on_offer(world));
            }
        }
        let take = pick(world, &ticked, &self.taken);
        let slots = world.quest_slots.is_none_or(|n| n > 0);
        let take = take.filter(|_| slots);
        // What a quest asks for: for the Quest module only the ticked ones, so it's off again in
        // seconds (a timed quest just taken runs); else every one on offer (the Quests tab, Train
        // Builder picking its kill quests by what they ask).
        let quest_module = profile.module == crate::api::ModuleKind::Quest;
        let info = (world.quest_list.iter())
            .find(|(id, q)| {
                q.status == 1
                    && (self.manual || !quest_module || ticked.contains(id) || asking.contains(id))
                    && !world.quest_infos.contains_key(id)
                    && !self.asked.contains(id)
            })
            .map(|(&id, _)| id);
        if let Some(id) = take.filter(|_| now >= self.last + ACCEPT_GAP) {
            tracing::info!("quest giver: taking quest {id}");
            self.taken.insert(id);
            for m in requests::accept_quest(id) {
                orders.request(m);
            }
            self.last = now;
        } else if let Some(id) = info.filter(|_| now >= self.last + INFO_GAP) {
            self.asked.insert(id);
            orders.request(requests::quest_info(id));
            self.last = now;
        }
        // Asked about and not answered yet: waited for (a quest to take may be among them).
        let awaited = (self.asked.iter()).any(|id| !world.quest_infos.contains_key(id))
            && now < self.last + INFO_WAIT;
        let busy = take.is_some() || info.is_some() || awaited;
        let stay = if self.manual { STAY } else { 0 };
        if !busy && now >= there + stay.max(SETTLE) {
            if quest_module {
                let offered = (world.quest_list.values())
                    .filter(|q| q.status == 1)
                    .count();
                let events: Vec<i32> = super::modules::quest::events_on_offer(world).collect();
                let unknown: Vec<i32> = (events.iter().copied())
                    .filter(|id| !world.quest_infos.contains_key(id))
                    .collect();
                tracing::info!(
                    "quest giver: done: {offered} on offer, events {events:?} (not read {unknown:?}), \
                     to take {ticked:?}, taken {:?}, slots {:?}",
                    self.taken,
                    world.quest_slots
                );
            }
            self.say("done");
            self.done();
            return true;
        }
        false
    }
}

/// Of the ticked quests on offer (not held, not taken on this visit), the one to take next: one
/// the Quest module can work before one it can't; then one wanting NPCs a held quest (or one taken
/// here) wants, as they're on the same maps; then the least left to do; then the lowest id.
fn pick(world: &World, ticked: &[i32], taken: &BTreeSet<i32>) -> Option<i32> {
    use super::modules::quest::{targets, workable};
    let wanted: BTreeSet<String> = (world.quests.values())
        .chain(taken.iter().filter_map(|id| world.quest_infos.get(id)))
        .flat_map(|q| targets(q).kill)
        .collect();
    (ticked.iter().copied())
        .filter(|id| {
            !taken.contains(id)
                && !world.quests.contains_key(id)
                && world.quest_list.get(id).is_some_and(|q| q.status == 1)
        })
        .min_by_key(|id| {
            let Some(q) = world.quest_infos.get(id) else {
                return (true, true, i64::MAX, *id);
            };
            let near = targets(q).kill.iter().any(|n| wanted.contains(n));
            let left: i64 = (q.conditions.values())
                .filter(|c| !c.completed)
                .map(|c| (c.goal - c.progress).max(0))
                .sum();
            (!workable(q), !near, left, *id)
        })
}

#[cfg(test)]
mod tests {
    use crate::game::testing::gate;
    use orbiter_protocol::{Message, ShipInitializationCommand};

    use super::*;
    use crate::game::world::Quest;

    /// On 2-1, docked.
    fn world() -> World {
        let mut world = World::default();
        let ship = ShipInitializationCommand {
            mapId: 5,
            factionId: 2,
            level: 10,
            x: 20080,
            y: 2000,
            speed: 350,
            ..Default::default()
        };
        world.apply(&Message::ShipInitializationCommand(ship), 0);
        world
    }

    fn tick(giver: &mut QuestGiver, world: &World, atlas: &Atlas, now: Ms) -> (bool, Orders) {
        tick_on(giver, world, &Profile::default(), atlas, now)
    }

    fn tick_on(
        giver: &mut QuestGiver,
        world: &World,
        profile: &Profile,
        atlas: &Atlas,
        now: Ms,
    ) -> (bool, Orders) {
        let mut orders = Orders::default();
        let mut travel = Travel::new(1);
        let free = giver.tick(&mut travel, world, profile, atlas, now, &mut orders);
        (free, orders)
    }

    #[test]
    fn a_visit_for_a_quest_held_already_is_over() {
        let mut world = world();
        gate(&mut world, 1, (2000, 11500), 1);
        let atlas = Atlas::known();
        let mut giver = QuestGiver::default();
        giver.visit(1000, false);
        giver.on_map(Some(8));
        giver.to_take(Some(101001));
        // Off to 2-4 by the 2-2 gate.
        let (free, orders) = tick(&mut giver, &world, &atlas, 1000);
        assert!(!free && orders.move_to.is_some());
        assert_eq!(
            giver.status().as_deref(),
            Some("the 2-4 quest giver: travelling to its map")
        );
        // The quests came: 101001 is held.
        world.quests.insert(
            101001,
            Quest {
                id: 101001,
                ..Quest::default()
            },
        );
        let (free, orders) = tick(&mut giver, &world, &atlas, 1100);
        assert!(free && orders.move_to.is_none());
        assert!(!giver.visiting());
    }

    #[test]
    fn the_ticked_quest_to_take_fits_the_held_ones_then_is_the_least_work() {
        use crate::game::world::{QuestCondition, QuestSlim};
        use orbiter_protocol::ConditionType as C;
        let kill = |id: i32, npc: &str, goal: i64| Quest {
            id,
            kind: 2,
            conditions: [(
                1,
                QuestCondition {
                    id: 1,
                    kind: C::KILL_NPC,
                    matches: vec![npc.to_owned()],
                    goal,
                    progress: 0,
                    active: true,
                    completed: false,
                    children: vec![],
                },
            )]
            .into(),
            ..Quest::default()
        };
        let mut world = World::default();
        // Held: Saimons (6). On offer: Lordakias (2) x5, Saimons x20, Saimons x10, players.
        world.quests.insert(1, kill(1, "6", 10));
        for (id, npc, goal) in [(20, "2", 5), (21, "6", 20), (22, "6", 10)] {
            world.quest_infos.insert(id, kill(id, npc, goal));
        }
        let mut players = kill(23, "", 1);
        players.conditions.get_mut(&1).unwrap().kind = C::KILL_PLAYERS;
        world.quest_infos.insert(23, players);
        for id in [20, 21, 22, 23] {
            let slim = QuestSlim {
                kind: 2,
                min_level: 1,
                status: 1,
            };
            world.quest_list.insert(id, slim);
        }
        let ticked = [23, 20, 21, 22];
        let mut taken = BTreeSet::new();
        // The Saimons, as the held quest's, the fewer first; then the Lordakias; then players.
        for want in [22, 21, 20, 23] {
            assert_eq!(pick(&world, &ticked, &taken), Some(want));
            taken.insert(want);
        }
        assert_eq!(pick(&world, &ticked, &taken), None);
    }

    #[test]
    fn the_quest_modules_visit_asks_about_no_quest_it_wont_take_but_others_and_by_hand_do() {
        use crate::game::world::{QuestSlim, Station};
        let mut world = world();
        let giver = Station {
            kind: "questgiver".into(),
            available: true,
            instant_repairs: None,
            name: String::new(),
            faction: 2,
            clan_id: 0,
            clan_friend: None,
            x: 20080,
            y: 2000,
        };
        world.stations.insert(9, giver);
        for id in [20, 21, 22] {
            let slim = QuestSlim {
                kind: 2,
                min_level: 1,
                status: 1,
            };
            world.quest_list.insert(id, slim);
        }
        // Its list come right after each opening here.
        world.quest_list_at = Some(1001);
        let atlas = Atlas::known();
        let asks = |orders: &Orders| {
            (orders.requests.iter())
                .filter(|m| matches!(m, Message::QuestInfoRequest(_)))
                .count()
        };
        // The Quest module's (nothing ticked here): opened, then off once settled.
        let quest = Profile {
            module: crate::api::ModuleKind::Quest,
            ..Profile::default()
        };
        let mut giver = QuestGiver::default();
        giver.visit(1000, false);
        let (free, orders) = tick_on(&mut giver, &world, &quest, &atlas, 1000);
        assert!(!free && orders.quest_giver == Some(9));
        let (free, orders) = tick_on(&mut giver, &world, &quest, &atlas, 1000 + SETTLE);
        assert!(free && asks(&orders) == 0 && !giver.visiting());
        // Another module's (Train Builder picks its kill quests by what they ask): asked about.
        let train = Profile {
            module: crate::api::ModuleKind::TrainBuilder,
            ..Profile::default()
        };
        giver.visit(10_000, false);
        world.quest_list_at = Some(10_001);
        tick_on(&mut giver, &world, &train, &atlas, 10_000);
        let (free, orders) = tick_on(&mut giver, &world, &train, &atlas, 10_000 + SETTLE);
        assert!(!free && asks(&orders) == 1);
        // By hand: every quest on offer is asked about.
        let mut giver = QuestGiver::default();
        giver.visit(20_000, true);
        world.quest_list_at = Some(20_001);
        tick_on(&mut giver, &world, &quest, &atlas, 20_000);
        let (free, orders) = tick_on(&mut giver, &world, &quest, &atlas, 20_000 + SETTLE);
        assert!(!free && asks(&orders) == 1);
    }

    #[test]
    fn a_visit_waits_for_the_givers_list_and_opens_it_again() {
        use crate::game::world::Station;
        let mut world = world();
        let giver = Station {
            kind: "questgiver".into(),
            available: true,
            instant_repairs: None,
            name: String::new(),
            faction: 2,
            clan_id: 0,
            clan_friend: None,
            x: 20080,
            y: 2000,
        };
        world.stations.insert(9, giver);
        let atlas = Atlas::known();
        let mut giver = QuestGiver::default();
        giver.visit(1000, false);
        let (_, orders) = tick(&mut giver, &world, &atlas, 1000);
        assert_eq!(orders.quest_giver, Some(9));
        // No list yet: waited for, not done after the 5 s.
        let (free, _) = tick(&mut giver, &world, &atlas, 1000 + SETTLE);
        assert!(!free && giver.visiting());
        // Still none at 10 s: opened again, once.
        let (_, orders) = tick(&mut giver, &world, &atlas, 1000 + LIST_AGAIN);
        assert_eq!(orders.quest_giver, Some(9));
        assert!(
            orders
                .requests
                .iter()
                .any(|m| matches!(m, Message::QuestListRequest(_)))
        );
        let (_, orders) = tick(&mut giver, &world, &atlas, 2000 + LIST_AGAIN);
        assert_eq!(orders.quest_giver, None);
        // The list comes: done (nothing to take).
        // The list comes: a while for the rest of it, then done (nothing to take).
        world.quest_list_at = Some(12_000);
        let (free, _) = tick(&mut giver, &world, &atlas, 13_000);
        assert!(!free && giver.visiting());
        let (free, _) = tick(&mut giver, &world, &atlas, 12_000 + LIST_SETTLE);
        assert!(free && !giver.visiting());
    }

    #[test]
    fn an_event_chain_step_on_offer_is_taken_with_an_unworkable_event_held() {
        use crate::game::world::{QuestCondition, QuestSlim, Station};
        use orbiter_protocol::ConditionType as C;
        let mut world = world();
        let giver = Station {
            kind: "questgiver".into(),
            available: true,
            instant_repairs: None,
            name: String::new(),
            faction: 2,
            clan_id: 0,
            clan_friend: None,
            x: 20080,
            y: 2000,
        };
        world.stations.insert(9, giver);
        let cond = |id, kind, m: &[&str], goal| QuestCondition {
            id,
            kind,
            matches: m.iter().map(|s| s.to_string()).collect(),
            goal,
            progress: 0,
            active: true,
            completed: false,
            children: vec![],
        };
        let legion = Quest {
            id: 516597,
            kind: 5,
            conditions: [
                (1, cond(1, C::KILL_NPC, &["14"], 25)),
                (2, cond(2, C::KILL_NPC, &["15"], 3)),
            ]
            .into(),
            ..Quest::default()
        };
        let read = legion;
        world.quest_list.insert(
            516597,
            QuestSlim {
                kind: 5,
                min_level: 6,
                status: 1,
            },
        );
        world.quests.insert(
            117050,
            Quest {
                id: 117050,
                kind: 2,
                ..Quest::default()
            },
        );
        let mut birthday = Quest {
            id: 506950,
            kind: 5,
            ..Quest::default()
        };
        birthday
            .conditions
            .insert(1, cond(1, C::ON_MAP, &["495"], 1));
        world.quests.insert(506950, birthday);
        world.quest_slots = Some(4);
        world.quest_list_at = Some(1001);
        let profile = Profile {
            module: crate::api::ModuleKind::Quest,
            ..Profile::default()
        };
        let mut profile = profile;
        profile.quest.take_events = true;
        let atlas = Atlas::known();
        let mut giver = QuestGiver::default();
        giver.visit(1000, false);
        tick_on(&mut giver, &world, &profile, &atlas, 1000);
        // What it asks not known yet: asked about, and waited for (not done at once).
        let (_, orders) = tick_on(&mut giver, &world, &profile, &atlas, 1000 + SETTLE);
        assert!(
            (orders.requests.iter())
                .any(|m| matches!(m, Message::QuestInfoRequest(r) if r.questId == 516597))
        );
        let (free, _) = tick_on(&mut giver, &world, &profile, &atlas, 1100 + SETTLE);
        assert!(!free && giver.visiting());
        // The answer comes: taken.
        world.quest_infos.insert(516597, read);
        let (_, orders) = tick_on(&mut giver, &world, &profile, &atlas, 3000 + SETTLE);
        let took = orders
            .requests
            .iter()
            .any(|m| matches!(m, Message::QuestAcceptRequest(r) if r.questId == 516597));
        assert!(took, "{:?}", orders.requests);
    }

    #[test]
    fn a_visit_goes_on_after_a_jump_to_another_game_server() {
        let mut giver = QuestGiver::by_hand();
        giver.visit(1000, false);
        giver.on_map(Some(8));
        giver.there = Some(2000);
        giver.asked.insert(5);
        giver.handled = 3;
        giver.joined();
        assert!(giver.visiting() && !giver.there() && giver.asked.is_empty());
        assert_eq!(
            (giver.map, giver.handled, giver.by_hand),
            (Some(8), 0, true)
        );
    }

    #[test]
    fn a_visit_to_a_map_with_no_way_known_is_given_up() {
        let world = world();
        let mut giver = QuestGiver::default();
        giver.visit(1000, false);
        giver.on_map(Some(8));
        // No gate known: not off to the giver on this map instead, nor sitting there.
        let (free, orders) = tick(&mut giver, &world, &Atlas::default(), 1000);
        assert!(free && orders.move_to.is_none());
        assert!(!giver.visiting());
    }
}
