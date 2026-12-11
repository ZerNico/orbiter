//! The events' news: the feature bar, NPC and Agatus events, the world boss and the event gates.

use orbiter_protocol::{
    EternalBlacklightBoosterCommandBoosterType, Message, PassItemStatusType, WindowType,
};

use std::collections::BTreeSet;

use super::{Ms, QuestCondition, World, secs_left};

impl World {
    /// [`World::apply`] for these messages.
    pub(super) fn apply_events(&mut self, message: &Message, now: Ms) {
        match message {
            Message::NpcEventInfoCommand(info) => {
                let end = info
                    .timeInfoCommand
                    .as_ref()
                    .map_or(0, |t| t.timeToEndSpawn);
                self.npc_event = Some((info.r#type, end));
                self.npc_event_key = Some(info.textKey.clone());
            }
            Message::EventUpdateCommand(update) => {
                let schedule = Schedule {
                    events: (update.activeCommands.iter().flatten())
                        .map(|e| (e.r#type.clone(), i64::from(e.timeLeft)))
                        .collect(),
                    at: now,
                };
                let before = self.schedule.as_ref().map(|s| s.running_types(s.at));
                let lines = schedule_changes(before.as_ref(), &schedule.running_types(now));
                self.schedule_log.extend(lines);
                self.schedule = Some(schedule);
            }
            Message::NpcEventTimeInfoCommand(time) => {
                let kind = self
                    .npc_event
                    .map_or(WindowType::STANDARD, |(kind, _)| kind);
                self.npc_event = Some((kind, time.timeToEndSpawn));
            }
            Message::AgatusEventInfoCommand(info) => {
                let end = info
                    .timeInfoCommand
                    .as_ref()
                    .map_or(0, |t| t.timeToEndSpawn);
                self.agatus_event = Some((info.r#type, end));
            }
            Message::AgatusEventTimeInfoCommand(time) => {
                let kind = self
                    .agatus_event
                    .map_or(WindowType::STANDARD, |(kind, _)| kind);
                self.agatus_event = Some((kind, time.timeToEndSpawn));
            }
            Message::WorldBossInfoCommand(info) => {
                self.boss.event_end = Some((info.timeToEventEnd, now));
                self.boss.health = Some((info.currHealth, info.maxHealth, info.currTier));
            }
            Message::WorldBossInfoUpdateCommand(info) => {
                self.boss.health = Some((info.currHealth, info.maxHealth, info.currTier));
            }
            Message::WorldBossRewardsTierUpdateCommand(tier) => {
                let (hp, max, _) = self.boss.health.unwrap_or_default();
                self.boss.health = Some((hp, max, tier.currentTier));
            }
            Message::WorldBossRankingInfoCommand(ranking) => {
                self.boss.ranking_active = ranking.isActive;
            }
            Message::PublicWorldBossInfoCommand(info) => {
                self.boss.raid_end = Some((info.timeToEventEndSeconds, now));
                self.boss.raid_info = true;
            }
            Message::UILayoutCommand(layout) => {
                for bar in layout.featureBars.iter().flatten() {
                    self.feature_bar(&bar.featureBarItems);
                }
            }
            Message::UIFeatureBarCommand(bar) => self.feature_bar(&bar.featureBarItems),
            Message::TrinityTrialsDropLevelCommand(drop) => {
                self.trinity = Some(TrinityDrop {
                    current: drop.currentLevel,
                    next: drop.nextLevel,
                    build_s: drop.buildSeconds,
                    building: drop.building,
                    max: drop.max,
                    cost: drop.costLootId.clone(),
                    cost_amount: drop.costLootAmount,
                });
                self.trinity_drops += 1;
            }
            Message::VoyagersGateWindowCommand(w) => {
                self.voyagers = Some(VoyagersWindow {
                    star_s: [w.Star3Seconds, w.Star2Seconds, w.Star1Seconds],
                    max_open_level: w.maxOpenLevel,
                    max_free: w.maxFreeNum,
                    free_used: w.freeChallengedNum,
                    tokens: w.curLootAmount,
                    at: now,
                });
            }
            Message::VoyagersPassCommand(_) => self.voyagers_pass = true,
            Message::Birthday2025GateWindowCommand(w) => {
                let costs = (w.commandList.iter().flatten())
                    .map(|l| (l.level, l.costAmount))
                    .collect();
                self.fiesta = Some(FiestaWindow {
                    coupons: w.curLootAmount,
                    unlocked: w.curLevel,
                    costs,
                    at: now,
                });
            }
            Message::Birthday2025PointRewardCommand(p) => {
                self.fiesta_points = Some(FiestaPoints {
                    reward_level: p.curRewardLevel,
                    claimed: p.claimedIndexes.clone(),
                });
            }
            Message::TrinityTrialsGateWindowCommand(w) => {
                let number = |s: &str| s.trim().parse::<i32>().ok();
                let open = (w.openAttributes.iter().flatten())
                    .filter_map(|t| Some((number(&t.param0)?, number(&t.param1)?)))
                    .collect();
                self.trinity_window = Some(TrinityWindow {
                    open,
                    tickets: w.curLootAmount,
                    open_difficulty: w.openDifficulty,
                    at: now,
                });
            }
            Message::PlutusStatusCommand(s) => self.plutus_said(s),
            Message::EternalBlacklightInfoCommand(info) => {
                if let Some(cpu) = &info.cpuInfoCommand {
                    self.ebg.cpus = Some(cpu.cpuCount);
                }
                if let Some(boosters) = &info.boosterInfoCommand {
                    self.ebg.boosters(boosters, now);
                }
                if let Some(waves) = &info.waveInfo {
                    self.ebg.waves(waves);
                }
            }
            Message::EternalBlacklightCpuInfoCommand(cpu) => self.ebg.cpus = Some(cpu.cpuCount),
            Message::EternalBlacklightWaveInfoCommand(waves) => self.ebg.waves(waves),
            Message::EternalBlacklightBoosterInfoCommand(b) => self.ebg.boosters(b, now),
            Message::EternalBlacklightSkillPointInfoCommand(p) => self.ebg.points = p.skillPoint,
            Message::SpaceSearchMissionListCommand(list) => {
                let missions: Vec<TrekMission> = (list.missions.iter().flatten())
                    .filter_map(|m| TrekMission::of(m))
                    .collect();
                tracing::info!("galaxy trek: {} missions", missions.len());
                self.trek = Some((missions, now));
            }
            Message::StrikeAndExitInfoCommand(info) => {
                self.vog = Some(VogInfo {
                    in_session: info.inSession,
                    next_open_s: info.nextOpenSeconds,
                    at: now,
                    coins: info.currentGetStellarCoin,
                    coin_limit: info.StellarCoinLimit,
                });
            }
            Message::StrikeAndExitMapInfoCommand(info) => {
                self.vog_map = Some(VogMap {
                    remaining_s: info.remainingTime,
                    at: now,
                    box_type: info.boxType.clone(),
                    spotlight: info.spotLightUserName.clone(),
                });
            }
            Message::StrikeAndExitScoreCommand(score) if self.hero_is(score.uid) => {
                self.vog_coins = Some(score.score);
            }
            Message::StrikeAndExitRemoveScoreCommand(_) => {
                tracing::info!(
                    "vortex of greed: score removed (was {:?} coins)",
                    self.vog_coins
                );
                self.vog_coins = Some(0);
            }
            Message::ExpeditionInfoCommand(i) => {
                self.expedition.info = Some(ExpeditionInfo {
                    cur_level: i.curLevel,
                    max_level: i.maxLevel,
                    victory: i.victoryCondition.clone(),
                    failure: i.failureCondition.clone(),
                    condition_npc: i.conditionNpcId,
                    keys: i.keyCount,
                    time_limit: i.timeLimit,
                    event_end: i.eventEndTime.clone(),
                    at: now,
                });
            }
            Message::ExpeditionStartInstanceCommand(c) => {
                self.expedition.countdown = Some((c.seconds, now));
            }
            Message::ExpeditionShipListCommand(l) => {
                self.expedition.ships = DseShip::list(&l.shipCommands);
                self.expedition.ships_at = Some(now);
            }
            Message::ExpeditionSelectedShipListCommand(l) => {
                self.expedition.selected = DseShip::list(&l.shipCommands);
                self.expedition.selected_hangar = i64::from(l.selectedHangarId);
            }
            Message::ExpeditionJumpLevelInfoCommand(j) => {
                self.expedition.jump_levels = j
                    .levels
                    .iter()
                    .copied()
                    .zip(j.costs.iter().copied().chain(std::iter::repeat(0)))
                    .collect();
                self.expedition.jump_levels_at = Some(now);
            }
            Message::ExpeditionShowUiCommand(u) => {
                self.expedition.ui = Some((format!("{:?}", u.r#type), now));
            }
            Message::ExpeditionBuyTicketCommand(t) => {
                self.expedition.ticket = Some((t.result, now));
            }
            Message::ApotheosisProgressCommand(p) => {
                use orbiter_protocol::Phase;
                self.apotheosis = Some(Apotheosis {
                    phase: match p.phase {
                        Phase::WAITING => ApotheosisPhase::Waiting,
                        Phase::COLLECTING => ApotheosisPhase::Collecting,
                        Phase::BOSS => ApotheosisPhase::Boss,
                    },
                    points: p.currentPoints,
                    total_points: p.totalPoints,
                    boss_level: p.bossLevel,
                    hp_percent: p.hpPercent,
                    remaining: p.remainingSeconds,
                    event_left: p.timeToEventEndSeconds,
                    at: now,
                });
            }
            Message::PayloadEscortInfoCommand(info) => {
                self.escort.in_session = info.isInSession;
                if let Some(k) = &info.keyInfoCommand {
                    self.escort.keys = k.keyCount;
                }
                if let Some(t) = &info.timeInfoCommand {
                    self.escort.times(t, now);
                }
            }
            Message::PayloadEscortKeyInfoCommand(k) => self.escort.keys = k.keyCount,
            Message::PayloadEscortTimeInfoCommand(t) => self.escort.times(t, now),
            Message::PlutusInfoCommand(info) => {
                if let Some(s) = &info.status {
                    self.plutus_said(s);
                }
            }
            Message::TrinityTrialsPassCommand(pass) => {
                let claimable = |items: &[Option<Box<orbiter_protocol::PassItemModule>>]| {
                    (items.iter().flatten()).any(|i| i.statusType == PassItemStatusType::CLAIMABLE)
                };
                self.trinity_pass = (
                    claimable(&pass.normalItemList),
                    claimable(&pass.vipItemList),
                );
            }
            _ => {}
        }
    }
}

/// The world boss, as the server last said.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct WorldBoss {
    /// Seconds to its event's end and to its raid's end, each with when that came; whether its
    /// ranking says it's on; and whether the raid info came.
    pub event_end: Option<(i64, Ms)>,
    pub raid_end: Option<(i64, Ms)>,
    pub ranking_active: bool,
    pub raid_info: bool,
    /// Its health and tier: current, most, tier (`WorldBossInfoCommand`, then
    /// `WorldBossInfoUpdateCommand`; the tier also `WorldBossRewardsTierUpdateCommand`).
    pub health: Option<(i64, i64, i32)>,
}

/// A Galaxy Trek daily mission: the quest's id, done
/// (completed or claimed), its first condition (what and of what, how far along), its
/// sub-conditions' matches, and the FTL keys it gives.
#[derive(Debug, Clone, PartialEq)]
pub struct TrekMission {
    pub quest: i32,
    pub done: bool,
    pub condition: Option<QuestCondition>,
    pub sub_matches: Vec<String>,
    pub keys: i32,
}

impl TrekMission {
    fn of(m: &orbiter_protocol::EventQuestDefinitionModule) -> Option<Self> {
        let def = m.module.as_deref()?;
        let first = (def.rootCase.as_deref())
            .and_then(|c| c.modifier.iter().flatten().next())
            .and_then(|e| e.condition.as_deref());
        let condition = first.map(QuestCondition::of);
        let sub_matches = (first.into_iter())
            .flat_map(|c| c.subConditions.iter().flatten())
            .flat_map(|s| s.matches.iter().cloned())
            .collect();
        Some(Self {
            quest: def.id,
            done: m.completed || m.claimed || condition.as_ref().is_some_and(|c| c.completed),
            condition,
            sub_matches,
            keys: (def.rewards.iter().flatten().next()).map_or(0, |r| r.amount),
        })
    }
}

/// The Vortex of Greed (`StrikeAndExitInfoCommand`): in session, seconds to its next opening, and
/// when that came.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct VogInfo {
    pub in_session: bool,
    pub next_open_s: i32,
    pub at: Ms,
    /// The Stellar Coins got this week, and the weekly cap.
    pub coins: i32,
    pub coin_limit: i32,
}

/// The Vortex of Greed's map info (`StrikeAndExitMapInfoCommand`): the session's seconds left
/// when it came, the coin boxes' type, and who's the Bounty Target (spotlight).
#[derive(Debug, Clone, PartialEq)]
pub struct VogMap {
    pub remaining_s: i32,
    pub at: Ms,
    pub box_type: String,
    pub spotlight: String,
}

impl VogMap {
    /// The session's seconds left at `now`.
    pub fn remaining_at(&self, now: Ms) -> i32 {
        secs_left(self.remaining_s.into(), self.at, now).max(0) as i32
    }
}

/// The server's event schedule (`EventUpdateCommand`): each event's type (`SpaceSearch`,
/// `TrinityTrials`…) and its seconds left, as said `at`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Schedule {
    pub events: Vec<(String, i64)>,
    pub at: Ms,
}

impl Schedule {
    /// The event of `kind` (any case) runs at `now`: the first of that type has time left.
    pub fn running(&self, kind: &str, now: Ms) -> bool {
        (self.events.iter())
            .find(|(t, _)| t.eq_ignore_ascii_case(kind))
            .is_some_and(|&(_, left)| secs_left(left, self.at, now) > 0)
    }

    /// The types running at `now`, lowercased, once each, sorted.
    pub fn running_types(&self, now: Ms) -> BTreeSet<String> {
        (self.events.iter())
            .filter(|&&(_, left)| secs_left(left, self.at, now) > 0)
            .map(|(t, _)| t.to_lowercase())
            .collect()
    }
}

/// The account log's lines for the running events going from `before` (none: not logged yet)
/// to `now`: all of them the first time, then those started and those ended.
pub fn schedule_changes(before: Option<&BTreeSet<String>>, now: &BTreeSet<String>) -> Vec<String> {
    let join = |s: Vec<&String>| (s.into_iter().cloned().collect::<Vec<_>>()).join(", ");
    let Some(before) = before else {
        return vec![format!(
            "Running events ({}): {}",
            now.len(),
            join(now.iter().collect())
        )];
    };
    let mut lines = Vec::new();
    let started: Vec<_> = now.difference(before).collect();
    if !started.is_empty() {
        lines.push(format!("Events started: {}", join(started)));
    }
    let ended: Vec<_> = before.difference(now).collect();
    if !ended.is_empty() {
        lines.push(format!("Events ended: {}", join(ended)));
    }
    lines
}

/// The Trinity Trials' Orbital Sweeper Module: its level and the next, a timed build under way
/// (seconds left), at its top, and what the next level costs.
#[derive(Clone, Debug, PartialEq)]
pub struct TrinityDrop {
    pub current: i32,
    pub next: i32,
    pub build_s: i32,
    pub building: bool,
    pub max: bool,
    pub cost: String,
    pub cost_amount: i32,
}

/// The Eternal Blacklight: its CPUs (`cpuCount`), the wave it's on and the furthest reached, the
/// booster points to spend (`skillPoint`), the three boosters offered (by option, its type and
/// percentage), and when they came.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ebg {
    pub cpus: Option<i32>,
    pub wave: i32,
    pub furthest_wave: i32,
    pub points: i32,
    pub options: Vec<(EternalBlacklightBoosterCommandBoosterType, i32)>,
    pub options_at: Ms,
}

impl Ebg {
    fn boosters(&mut self, info: &orbiter_protocol::EternalBlacklightBoosterInfoCommand, now: Ms) {
        self.options = ([&info.option1, &info.option2, &info.option3].into_iter())
            .flatten()
            .map(|o| (o.boosterType, o.value))
            .collect();
        self.options_at = now;
        if let Some(points) = &info.skillPointInfo {
            self.points = points.skillPoint;
        }
    }

    fn waves(&mut self, info: &orbiter_protocol::EternalBlacklightWaveInfoCommand) {
        (self.wave, self.furthest_wave) = (info.currentWave, info.furthestWave);
    }
}

/// The Voyager's Ascent window: the seconds for 3, 2 and 1 stars, the highest level open, free
/// runs a day and those used, the tokens (`curLootAmount`), and when it came.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct VoyagersWindow {
    pub star_s: [i32; 3],
    pub max_open_level: i32,
    pub max_free: i32,
    pub free_used: i32,
    pub tokens: i32,
    pub at: Ms,
}

impl VoyagersWindow {
    /// Free runs left today.
    pub fn free_left(&self) -> i32 {
        self.max_free - self.free_used
    }
}

/// The Deep Space Echoes as the server last said: the level info,
/// the instance's countdown, the ship rosters, the restart levels offered, the last window it
/// asked to show, and the last ticket answer.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Expedition {
    pub info: Option<ExpeditionInfo>,
    /// The instance's seconds (`ExpeditionStartInstanceCommand`), and when they came.
    pub countdown: Option<(i32, Ms)>,
    /// Every ship that can go (`ExpeditionShipListCommand`), and when the list came.
    pub ships: Vec<DseShip>,
    pub ships_at: Option<Ms>,
    /// The ships chosen and the one flown (`ExpeditionSelectedShipListCommand`).
    pub selected: Vec<DseShip>,
    pub selected_hangar: i64,
    /// The levels a restart may jump to and their uridium (`ExpeditionJumpLevelInfoCommand`).
    pub jump_levels: Vec<(i32, i32)>,
    pub jump_levels_at: Option<Ms>,
    /// The window it asked the client to show (`ExpeditionShowUiCommand`: `TICKET`, `LEAVE`…),
    /// and when; taken by the module once answered.
    pub ui: Option<(String, Ms)>,
    /// The last ticket bought or refused (`ExpeditionBuyTicketCommand`), and when.
    pub ticket: Option<(bool, Ms)>,
}

impl Expedition {
    /// The seconds left of the instance's countdown at `now`.
    pub fn seconds_left(&self, now: Ms) -> Option<i32> {
        let (seconds, at) = self.countdown?;
        Some(secs_left(seconds.into(), at, now).max(0) as i32)
    }
}

/// The level the Deep Space Echoes is on (`ExpeditionInfoCommand`): the current and highest,
/// its winning and failing conditions (the client's text keys, `window_dse_vic_con1`…), the NPC
/// the condition names, the Echo keys held, and when it came.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct ExpeditionInfo {
    pub cur_level: i32,
    pub max_level: i32,
    pub victory: String,
    pub failure: String,
    pub condition_npc: i32,
    pub keys: i32,
    pub time_limit: i32,
    pub event_end: String,
    pub at: Ms,
}

/// A ship of the Deep Space Echoes' roster, by its hangar.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DseShip {
    pub hangar: i64,
    pub loot: String,
    pub destroyed: bool,
    pub hp: (i32, i32),
}

impl DseShip {
    fn of(ship: &orbiter_protocol::ExpeditionShipCommand) -> Self {
        Self {
            hangar: ship.hangarId,
            loot: ship.lootId.clone(),
            destroyed: ship.destroyed,
            hp: (ship.hp, ship.maxHp),
        }
    }

