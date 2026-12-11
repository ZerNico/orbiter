//! The session's tally (the Stats Panel): what the account earned,
//! collected and lost, and how long the bot ran, since it connected or the stats were reset.
//!
//! Pure, like the world: each message is read against the world as it was before the message,
//! so a box taken is still in it, and a death not yet; then, by [`Stats::seen`], against the
//! world after it, for the map it landed on and the inventory as it is.
//!
//! Saved by the fleet (`stats.json`) so a restart goes on with it, all but what ties it to a
//! connection: the last tick (a restart's downtime isn't runtime), the ore not matched yet and
//! the gate run going on.

mod ores;

use std::collections::{BTreeMap, VecDeque};

use orbiter_protocol::{AnyRewardContentModule, EventRewardConfirmationCommandRewardType, Message};
use serde::{Deserialize, Serialize};

use super::event_log::item_received;
use super::fmt::{icon, item_name};
use super::gate_rewards::GateRewards;
use super::modules::npc_key;
use super::world::{Ms, Unix, World, cause_name, killer_label, map_name, push_capped};
use crate::api::{
    DeathRow, EventRewardItem, EventRewardView, GateRunView, StatCount, StatGain, StatResource,
    StatsView,
};

/// Deaths kept, event rewards kept.
const MAX_DEATHS: usize = 500;
const MAX_EVENT_REWARDS: usize = 50;

/// A pause between bot ticks longer than this isn't runtime: stopped, or between connections.
const TICK_GAP: Ms = 1000;

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Stats {
    /// How long the bot ran.
    pub runtime: Ms,
    #[serde(skip)]
    last_tick: Option<Ms>,
    pub credits: Gain,
    pub uridium: Gain,
    pub experience: Gain,
    pub honor: Gain,
    pub deaths: u32,
    /// NPCs the hero destroyed, by their row in the NPC table.
    pub kills: BTreeMap<String, i64>,
    /// Boxes taken, by type (an ore's name for ore).
    pub boxes: BTreeMap<String, i64>,
    /// Ore through the cargo: collected, received, into the lab, sold, out otherwise.
    pub ores: ores::OreFlows,
    /// Items that came with boxes (ammo, say), by loot id (`ammunition_laser_mcb-50`), which
    /// gives the In-Game table their type.
    pub loot: BTreeMap<String, i64>,
    /// The inventory's `resource_*` items by name: when first seen, and now.
    pub resources: BTreeMap<String, (i64, i64)>,
    /// The deaths, oldest first.
    pub death_list: VecDeque<DeathRow>,
    pub gates: GateRewards,
    /// Oldest first.
    pub event_rewards: VecDeque<EventRewardView>,
}

/// A currency: earned and spent this session, and the total last heard.
#[derive(Default, Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Gain {
    pub earned: i64,
    pub spent: i64,
    pub total: Option<i64>,
}

impl Gain {
    fn change(&mut self, change: i64, total: i64) {
        // One change can come twice (`0|LM|ST|HON|…` and `0|A|HON|…`), with the same total.
        if self.total == Some(total) {
            return;
        }
        if change >= 0 {
            self.earned += change;
        } else {
            self.spent -= change;
        }
        self.total = Some(total);
    }

    fn view(&self, runtime: Ms) -> StatGain {
        StatGain {
            earned: self.earned,
            spent: self.spent,
            per_hour: per_hour(self.earned, runtime),
            total: self.total,
        }
    }
}

/// `amount` over `runtime`, per hour; nothing before the bot ran.
fn per_hour(amount: i64, runtime: Ms) -> i64 {
    if runtime == 0 {
        return 0;
    }
    (i128::from(amount) * 3_600_000 / i128::from(runtime)) as i64
}

impl Stats {
    /// A bot tick at `now`: the time since the last one, if it was just before, is runtime.
    pub fn tick(&mut self, now: Ms) {
        if let Some(last) = self.last_tick
            && now >= last
            && now - last <= TICK_GAP
        {
            self.runtime += now - last;
        }
        self.last_tick = Some(now);
    }

