//! The quests' news: running ones, the list, the givers and the urgent quest.

use std::collections::BTreeMap;

use orbiter_protocol::Message;

use super::{Ms, World};

impl World {
    /// [`World::apply`] for these messages.
    pub(super) fn apply_quests(&mut self, message: &Message, now: Ms) {
        match message {
            Message::QuestInitializationCommand(init) => {
                if let Some(q) = &init.quest {
                    let mut quest = Quest::of(q, true);
                    // Progress that came before the quest itself.
                    for c in quest.conditions.values_mut() {
                        if let Some(&(progress, active, completed)) =
                            self.condition_states.get(&c.id)
                        {
                            (c.progress, c.active, c.completed) = (progress, active, completed);
                        }
                    }
                    quest.settle();
                    self.quests.insert(q.id, quest);
                }
            }
            Message::QuestConditionUpdateCommand(update) => {
                if let Some(state) = &update.state {
                    let id = update.questConditionId;
                    let urgent = self.urgent.as_mut().map(|u| &mut u.quest);
                    let mut known = false;
                    for q in self.quests.values_mut().chain(urgent) {
                        if let Some(c) = q.conditions.get_mut(&id) {
                            (c.progress, c.active, c.completed) =
                                (state.currentValue, state.active, state.completed);
                            q.settle();
                            known = true;
                        }
                    }
                    if !known {
                        let entry = (state.currentValue, state.active, state.completed);
                        self.condition_states.insert(id, entry);
                    }
                }
            }
            Message::QuestCompletedCommand(done) => {
                self.quests.remove(&done.id);
                self.completed_quests.insert(done.id);
            }
            Message::QuestFailedCommand(failed) => {
                self.quests.remove(&failed.id);
                self.failed_quests.insert(failed.id);
            }
            Message::QuestCancelledCommand(cancelled) => {
                self.quests.remove(&cancelled.id);
            }
            Message::QuestPrivilegeCommand(p) => self.quest_privileged = Some(p.questId),
            Message::DiminishingQuestInitializationCommand(init) => {
                if let Some(q) = &init.quest {
                    let status = urgent_status(init.acceptabilityStatus.as_deref());
                    let quest = Quest::of(q, status == Urgent::RUNNING);
                    let ends_at =
                        (init.timeToQuestEnd > 0).then(|| now + init.timeToQuestEnd as Ms * 1000);
                    let same = self.urgent.as_ref().is_some_and(|u| {
                        u.quest.id == quest.id
                            && u.ends_at.unwrap_or(0).abs_diff(ends_at.unwrap_or(0)) <= 30_000
                    });
                    let offer = self
                        .urgent
                        .as_ref()
                        .map_or(1, |u| u.offer + u32::from(!same));
                    tracing::info!(
                        "urgent quest: {} offered ({status}), ends in {} s",
                        quest.id,
                        init.timeToQuestEnd
                    );
                    if status == Urgent::RUNNING {
                        self.quests.insert(quest.id, quest.clone());
                    }
                    self.urgent = Some(Urgent {
                        quest,
                        status,
                        ends_at,
                        offer,
                    });
                }
            }
            Message::DiminishingQuestAcceptQuestResponse(answer) => {
                if let Some(u) = &mut self.urgent {
                    u.status = urgent_status(answer.acceptabilityStatus.as_deref());
                    u.ends_at = (answer.timeToQuestEnd > 0)
                        .then(|| now + answer.timeToQuestEnd as Ms * 1000);
                    tracing::info!("urgent quest: {}: {}", u.quest.id, u.status);
                    if u.status == Urgent::RUNNING {
                        self.quests
                            .entry(u.quest.id)
                            .or_insert_with(|| u.quest.clone());
                    }
                }
            }
            Message::DiminishingQuestRemoveQuestCommand(removed) => {
                if let Some(u) = self.urgent.take() {
                    let status = urgent_status(removed.acceptabilityStatus.as_deref());
                    tracing::info!("urgent quest: {} removed ({status})", u.quest.id);
                    self.quests.remove(&u.quest.id);
                }
            }
            // Away from a quest giver the list has the running quests only: merged, not replaced.
            Message::QuestListCommand(list) => {
                for q in list.list.iter().flatten() {
                    self.quest_list.insert(q.questId, QuestSlim::of(q));
                }
                self.quest_slots = Some(list.maxQuests);
                self.quest_list_at = Some(now);
                tracing::debug!(
                    "quest list: {} (only starter {}, at most {})",
                    self.quest_list.len(),
                    list.onlyStarter,
                    list.maxQuests
                );
            }
            Message::QuestGiversAvailableCommand(givers) => {
                self.quest_givers = (givers.questGivers.iter().flatten())
                    .map(|g| g.mapObjectId)
                    .collect();
                tracing::debug!("quest givers in range: {:?}", self.quest_givers);
            }
            Message::QuestListUpdateCommand(update) => {
                tracing::debug!("quest list update: {} quests", update.list.len());
                for q in update.list.iter().flatten() {
                    self.quest_list.insert(q.questId, QuestSlim::of(q));
                }
            }
            Message::QuestListRemoveCommand(removed) => {
                for id in &removed.list {
                    self.quest_list.remove(id);
                }
            }
            Message::QuestInfoCommand(info) => {
                if let Some(q) = &info.definition {
                    self.quest_infos.insert(q.id, Quest::of(q, false));
                }
            }
            _ => {}
        }
    }
}