    fn list(ships: &[Option<Box<orbiter_protocol::ExpeditionShipCommand>>]) -> Vec<Self> {
        ships.iter().flatten().map(|s| Self::of(s)).collect()
    }
}

/// The Trinity Trials window: each open attribute with the free runs it has left
/// (`openAttributes`, numbers sent as text), the tickets (`curLootAmount`), and when it came.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct TrinityWindow {
    pub open: Vec<(i32, i32)>,
    pub tickets: i32,
    /// The hardest difficulty open to the account (below 1: not said).
    pub open_difficulty: i32,
    pub at: Ms,
}

impl TrinityWindow {
    /// The first attribute with a free run left.
    pub fn free_attribute(&self) -> Option<i32> {
        self.open
            .iter()
            .find(|(_, left)| *left > 0)
            .map(|(a, _)| *a)
    }

    /// The attempts left once one more is taken: a free run if there's one, else a ticket.
    pub fn left_after_entry(&self) -> i32 {
        let free: i32 = self.open.iter().map(|(_, left)| (*left).max(0)).sum();
        let tickets = self.tickets.max(0);
        if self.free_attribute().is_some() {
            (free - 1).max(0) + tickets
        } else {
            free + (tickets - 1).max(0)
        }
    }

    /// The attribute to enter: one with a free run, else with a ticket the first open;
    /// none: no attempt left.
    pub fn entry_attribute(&self) -> Option<i32> {
        self.free_attribute().or_else(|| {
            (self.tickets > 0)
                .then(|| self.open.first().map(|(a, _)| *a))
                .flatten()
        })
    }
}