    /// Starts over (Reset Stats): the resources from what they are now; the event rewards
    /// stay, as they are not the stats'.
    pub fn reset(&mut self) {
        let resources = (self.resources.iter())
            .map(|(name, &(_, now))| (name.clone(), (now, now)))
            .collect();
        *self = Self {
            resources,
            event_rewards: std::mem::take(&mut self.event_rewards),
            ..Self::default()
        };
    }

    /// The currencies as text conditions read them (`expression::STATS`).
    pub fn gains(&self) -> [Gain; 4] {
        [self.credits, self.uridium, self.experience, self.honor]
    }

    /// Clears the deaths, their count and list (Reset Deaths).
    pub fn reset_deaths(&mut self) {
        self.deaths = 0;
        self.death_list.clear();
    }

    /// Counts what `message` tells of, `world` as it was before it, at `at` (unix ms).
    pub fn apply(&mut self, world: &World, message: &Message, at: Unix) {
        let hero = world.hero_id();
        match message {
            Message::LegacyModule(legacy) => {
                self.legacy(&legacy.message, at);
                if let Some((name, amount)) = item_received(&legacy.message) {
                    self.gates.received(&name, amount, at);
                }
                if legacy.message.contains("log_msg_gg_completed_") {
                    self.gates.completed(at);
                }
            }
            Message::KillScreenPostCommand(kill) => {
                if world.death.is_none() {
                    self.deaths += 1;
                }
                // Once a death: the kill screen comes again with the ways back.
                if world.death.as_ref().is_none_or(|d| d.options.is_empty()) {
                    self.died(world, kill, at);
                }
            }
            Message::EventRewardConfirmationCommand(confirmed) => {
                let reward = event_reward(confirmed, at);
                push_capped(&mut self.event_rewards, reward, MAX_EVENT_REWARDS);
            }
            Message::ShipDestroyedCommand(destroyed) => {
                let id = destroyed.destroyedUserId;
                if hero == Some(id) {
                    if world.death.is_none() {
                        self.deaths += 1;
                    }
                } else if let Some(ship) = world.ships.get(&id).filter(|s| s.npc)
                    // Ours: we fired at it, or it was ours to kill.
                    && (world.attacking == Some(id)
                        || ship.owner.is_some_and(|(owner, _)| Some(owner) == hero))
                {
                    *self.kills.entry(npc_key(&ship.name)).or_default() += 1;
                }
            }
            // Only the hero's take is `collected` (others' boxes just go out of sight). Ore picked
            // up counts as what came into the cargo (the P.E.T.'s too), not here: the same ore
            // twice otherwise.
            Message::RemoveCollectableCommand(remove) if remove.collected => {
                if let Some(entity) = (world.entities.get(&remove.hash))
                    .filter(|e| e.kind == "box" && !e.detail.is_empty())
                {
                    *self.boxes.entry(entity.detail.clone()).or_default() += 1;
                }
            }
            // The first count of a connection is where it starts.
            Message::AttributeOreCountUpdateCommand(update) if world.ores_known => {
                let mut ores = world.ores.clone();
                for ore in update.oreCountList.iter().flatten() {
                    let id = ore.oreType.as_ref().map_or(0, |t| t.typeValue as i32);
                    let before = ores.remove(&id).unwrap_or(0);
                    self.ores.cargo(id, before, ore.count, at);
                }
                // Not in the list any more: none left.
                for (id, before) in ores {
                    self.ores.cargo(id, before, 0, at);
                }
            }
            _ => {}
        }
    }

    /// What `message` changed, `world` as it is after it: the map landed on, the inventory.
    pub fn seen(&mut self, world: &World, message: &Message, at: Unix) {
        match message {
            Message::ShipInitializationCommand(_) | Message::MapChangedCommand(_) => {
                if let Some(map) = world.map_id {
                    self.gates.map_loaded(map, at);
                }
                // The account's totals from the login on, not only after a first change. (Not
                // from balance updates: one arriving before its change line would make that line
                // look like a repeat.)
                if let (Message::ShipInitializationCommand(init), Some(hero)) =
                    (message, &world.hero)
                {
                    self.credits.total = Some(hero.credits);
                    self.uridium.total = Some(hero.uridium);
                    self.experience.total = Some(init.ep);
                    self.honor.total = Some(hero.honor);
                }
            }
            Message::UserInventoryModule(_)
            | Message::InventoryItemUpdatedCommand(_)
            | Message::InventoryItemModifyCommand(_)
            | Message::InventoryItemRemovedCommand(_) => {
                let mut now: BTreeMap<String, i64> = BTreeMap::new();
                for item in world.inventory.values() {
                    if item.loot.starts_with("resource_") {
                        *now.entry(item_name(&item.loot)).or_default() += item.amount;
                    }
                }
                for (name, amount) in &now {
                    self.resources.entry(name.clone()).or_insert((*amount, 0)).1 = *amount;
                }
                for (name, (_, amount)) in &mut self.resources {
                    if !now.contains_key(name) {
                        *amount = 0;
                    }
                }
            }
            _ => {}
        }
    }