/// A quest of the list: its type and level, whether it can be taken (`AcceptabilityType`).
#[derive(Debug, Clone, PartialEq)]
pub struct QuestSlim {
    pub kind: i16,
    pub min_level: i32,
    pub status: i16,
}

impl QuestSlim {
    fn of(q: &orbiter_protocol::QuestSlimInfoModule) -> Self {
        Self {
            kind: (q.types.iter().flatten().next()).map_or(0, |t| t.r#type as i16),
            min_level: q.minLevel,
            status: q
                .acceptabilityStatus
                .as_ref()
                .map_or(0, |s| s.r#type as i16),
        }
    }
}

/// A running quest: its type (`QuestType`), every condition of its case tree, by id, and what it
/// pays (loot ids).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Quest {
    pub id: i32,
    pub kind: i16,
    pub conditions: BTreeMap<i32, QuestCondition>,
    pub rewards: Vec<String>,
    /// Its case tree: which conditions it needs (none known: all).
    pub root: Option<Case>,
}

/// A case of a quest: its mandatory parts, of which `need` must be done ("do any of these"),
/// every one when it's ordered or says none.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Case {
    pub ordered: bool,
    pub need: i32,
    pub parts: Vec<Part>,
}

/// A mandatory part of a case: a condition (by id) or a case within.
#[derive(Debug, Clone, PartialEq)]
pub enum Part {
    Condition(i32),
    Case(Case),
}

impl Case {
    fn of(c: &orbiter_protocol::QuestCaseModule) -> Self {
        let parts = (c.modifier.iter().flatten())
            .filter_map(|e| match (&e.condition, &e.questCase) {
                (Some(c), _) if c.mandatory => Some(Part::Condition(c.id)),
                (None, Some(sub)) if sub.mandatory => Some(Part::Case(Case::of(sub))),
                _ => None,
            })
            .collect();
        Self {
            ordered: c.ordered,
            need: c.mandatoryCount,
            parts,
        }
    }

    /// How many of its parts must be done.
    fn needed(&self) -> usize {
        let all = self.parts.len();
        match usize::try_from(self.need) {
            Ok(n) if n > 0 && !self.ordered => n.min(all),
            _ => all,
        }
    }

    /// As many parts done as it needs.
    fn satisfied(&self, conditions: &BTreeMap<i32, QuestCondition>) -> bool {
        let done = (self.parts.iter())
            .filter(|p| match p {
                Part::Condition(id) => conditions.get(id).is_some_and(|c| c.completed),
                Part::Case(c) => c.satisfied(conditions),
            })
            .count();
        done >= self.needed()
    }

    /// Every condition in it, its parts' sub-conditions too.
    fn ids(&self, q: &BTreeMap<i32, QuestCondition>, out: &mut Vec<i32>) {
        for p in &self.parts {
            match p {
                Part::Condition(id) => {
                    out.push(*id);
                    let children = q.get(id).map(|c| c.children.clone()).unwrap_or_default();
                    for child in children {
                        out.push(child);
                    }
                }
                Part::Case(c) => c.ids(q, out),
            }
        }
    }