/// The Fiesta Gate's window: the Galaxy Coupons held (`curLootAmount`), the tiers unlocked
/// (`curLevel`, a bit each: 1 Tranquil … 16 Mythic), each level's cost (by its bit), and when it
/// came.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FiestaWindow {
    pub coupons: i32,
    pub unlocked: i32,
    pub costs: Vec<(i32, i32)>,
    pub at: Ms,
}

impl FiestaWindow {
    /// A tier's level on the wire, its bit: 1 for 1 (Tranquil) to 16 for 5
    /// (Mythic); 0 for none.
    pub fn wire_level(tier: i32) -> i32 {
        if (1..=5).contains(&tier) {
            1 << (tier - 1)
        } else {
            0
        }
    }

    /// The hardest tier unlocked: the highest bit's, at most 5; 1 with none.
    pub fn max_open_tier(&self) -> i32 {
        if self.unlocked <= 0 {
            return 1;
        }
        let bit = 31 - self.unlocked.leading_zeros() as i32;
        (bit + 1).min(5)
    }

    /// What a tier costs; 0 when not said.
    pub fn cost(&self, tier: i32) -> i32 {
        let level = Self::wire_level(tier);
        (self.costs.iter())
            .find(|(l, _)| *l == level)
            .map_or(0, |(_, c)| *c)
    }