    /// The hero's death, as the kill screen tells it.
    fn died(&mut self, world: &World, kill: &orbiter_protocol::KillScreenPostCommand, at: Unix) {
        let name = kill.killerName.trim();
        let cause = cause_name(kill);
        let killer = killer_label(name, &cause, false);
        let clan = (world.ships.values())
            .find(|s| !name.is_empty() && s.name.trim() == name)
            .map(|s| s.clan_tag.clone())
            .unwrap_or_default();
        let map = world.map_id.map_or_else(String::new, map_name);
        let row = DeathRow {
            at,
            map,
            killer,
            clan,
            wave: world.gate_wave,
        };
        push_capped(&mut self.death_list, row, MAX_DEATHS);
    }

    /// What `message`, sent to the game server at `at`, tells of: ore asked into the lab, or
    /// sold.
    pub fn sent(&mut self, message: &Message, at: Unix) {
        self.ores.sent(message, at);
    }

    /// The game's log of rewards (the cumulative ST stream):
    /// `0|LM|ST|<CRE, URI, EP or HON>|<change>|<total>`, or the same as `0|A|…`; and the items a
    /// box gave, `0|LM|ST|BAT|ammunition_laser_mcb-50|25`, and the ore given,
    /// `0|LM|ST|LOT|resource_ore_promerium|670` (a Skylab transport landing).
    fn legacy(&mut self, message: &str, at: Unix) {
        let parts: Vec<&str> = message.split('|').collect();
        let (kind, change, total) = match parts.as_slice() {
            [_, "LM", "ST", kind, change, total, ..] | [_, "A", kind, change, total, ..] => {
                (*kind, *change, *total)
            }
            _ => return,
        };
        let gain = match kind {
            "CRE" => &mut self.credits,
            "URI" => &mut self.uridium,
            "EP" => &mut self.experience,
            "HON" => &mut self.honor,
            _ => {
                if parts[1] == "LM"
                    && change.parse::<i64>().is_err()
                    && let Ok(amount) = total.parse::<i64>()
                    && !self.ores.reward(kind, change, amount, at)
                {
                    *self.loot.entry(change.to_owned()).or_default() += amount;
                }
                return;
            }
        };
        if let (Ok(change), Ok(total)) = (change.parse(), total.parse()) {
            gain.change(change, total);
        }
    }

    pub fn view(&self) -> StatsView {
        let counts = |map: &BTreeMap<String, i64>| -> Vec<StatCount> {
            let mut rows: Vec<StatCount> = (map.iter())
                .map(|(name, &count)| StatCount {
                    name: name.clone(),
                    count,
                })
                .collect();
            rows.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
            rows
        };
        StatsView {
            runtime: self.runtime / 1000,
            credits: self.credits.view(self.runtime),
            uridium: self.uridium.view(self.runtime),
            experience: self.experience.view(self.runtime),
            honor: self.honor.view(self.runtime),
            deaths: self.deaths,
            kills: counts(&self.kills),
            boxes: counts(&self.boxes),
            ores: self.ores.view(),
            loot: counts(&self.loot),
            resources: (self.resources.iter())
                .map(|(name, &(init, now))| StatResource {
                    name: name.clone(),
                    init,
                    now,
                })
                .collect(),
            death_list: self.death_list.iter().rev().cloned().collect(),
            gate_runs: (self.gates.runs.iter().rev())
                .map(|run| GateRunView {
                    gate: run.gate.clone(),
                    part: run.part.clone(),
                    started: run.started,
                    ended: run.ended,
                    completed: run.completed,
                    rewards: (run.rewards.iter())
                        .map(|(name, count)| StatCount {
                            name: name.clone(),
                            count: *count,
                        })
                        .collect(),
                })
                .collect(),
            event_rewards: self.event_rewards.iter().rev().cloned().collect(),
        }
    }
}