    /// The conditions it no longer needs (a "do any of these" case done, the others left).
    fn spare(&self, q: &BTreeMap<i32, QuestCondition>, out: &mut Vec<i32>) {
        if self.satisfied(q) {
            self.ids(q, out);
            return;
        }
        for p in &self.parts {
            if let Part::Case(c) = p {
                c.spare(q, out);
            }
        }
    }
}

/// A quest's condition: what (`ConditionType`) of what (`matches`: NPC, ore or map ids…), how
/// far along; its sub-conditions (an "on map" one, say) by id.
#[derive(Debug, Clone, PartialEq)]
pub struct QuestCondition {
    pub id: i32,
    pub kind: orbiter_protocol::ConditionType,
    pub matches: Vec<String>,
    pub goal: i64,
    pub progress: i64,
    pub active: bool,
    pub completed: bool,
    pub children: Vec<i32>,
}

impl QuestCondition {
    /// A condition as the server defines it, with its state if it said one.
    pub(super) fn of(c: &orbiter_protocol::QuestConditionModule) -> Self {
        let state = c.state.as_deref();
        QuestCondition {
            id: c.id,
            kind: c.r#type,
            matches: c.matches.clone(),
            goal: c.targetValue,
            progress: state.map_or(0, |s| s.currentValue),
            active: state.is_some_and(|s| s.active),
            completed: state.is_some_and(|s| s.completed),
            children: (c.subConditions.iter().flatten()).map(|s| s.id).collect(),
        }
    }

    /// Still to do: active and not completed.
    pub fn open(&self) -> bool {
        self.active && !self.completed
    }
}

impl Quest {
    /// A quest's definition; one not taken (`!taken`: a quest's details, an urgent offer) has
    /// every unfinished condition open, as what it asks for (its states say nothing yet).
    fn of(q: &orbiter_protocol::QuestDefinitionModule, taken: bool) -> Self {
        fn walk(
            c: &orbiter_protocol::QuestConditionModule,
            out: &mut BTreeMap<i32, QuestCondition>,
        ) {
            out.insert(c.id, QuestCondition::of(c));
            for sub in c.subConditions.iter().flatten() {
                walk(sub, out);
            }
        }
        fn case(c: &orbiter_protocol::QuestCaseModule, out: &mut BTreeMap<i32, QuestCondition>) {
            for e in c.modifier.iter().flatten() {
                if let Some(c) = &e.condition {
                    walk(c, out);
                }
                if let Some(c) = &e.questCase {
                    case(c, out);
                }
            }
        }
        let mut conditions = BTreeMap::new();
        if let Some(root) = &q.rootCase {
            case(root, &mut conditions);
        }
        if !taken {
            for c in conditions.values_mut() {
                c.active = true;
            }
        }
        let mut quest = Self {
            id: q.id,
            kind: (q.types.iter().flatten().next()).map_or(0, |t| t.r#type as i16),
            conditions,
            rewards: (q.rewards.iter().flatten())
                .map(|r| r.lootId.clone())
                .collect(),
            root: q.rootCase.as_deref().map(Case::of),
        };
        quest.settle();
        quest
    }

    /// The conditions of a case done that still look open (the rest of a "do any of these")
    /// are no longer to do: not active.
    pub fn settle(&mut self) {
        let Some(root) = &self.root else { return };
        let mut spare = Vec::new();
        root.spare(&self.conditions, &mut spare);
        for id in spare {
            if let Some(c) = self.conditions.get_mut(&id)
                && !c.completed
            {
                c.active = false;
            }
        }
    }

    /// The game counts it done: its root case is (else every condition).
    pub fn done(&self) -> bool {
        match &self.root {
            Some(root) if !root.parts.is_empty() => root.satisfied(&self.conditions),
            _ => self.conditions.values().all(|c| c.completed),
        }
    }

    /// A pass's mission (Season Pass, Return Battle Pass): always running, nothing to accept. A
    /// condition the definition gives no state is open; the progress the quest updates said for
    /// it (`states`, by condition id: it's no running quest's) goes over the definition's.
    pub fn of_mission(
        q: &orbiter_protocol::QuestDefinitionModule,
        states: &BTreeMap<i32, (i64, bool, bool)>,
    ) -> Self {
        fn stateless(c: &orbiter_protocol::QuestConditionModule, out: &mut Vec<i32>) {
            if c.state.is_none() {
                out.push(c.id);
            }
            for sub in c.subConditions.iter().flatten() {
                stateless(sub, out);
            }
        }
        fn case(c: &orbiter_protocol::QuestCaseModule, out: &mut Vec<i32>) {
            for e in c.modifier.iter().flatten() {
                if let Some(c) = &e.condition {
                    stateless(c, out);
                }
                if let Some(c) = &e.questCase {
                    case(c, out);
                }
            }
        }
        let mut quest = Self::of(q, true);
        let mut open = Vec::new();
        if let Some(root) = &q.rootCase {
            case(root, &mut open);
        }
        for id in open {
            if let Some(c) = quest.conditions.get_mut(&id) {
                c.active = true;
            }
        }
        for c in quest.conditions.values_mut() {
            if let Some(&(progress, active, completed)) = states.get(&c.id) {
                (c.progress, c.active, c.completed) = (progress, active, completed);
            }
        }
        quest.settle();
        quest
    }
}

/// The server's urgent (diminishing) quest offer: the quest, whether it can be taken
/// (`AcceptabilityType`), when its timer ends; a new offer gets a new number (the
/// same quest within 30 s of the same end is the same offer).
#[derive(Debug, Clone, PartialEq)]
pub struct Urgent {
    pub quest: Quest,
    pub status: i16,
    pub ends_at: Option<Ms>,
    pub offer: u32,
}

impl Urgent {
    pub const RUNNING: i16 = 2;
    pub const COMPLETED: i16 = 3;

