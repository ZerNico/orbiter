//! A visit to the quest giver: to the company's
//! home map, to the giver's station until the server says it's in range (or 100 near), then
//! the giver opened (`MapAssetActivationRequest` with `QuestGiverApproachedRequest`), once per
//! visit. There the server lists every quest; what an available one asks for is asked, one a
//! second (as a player looks through them), and the Quest module's quests to take are taken,
//! 2 s apart, while there are slots. Asked for by hand (the account's Quests tab: it stays 2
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
const SETTLE: Ms = 5000;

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

    pub fn visiting(&self) -> bool {
        self.since.is_some()
    }

    fn say(&mut self, what: &str) {
        self.said.say("quest giver", what);
    }

    fn done(&mut self) {
        (self.since, self.there, self.manual) = (None, None, false);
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
        self.say("there: opened it");
        if now < there + SETTLE {
            return false;
        }
        // The Quest module's quests to take, available, while there are slots.
        let take = (profile.module == crate::api::ModuleKind::Quest)
            .then_some(&profile.quest.take)
            .into_iter()
            .flatten()
            .find(|id| {
                !self.taken.contains(id)
                    && !world.quests.contains_key(id)
                    && world.quest_list.get(id).is_some_and(|q| q.status == 1)
            });
        let slots = world.quest_slots.is_none_or(|n| n > 0);
        let take = take.filter(|_| slots).copied();
        let info = (world.quest_list.iter())
            .find(|(id, q)| {
                q.status == 1 && !world.quest_infos.contains_key(id) && !self.asked.contains(id)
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
        let busy = take.is_some() || info.is_some();
        let stay = if self.manual { STAY } else { 0 };
        if !busy && now >= there + stay.max(SETTLE) {
            self.say("done");
            self.done();
            return true;
        }
        false
    }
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
        let mut orders = Orders::default();
        let mut travel = Travel::new(1);
        let free = giver.tick(
            &mut travel,
            world,
            &Profile::default(),
            atlas,
            now,
            &mut orders,
        );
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