/// An event's ranking reward, as `EventRewardConfirmationCommand` names it.
pub(super) fn event_reward(
    confirmed: &orbiter_protocol::EventRewardConfirmationCommand,
    at: Unix,
) -> EventRewardView {
    use EventRewardConfirmationCommandRewardType as T;
    let event = match confirmed.rewardType {
        T::HUNT_PLAYER => "Alien Hunt (player)",
        T::HUNT_CLAN => "Alien Hunt (clan)",
        T::PLUTUS => "Gauntlet of Plutus",
        T::DEFAULT => "Event rewards",
        T::PVP_SUMMER_REPUTATION => "Galactic Strife (reputation)",
        T::PVP_SUMMER_REPUTATION_PER_KILL => "Galactic Strife (reputation per kill)",
        T::PAYLOAD_ESCORT => "Mimesis Mutiny",
        T::ETERNAL_BLACKLIGHT => "Eternal Blacklight",
        T::TIERED_ARENA_REPUTATION => "Tiered Arena",
        T::ROGUELITE_ASTRAL_ASCENSION => "Astral Ascension",
        T::WORLD_BOSS_EVENT => "World Boss (event)",
        T::WORLD_BOSS_DAILY => "World Boss (daily)",
    };
    let items = (confirmed.reward.iter().flatten())
        .filter_map(|item| match item.as_ref() {
            AnyRewardContentModule::RewardModule(r) => Some(EventRewardItem {
                name: item_name(&r.lootId),
                amount: Some(r.amount.into()),
                level: None,
                icon: Some(icon(&r.lootId)),
            }),
            AnyRewardContentModule::RewardTitleModule(t) => Some(EventRewardItem {
                name: format!("Title: {}", t.titleKey),
                amount: None,
                level: None,
                icon: None,
            }),
            AnyRewardContentModule::RewardAchievementModule(a) => Some(EventRewardItem {
                name: format!("Achievement: {}", a.achievementKey),
                amount: None,
                level: Some(a.level),
                icon: None,
            }),
            _ => None,
        })
        .collect();
    EventRewardView {
        at,
        event: event.into(),
        rank: confirmed.ranking.max(0),
        items,
    }
}