    /// The coupons pay for the tier: its cost, or any, its cost not said.
    pub fn can_afford(&self, tier: i32) -> bool {
        let level = Self::wire_level(tier);
        match self.costs.iter().find(|(l, _)| *l == level) {
            Some((_, cost)) => self.coupons >= *cost,
            None => self.coupons > 0,
        }
    }

    /// The hardest tier up to `want` that's unlocked and paid for; 0: none.
    pub fn affordable_tier(&self, want: i32) -> i32 {
        (1..=want.min(self.max_open_tier()))
            .rev()
            .find(|&t| self.can_afford(t))
            .unwrap_or(0)
    }
}

/// The Fiesta Gate's activity rewards: the reward level reached and the levels claimed.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct FiestaPoints {
    pub reward_level: i32,
    pub claimed: Vec<i32>,
}

impl FiestaPoints {
    /// A level reached that's not been claimed.
    pub fn claimable(&self) -> bool {
        (1..=self.reward_level).any(|l| !self.claimed.contains(&l))
    }
}

/// The Kristallon Apotheosis's phase (`Phase`, in the client's order).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ApotheosisPhase {
    /// Between rounds.
    Waiting,
    /// Event points collected on the maps.
    Collecting,
    /// Emperor Kristallon in his arena.
    Boss,
}