    /// Live, with this long left (none: no timer).
    pub fn left(&self, now: Ms) -> Option<Ms> {
        self.ends_at.map(|end| end.saturating_sub(now))
    }

    pub fn live(&self, now: Ms) -> bool {
        self.left(now).is_none_or(|left| left > 0)
    }

    /// Can be taken: not yet running (`NOT_ACCEPTABLE` too, as the server says until the ship
    /// is at the giver).
    pub fn acceptable(&self, now: Ms) -> bool {
        self.live(now) && matches!(self.status, 0 | 1)
    }

    pub fn running(&self, now: Ms) -> bool {
        self.live(now) && self.status == Self::RUNNING
    }
}

fn urgent_status(s: Option<&orbiter_protocol::QuestAcceptabilityStatusModule>) -> i16 {
    s.map_or(0, |s| s.r#type as i16)
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiter_protocol as p;

    fn condition(id: i32) -> Option<Box<p::QuestElementModule>> {
        Some(Box::new(p::QuestElementModule {
            condition: Some(Box::new(p::QuestConditionModule {
                id,
                r#type: p::ConditionType::KILL_NPC,
                matches: vec!["2".into()],
                targetValue: 10,
                mandatory: true,
                ..Default::default()
            })),
            questCase: None,
        }))
    }

    #[test]
    fn the_rest_of_a_do_any_of_these_case_is_done_with_it() {
        let def = p::QuestDefinitionModule {
            id: 7,
            rootCase: Some(Box::new(p::QuestCaseModule {
                mandatory: true,
                mandatoryCount: 1,
                modifier: vec![condition(1), condition(2)],
                ..Default::default()
            })),
            ..Default::default()
        };
        let mut world = World::default();
        let init = p::QuestInitializationCommand {
            quest: Some(Box::new(def)),
        };
        world.apply(&Message::QuestInitializationCommand(init), 0);
        let update = |id, completed| {
            Message::QuestConditionUpdateCommand(p::QuestConditionUpdateCommand {
                questConditionId: id,
                state: Some(Box::new(p::QuestConditionStateModule {
                    currentValue: 10,
                    active: true,
                    completed,
                })),
            })
        };
        world.apply(&update(1, false), 0);
        world.apply(&update(2, false), 0);
        let q = &world.quests[&7];
        assert!(q.conditions[&1].open() && q.conditions[&2].open() && !q.done());
        world.apply(&update(1, true), 0);
        let q = &world.quests[&7];
        assert!(!q.conditions[&2].open() && q.done());
    }
}