/// The log line for it: `Event reward confirmation: Alien Hunt (player) | Rank #3 | …`.
pub(super) fn event_reward_line(reward: &EventRewardView) -> String {
    let rank = if reward.rank > 0 {
        format!("#{}", reward.rank)
    } else {
        "Unranked".into()
    };
    let items = if reward.items.is_empty() {
        "No reward items listed".to_owned()
    } else {
        (reward.items.iter())
            .map(|i| match (i.amount, i.level) {
                (Some(amount), _) => format!("{} x {amount}", i.name),
                (_, Some(level)) => format!("{} (Level {level})", i.name),
                _ => i.name.clone(),
            })
            .collect::<Vec<_>>()
            .join("; ")
    };
    format!(
        "Event reward confirmation: {} | Rank {rank} | {items}",
        reward.event
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiter_protocol::*;

    fn legacy(text: &str) -> Message {
        Message::LegacyModule(LegacyModule {
            message: text.into(),
        })
    }

    fn ores(list: &[(OreType, i64)]) -> Message {
        Message::AttributeOreCountUpdateCommand(AttributeOreCountUpdateCommand {
            oreCountList: (list.iter())
                .map(|&(ore, count)| {
                    Some(Box::new(OreCountModule {
                        oreType: Some(Box::new(OreTypeModule { typeValue: ore })),
                        count,
                    }))
                })
                .collect(),
        })
    }

    /// Feeds `message` to the stats, then to the world, as the fleet does.
    fn feed(stats: &mut Stats, world: &mut World, message: &Message, now: Ms) {
        let at = now as Unix;
        stats.apply(world, message, at);
        world.apply(message, now);
        stats.seen(world, message, at);
    }

    fn hero() -> Message {
        Message::ShipInitializationCommand(ShipInitializationCommand {
            userId: 7,
            mapId: 3,
            hitPoints: 1000,
            hitMax: 1000,
            ..Default::default()
        })
    }

    #[test]
    fn rewards_count_once_and_per_hour_of_runtime() {
        let (mut stats, mut world) = (Stats::default(), World::default());
        for message in [
            "0|LM|ST|CRE|200|430459",
            "0|LM|ST|CRE|1000|431459",
            "0|LM|ST|URI|50|9050",
            "0|LM|ST|EP|400|1400",
            // Honor twice for one kill, then lost.
            "0|LM|ST|HON|8|108",
            "0|A|HON|8|108",
            "0|A|HON|-30|78",
            "0|LM|ST|BAT|ammunition_laser_mcb-50|25",
            "0|LM|ST|BAT|ammunition_laser_mcb-50|5",
            "0|LM|ST|BAT|ammunition_laser_lcb-10|10",
        ] {
            feed(&mut stats, &mut world, &legacy(message), 0);
        }
        // Half an hour of bot ticks, a pause while stopped, and more.
        for now in (0..=1_800_000).step_by(17) {
            stats.tick(now);
        }
        stats.tick(5_000_000);
        stats.tick(5_000_100);
        let view = stats.view();
        assert_eq!(view.runtime, 1800);
        assert_eq!(
            (
                view.credits.earned,
                view.credits.per_hour,
                view.credits.total
            ),
            (1200, 2399, Some(431_459))
        );
        assert_eq!((view.uridium.earned, view.uridium.per_hour), (50, 99));
        assert_eq!(view.experience.earned, 400);
        assert_eq!(
            (view.honor.earned, view.honor.spent, view.honor.total),
            (8, 30, Some(78))
        );
        let loot: Vec<_> = view
            .loot
            .iter()
            .map(|r| (r.name.as_str(), r.count))
            .collect();
        assert_eq!(
            loot,
            [
                ("ammunition_laser_mcb-50", 30),
                ("ammunition_laser_lcb-10", 10)
            ]
        );
    }

    #[test]
    fn the_account_totals_show_from_the_login() {
        let (mut stats, mut world) = (Stats::default(), World::default());
        let init = Message::ShipInitializationCommand(ShipInitializationCommand {
            userId: 7,
            mapId: 3,
            credits: 430_000,
            uridium: 9_000,
            ep: 1_000,
            honourPoints: 100,
            ..Default::default()
        });
        feed(&mut stats, &mut world, &init, 0);
        let view = stats.view();
        assert_eq!(view.credits.total, Some(430_000));
        assert_eq!(view.uridium.total, Some(9_000));
        assert_eq!(view.experience.total, Some(1_000));
        assert_eq!(view.honor.total, Some(100));
        // A first change still counts as earned.
        feed(&mut stats, &mut world, &legacy("0|LM|ST|CRE|200|430200"), 0);
        assert_eq!(stats.view().credits.earned, 200);
    }

    #[test]
    fn no_runtime_no_rate() {
        let mut stats = Stats::default();
        stats.apply(&World::default(), &legacy("0|LM|ST|CRE|200|1200"), 0);
        stats.tick(5);
        assert_eq!(stats.view().credits.per_hour, 0);
    }

    #[test]
    fn counts_deaths_kills_boxes_and_ores() {
        let (mut stats, mut world) = (Stats::default(), World::default());
        feed(&mut stats, &mut world, &hero(), 0);
        // The cargo as it was when the connection started, then a harvest and a sale.
        feed(
            &mut stats,
            &mut world,
            &ores(&[(OreType::PROMETIUM, 10)]),
            0,
        );
        feed(
            &mut stats,
            &mut world,
            &ores(&[(OreType::PROMETIUM, 15), (OreType::ENDURIUM, 3)]),
            0,
        );
        feed(&mut stats, &mut world, &ores(&[(OreType::ENDURIUM, 1)]), 0);

        for (hash, kind) in [("a", "BONUS_BOX"), ("b", "BONUS_BOX"), ("c", "CARGO_BOX")] {
            let add = Message::AddBoxCommand(AddBoxCommand {
                hash: hash.into(),
                boxType: kind.into(),
                ..Default::default()
            });
            feed(&mut stats, &mut world, &add, 0);
        }
        for (hash, collected) in [("a", true), ("b", true), ("c", false)] {
            let remove = Message::RemoveCollectableCommand(RemoveCollectableCommand {
                hash: hash.into(),
                collected,
            });
            feed(&mut stats, &mut world, &remove, 0);
        }

        // Ours, and one someone else destroyed.
        for (id, name, npc) in [(20, "-=[ Streuner ]=- 12", true), (21, "Mordon", true)] {
            let create = Message::ShipCreateCommand(ShipCreateCommand {
                userId: id,
                userName: name.into(),
                npc,
                ..Default::default()
            });
            feed(&mut stats, &mut world, &create, 0);
        }
        let fire = Message::AttackLaserRunCommand(AttackLaserRunCommand {
            attackerId: 7,
            targetId: 20,
            ..Default::default()
        });
        feed(&mut stats, &mut world, &fire, 0);
        for id in [20, 21] {
            let destroyed = Message::ShipDestroyedCommand(ShipDestroyedCommand {
                destroyedUserId: id,
                ..Default::default()
            });
            feed(&mut stats, &mut world, &destroyed, 0);
        }

        // Destroyed: told twice, one death; back, and again.
        let killed = Message::KillScreenPostCommand(KillScreenPostCommand::default());
        let destroyed = Message::ShipDestroyedCommand(ShipDestroyedCommand {
            destroyedUserId: 7,
            ..Default::default()
        });
        feed(&mut stats, &mut world, &destroyed, 0);
        feed(&mut stats, &mut world, &killed, 0);
        feed(&mut stats, &mut world, &hero(), 0);
        feed(&mut stats, &mut world, &killed, 0);

        let view = stats.view();
        let rows = |rows: &[StatCount]| -> Vec<(String, i64)> {
            rows.iter().map(|r| (r.name.clone(), r.count)).collect()
        };
        assert_eq!(view.deaths, 2);
        assert_eq!(rows(&view.kills), [("-=[ Streuner ]=- *".into(), 1)]);
        assert_eq!(rows(&view.boxes), [("BONUS_BOX".into(), 2)]);
        assert_eq!(
            rows(&view.ores.collected),
            [("Prometium".into(), 5), ("Endurium".into(), 3)]
        );
        // Nothing sent to explain the drops.
        assert_eq!(
            rows(&view.ores.other),
            [("Prometium".into(), 15), ("Endurium".into(), 2)]
        );
    }

    /// The live case: a Skylab transport lands 670 Promerium, Auto Lab puts them into the lab.
    #[test]
    fn a_transport_put_into_the_lab_is_neither_collected_looted_nor_sold() {
        let (mut stats, mut world) = (Stats::default(), World::default());
        feed(&mut stats, &mut world, &hero(), 0);
        feed(&mut stats, &mut world, &ores(&[(OreType::PROMERIUM, 0)]), 0);
        let line = legacy("0|LM|ST|LOT|resource_ore_promerium|670");
        feed(&mut stats, &mut world, &line, 1000);
        feed(
            &mut stats,
            &mut world,
            &ores(&[(OreType::PROMERIUM, 670)]),
            1100,
        );
        let top_up = Message::LabUpdateItemRequest(LabUpdateItemRequest {
            itemToUpdate: Some(Box::new(LabItemModule {
                itemValue: LabItem::DRIVING,
            })),
            updateWith: Some(Box::new(OreCountModule {
                oreType: Some(Box::new(OreTypeModule {
                    typeValue: OreType::PROMERIUM,
                })),
                count: 670,
            })),
        });
        stats.sent(&top_up, 5000);
        feed(&mut stats, &mut world, &ores(&[]), 5200);
        let view = stats.view();
        let rows = |rows: &[StatCount]| -> Vec<(String, i64)> {
            rows.iter().map(|r| (r.name.clone(), r.count)).collect()
        };
        let promerium = vec![("Promerium".to_owned(), 670)];
        assert_eq!(rows(&view.ores.received), promerium);
        assert_eq!(rows(&view.ores.lab), promerium);
        assert!(view.ores.collected.is_empty() && view.ores.sold.is_empty());
        assert!(view.ores.other.is_empty() && view.loot.is_empty());
    }

    fn kill_screen(killer: &str, cause: DestructionCause, options: bool) -> Message {
        Message::KillScreenPostCommand(KillScreenPostCommand {
            killerName: killer.into(),
            cause: Some(Box::new(DestructionTypeModule { cause })),
            options: if options {
                vec![Some(Box::new(KillScreenOptionModule {
                    repairType: Some(Box::new(KillScreenOptionTypeModule {
                        repairTypeValue: OptionType::BASIC_REPAIR,
                    })),
                    affordableForPlayer: true,
                    ..Default::default()
                }))]
            } else {
                Vec::new()
            },
            ..Default::default()
        })
    }

    #[test]
    fn deaths_are_listed_newest_first_and_reset_on_their_own() {
        let (mut stats, mut world) = (Stats::default(), World::default());
        feed(&mut stats, &mut world, &hero(), 0);
        let enemy = Message::ShipCreateCommand(ShipCreateCommand {
            userId: 30,
            userName: "Saimon".into(),
            clanTag: "ABC".into(),
            ..Default::default()
        });
        feed(&mut stats, &mut world, &enemy, 0);
        // The destruction, then the kill screen twice (named, then with its updates): one.
        let destroyed = Message::ShipDestroyedCommand(ShipDestroyedCommand {
            destroyedUserId: 7,
            ..Default::default()
        });
        feed(&mut stats, &mut world, &destroyed, 1000);
        let killed = kill_screen("Saimon", DestructionCause::PLAYER, true);
        feed(&mut stats, &mut world, &killed, 1000);
        feed(&mut stats, &mut world, &killed, 1100);
        feed(&mut stats, &mut world, &hero(), 2000);
        // In a gate on its 7th wave.
        world.gate_wave = Some(7);
        let npc = kill_screen("-=[ Kristallon ]=-", DestructionCause::NPC, true);
        feed(&mut stats, &mut world, &npc, 3000);
        world.gate_wave = None;
        feed(&mut stats, &mut world, &hero(), 4000);
        feed(
            &mut stats,
            &mut world,
            &kill_screen("", DestructionCause::MINE, true),
            5000,
        );
        feed(
            &mut stats,
            &mut world,
            &legacy("0|LM|ST|CRE|200|1200"),
            5000,
        );

        let view = stats.view();
        assert_eq!(view.deaths, 3);
        let rows: Vec<_> = (view.death_list.iter())
            .map(|d| {
                let killer = d.killer.as_str();
                (d.at, d.map.as_str(), killer, d.clan.as_str(), d.wave)
            })
            .collect();
        assert_eq!(
            rows,
            [
                (5000, "1-3", "(not named, cause MINE)", "", None),
                (3000, "1-3", "-=[ Kristallon ]=- (NPC)", "", Some(7)),
                (1000, "1-3", "Saimon", "ABC", None),
            ]
        );
        stats.reset_deaths();
        let view = stats.view();
        assert_eq!((view.deaths, view.death_list.len()), (0, 0));
        assert_eq!(view.credits.earned, 200);
    }

    #[test]
    fn gate_runs_take_the_rewards_the_log_tells_of() {
        let (mut stats, mut world) = (Stats::default(), World::default());
        feed(&mut stats, &mut world, &hero(), 0);
        let jump = |map| Message::MapChangedCommand(MapChangedCommand { newMapId: map });
        feed(&mut stats, &mut world, &jump(51), 1000);
        feed(
            &mut stats,
            &mut world,
            &legacy("0|LM|ST|URI|100|9100"),
            2000,
        );
        feed(
            &mut stats,
            &mut world,
            &legacy("0|LM|ST|BAT|ammunition_laser_lcb-10|500"),
            2000,
        );
        feed(
            &mut stats,
            &mut world,
            &legacy("0|A|STD|log_msg_gg_completed_alpha"),
            3000,
        );
        feed(&mut stats, &mut world, &jump(1), 4000);
        feed(&mut stats, &mut world, &legacy("0|LM|ST|URI|25|9125"), 5000);
        let runs = stats.view().gate_runs;
        assert_eq!(runs.len(), 1);
        let run = &runs[0];
        assert_eq!(
            (
                run.gate.as_str(),
                run.part.as_deref(),
                run.started,
                run.ended,
                run.completed
            ),
            ("ABG", Some("Alpha"), 1000, Some(4000), true)
        );
        let rewards: Vec<_> = (run.rewards.iter())
            .map(|r| (r.name.as_str(), r.count))
            .collect();
        assert_eq!(rewards, [("Uridium", 125), ("LCB-10", 500)]);
    }

    /// What's saved comes back, all but what ties it to the connection.
    #[test]
    fn saved_and_read_back_the_stats_go_on() {
        let (mut stats, mut world) = (Stats::default(), World::default());
        feed(&mut stats, &mut world, &hero(), 0);
        let jump = |map| Message::MapChangedCommand(MapChangedCommand { newMapId: map });
        feed(&mut stats, &mut world, &jump(51), 1000);
        feed(
            &mut stats,
            &mut world,
            &legacy("0|LM|ST|URI|100|9100"),
            2000,
        );
        feed(
            &mut stats,
            &mut world,
            &ores(&[(OreType::PROMETIUM, 10)]),
            2000,
        );
        feed(
            &mut stats,
            &mut world,
            &ores(&[(OreType::PROMETIUM, 15)]),
            2000,
        );
        let killed = kill_screen("Saimon", DestructionCause::PLAYER, true);
        feed(&mut stats, &mut world, &killed, 3000);
        stats.tick(3000);
        stats.tick(3500);

        let json = serde_json::to_string(&stats).unwrap();
        let mut back: Stats = serde_json::from_str(&json).unwrap();
        assert_eq!(back.view(), stats.view());
        assert_eq!(back.ores.view().collected[0].count, 5);
        // A tick long after (the restart) adds nothing; the run going on is over.
        back.tick(9_000_000);
        assert_eq!(back.runtime, 500);
        back.gates.received("Uridium", 1, 3600);
        assert_eq!(back.view().gate_runs, stats.view().gate_runs);
    }

    #[test]
    fn resources_from_the_inventory_and_event_rewards_survive_a_reset() {
        let (mut stats, mut world) = (Stats::default(), World::default());
        let item = |id, loot: &str, amount| {
            Some(Box::new(InventoryItemModule {
                itemId: id,
                lootId: loot.into(),
                amount,
                ..Default::default()
            }))
        };
        let inventory = Message::UserInventoryModule(UserInventoryModule {
            inventoryItemModules: vec![
                item(1, "resource_key_green", 4),
                item(2, "ammunition_laser_lcb-10", 9000),
            ],
            ..Default::default()
        });
        feed(&mut stats, &mut world, &inventory, 0);
        let modify = Message::InventoryItemModifyCommand(InventoryItemModifyCommand {
            itemId: 1,
            quantity: 7,
            ..Default::default()
        });
        feed(&mut stats, &mut world, &modify, 0);
        let resources: Vec<_> = (stats.view().resources.iter())
            .map(|r| (r.name.clone(), r.init, r.now))
            .collect();
        assert_eq!(resources, [("GREEN".to_owned(), 4, 7)]);

        let confirmed = Message::EventRewardConfirmationCommand(EventRewardConfirmationCommand {
            ranking: 3,
            rewardType: EventRewardConfirmationCommandRewardType::HUNT_PLAYER,
            reward: vec![
                Some(Box::new(AnyRewardContentModule::RewardModule(Box::new(
                    RewardModule {
                        lootId: "currency_uridium".into(),
                        amount: 5000,
                    },
                )))),
                Some(Box::new(AnyRewardContentModule::RewardTitleModule(
                    Box::new(RewardTitleModule {
                        titleKey: "title_hunter".into(),
                    }),
                ))),
            ],
        });
        feed(&mut stats, &mut world, &confirmed, 9000);
        stats.reset();
        let view = stats.view();
        assert_eq!((view.resources[0].init, view.resources[0].now), (7, 7));
        assert_eq!(view.event_rewards.len(), 1);
        assert_eq!(
            event_reward_line(&view.event_rewards[0]),
            "Event reward confirmation: Alien Hunt (player) | Rank #3 | URIDIUM x 5000; Title: title_hunter"
        );
    }
}