/// The Kristallon Apotheosis as the server last said: its
/// phase, the event points (the hero's and those needed), the boss's level and hull (%), the
/// seconds left of the phase and of the event, and when it came.
#[derive(Clone, Debug, PartialEq)]
pub struct Apotheosis {
    pub phase: ApotheosisPhase,
    pub points: i32,
    pub total_points: i32,
    pub boss_level: i32,
    pub hp_percent: i32,
    pub remaining: i64,
    pub event_left: i64,
    pub at: Ms,
}

impl Apotheosis {
    /// Said within 45 s (`fresh`).
    pub fn fresh(&self, now: Ms) -> bool {
        now.saturating_sub(self.at) <= 45_000
    }

    /// Seconds left of the phase at `now`, counted down since it was said.
    pub fn countdown(&self, now: Ms) -> i64 {
        secs_left(self.remaining, self.at, now).max(0)
    }
}

/// The Gauntlet of Plutus as the server last said: its mode (`Mode`: 0 done, 1 failed, 2
/// running, 3 inside, 4 last day finished), lives left, and the time left (ms).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Plutus {
    pub mode: i16,
    pub lives: i32,
    pub time_left: i64,
}

/// The Gauntlet of Plutus's state, from its mode.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum PlutusStatus {
    Completed,
    Available,
    Inside,
    Ended,
}

impl World {
    /// The Gauntlet of Plutus's state: none said yet is ended.
    pub fn plutus_status(&self) -> PlutusStatus {
        match self.plutus.as_ref().map(|p| p.mode) {
            Some(0 | 1) => PlutusStatus::Completed,
            Some(2) => PlutusStatus::Available,
            Some(3) => PlutusStatus::Inside,
            _ => PlutusStatus::Ended,
        }
    }

    fn plutus_said(&mut self, s: &orbiter_protocol::PlutusStatusCommand) {
        self.plutus = Some(Plutus {
            mode: s.mode as i16,
            lives: s.lifes,
            time_left: s.timeLeft,
        });
    }
}

/// The Mimesis Mutiny's escort: in a session, the keys held, and the seconds to the next
/// freighter, to the entry window's close and to the session's end, as said `at`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Escort {
    pub in_session: bool,
    pub keys: i32,
    pub next_spawn: i64,
    pub gate_close: i64,
    pub session_end: i64,
    pub at: Ms,
}

impl Escort {
    /// Seconds left of `said` (one of its times) at `now`, counted down since it was said.
    pub fn left(&self, said: i64, now: Ms) -> i64 {
        if said <= 0 {
            return 0;
        }
        secs_left(said, self.at, now).max(0)
    }

    /// Its event runs: in a session, a freighter due or the entry window open.
    pub fn active(&self, now: Ms) -> bool {
        self.in_session
            || self.left(self.next_spawn, now) > 0
            || self.left(self.gate_close, now) > 0
    }

    fn times(&mut self, t: &orbiter_protocol::PayloadEscortTimeInfoCommand, now: Ms) {
        self.next_spawn = t.timeToNextSpawn;
        self.gate_close = t.timeToGateClose;
        self.session_end = t.timeToSessionEnd;
        self.at = now;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiter_protocol as p;

    fn update(events: &[(&str, i32)]) -> Message {
        Message::EventUpdateCommand(p::EventUpdateCommand {
            activeCommands: (events.iter())
                .map(|&(t, left)| {
                    Some(Box::new(p::EventModule {
                        r#type: t.into(),
                        timeLeft: left,
                        ..Default::default()
                    }))
                })
                .collect(),
            ..Default::default()
        })
    }

    #[test]
    fn the_schedule_logs_the_running_events_then_what_started_and_ended() {
        let mut w = World::default();
        let now = [("SpaceSearch", 60), ("Expedition", 0), ("Iceberg", 9)];
        w.apply(&update(&now), 0);
        assert_eq!(
            std::mem::take(&mut w.schedule_log),
            ["Running events (2): iceberg, spacesearch"]
        );
        let s = w.schedule.as_ref().unwrap();
        assert!(s.running("spacesearch", 59_000) && !s.running("SpaceSearch", 60_000));
        assert!(!s.running("Expedition", 0) && !s.running("Voyagers", 0));
        // The same again: nothing; then one in, one out.
        w.apply(&update(&[("SpaceSearch", 50), ("Iceberg", 9)]), 1000);
        assert!(w.schedule_log.is_empty());
        w.apply(&update(&[("SpaceSearch", 40), ("TrinityTrials", 99)]), 2000);
        assert_eq!(
            w.schedule_log,
            ["Events started: trinitytrials", "Events ended: iceberg"]
        );
    }
}
