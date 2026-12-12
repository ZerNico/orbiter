//! What is bought, built or sent: the auction, shop, galaxy gate builder, dispatch and Skylab.

use std::collections::{BTreeMap, BTreeSet};

use orbiter_protocol::{
    AnyGalaxyGateBuilderItemModule, BaseKey, DispatchGateModuleStatusType,
    DispatchLootMessageCommandMessageType, DispatchMessageCommandMessageType,
    GalaxyGateBuilderGateModuleGateState, GalaxyGateBuilderMultiEnergyCommandErrorCode,
    GalaxyGateBuilderSetupGateCommandErrorCode, Message,
};

use super::{Ms, World, secs_left};

impl World {
    /// [`World::apply`] for these messages.
    pub(super) fn apply_trade(&mut self, message: &Message, now: Ms) {
        match message {
            Message::DispatchSlotInfoCommand(slots) => {
                self.dispatch.slots = Some((slots.availableSlotCount, slots.currentMaxSlotCount));
            }
            Message::DispatchGetRetrieverListCommand(list) => {
                self.dispatch.running = (list.retrieverList.iter().flatten())
                    .map(|r| Retriever {
                        id: r.id,
                        slot: r.slotId,
                        left_s: r.duration,
                    })
                    .collect();
                self.dispatch.list_at = Some(now);
                self.dispatch.lists += 1;
            }
            Message::AuctionListCommand(list) => {
                self.auction.lots = (list.auctionList.iter().flatten())
                    .map(|l| lot(l))
                    .collect();
                self.auction.left =
                    [list.hourSubSec, list.daySubSec, list.weekSubSec].map(i64::from);
                self.auction.results = (list.historyList.iter().flatten())
                    .map(|h| AuctionResult {
                        loot: h.lootId.clone(),
                        kind: h.r#type.clone(),
                        group: h.group.clone(),
                        price: h.currendBid,
                        winner_id: h.winnerId,
                        winner: h.winnerName.clone(),
                    })
                    .collect();
                self.auction.at = Some(now);
                self.auction.lists += 1;
                tracing::info!(
                    "auction: {} lots, {} bids of ours, {} results",
                    list.auctionList.len(),
                    list.myBidList.len(),
                    list.historyList.len()
                );
            }
            // The lot bid on, as it is now, without waiting for a list.
            Message::AuctionBidCommand(bid) => {
                if bid.success
                    && let Some(mine) = bid.myBid.as_deref().filter(|l| !l.id.is_empty())
                {
                    let mine = lot(mine);
                    match (self.auction.lots.iter_mut())
                        .find(|l| l.loot == mine.loot && l.kind == mine.kind)
                    {
                        Some(known) => *known = mine,
                        None => self.auction.lots.push(mine),
                    }
                }
                let key = bid
                    .stack
                    .as_ref()
                    .map_or(BaseKey::default(), |s| s.enumBaseKey);
                let seq = self.auction.answer.map_or(1, |(seq, ..)| seq + 1);
                self.auction.answer = Some((seq, bid.success, key));
            }
            Message::ShopItemListCommand(list) => self.shop.listed(list, now),
            Message::ShopItemBuyCommand(buy) => self.shop.answered(buy, now),
            Message::GalaxyGateBuilderInfoCommand(info) => {
                self.gg.info_at = Some(now);
                self.gg.sale = info.spinOnSale;
                self.gg.spin_cost = i64::from(info.energy_cost.max(0));
                self.gg.free = info.samples;
                (self.gg.gate_day, self.gg.bonus_day) = (info.galaxyGateDay, info.bonusRewardsDay);
                let amounts: BTreeSet<i64> = (info.spinAmounts.iter())
                    .filter(|&&n| n > 0)
                    .map(|&n| i64::from(n))
                    .collect();
                if !amounts.is_empty() {
                    self.gg.amounts = amounts.into_iter().collect();
                }
                let gates: BTreeMap<String, GgGate> = (info.gates.iter().flatten())
                    .filter(|g| !g.mode.is_empty())
                    .map(|g| {
                        let progress: Vec<GgProgress> = (g.multiGateProgressModules.iter())
                            .flatten()
                            .map(|p| GgProgress {
                                name: p.name.clone(),
                                gate: progress_gate(&p.name),
                                current: i64::from(p.current.max(0)),
                                total: i64::from(p.total.max(0)),
                            })
                            .collect();
                        let gate = GgGate {
                            id: g.id,
                            parts: i64::from(g.currPart.max(0)),
                            total: progress.iter().map(|p| p.total).sum(),
                            lives: g.livesLeft.max(0),
                            multiplier: g.multiplier.max(0),
                            finished: g.state == GalaxyGateBuilderGateModuleGateState::FINISHED,
                            wave: g.currWave,
                            progress,
                        };
                        (g.mode.clone(), gate)
                    })
                    .collect();
                if !gates.is_empty() {
                    self.gg.gates = gates;
                }
                if let Some(hero) = &mut self.hero
                    && info.money > 0
                {
                    hero.uridium = info.money;
                }
            }
            Message::GalaxyGateBuilderMultiEnergyCommand(spin) => {
                self.gg.spins += 1;
                if spin.errorCode == GalaxyGateBuilderMultiEnergyCommandErrorCode::NONE {
                    self.gg.free = spin.samples;
                    if let Some(hero) = &mut self.hero {
                        hero.uridium = spin.money;
                    }
                    if let Some(gate) = self.gg.gates.get_mut(&spin.gateMode) {
                        gate.multiplier = spin.multiplier.max(0);
                    }
                    for item in spin.items.iter().flatten() {
                        if let AnyGalaxyGateBuilderItemModule::GalaxyGateBuilderPartItemModule(part) =
                            item.as_ref()
                            && !part.duplicate
                            && let Some(gate) = self.gg.gate_mut(part.gate_id)
                        {
                            gate.parts = gate.parts.max(i64::from(part.current));
                        }
                    }
                }
            }
            Message::GalaxyGateBuilderSetupGateCommand(setup) => {
                if setup.errorCode == GalaxyGateBuilderSetupGateCommandErrorCode::NONE
                    && let Some(gate) = self.gg.gate_mut(setup.id)
                {
                    (gate.lives, gate.parts, gate.finished, gate.multiplier) =
                        (setup.livesLeft, 0, false, 0);
                }
            }
            Message::GalaxyGateBuilderGateCompleteCommand(done) => {
                if let Some(gate) = self.gg.gate_mut(done.gateId) {
                    (gate.parts, gate.finished, gate.lives) = (i64::from(done.currPart), true, 0);
                }
            }
            Message::GalaxyGateBuilderGateWaveUpdateCommand(wave) => {
                if let Some(gate) = self.gg.gate_mut(wave.gateId) {
                    gate.wave = wave.currWave;
                }
            }
            Message::GalaxyGateBuilderGateLifeLostCommand(lost) => {
                if let Some(gate) = self.gg.gate_mut(lost.gateId) {
                    gate.lives = lost.livesLeft.max(0);
                }
            }
            Message::DispatchGetGateListCommand(list) => {
                self.dispatch.gates = (list.gateList.iter().flatten())
                    .map(|g| (g.gateId, g.status, g.timeLeft))
                    .collect();
                self.dispatch.gates_at = Some(now);
            }
            Message::DispatchMessageCommand(m) => {
                let seq = self.dispatch.message.map_or(1, |(seq, _)| seq + 1);
                self.dispatch.message = Some((seq, m.messageType));
            }
            Message::DispatchLootMessageCommand(m) => {
                let seq = self.dispatch.loot.map_or(1, |(seq, _)| seq + 1);
                self.dispatch.loot = Some((seq, m.messageType));
            }
            Message::SkylabMainViewCommand(view) => {
                self.skylab.modules = (view.listModule.iter().flatten())
                    .map(|m| {
                        let state = SkylabModuleState {
                            level: m.level,
                            max_level: m.maxLevel,
                            state: m.state.clone(),
                            power: m.currentPower,
                            max_power: m.maxPower,
                            efficiency: m.efficiency,
                        };
                        (m.moduleType.clone(), state)
                    })
                    .collect();
                self.skylab.ores = SkylabOre::list(&view.oreList);
                self.skylab.main_at = Some(now);
            }
            Message::SkylabViewModuleBackCommand(back) if !back.moduleName.is_empty() => {
                (self.skylab.details)
                    .insert(back.moduleName.clone(), SkylabDetails::read(back, now));
            }
            // After a robot purchase: the robots of the module it was for.
            Message::SkylabModuleProductivityCommand(p) => {
                if let Some(module) = self.skylab.robot_bought_for.take()
                    && let Some(details) = self.skylab.details.get_mut(&module)
                {
                    details.robots(p);
                }
            }
            Message::SkylabUnifiedReceiptCommand(r) => {
                let keys = |list: &[Option<Box<orbiter_protocol::BaseStackCommand>>]| {
                    (list.iter().flatten())
                        .map(|s| super::hangar::reason(Some(s)))
                        .collect::<Vec<_>>()
                };
                let receipt = SkylabReceipt {
                    subaction: r.subaction.clone(),
                    construction: r.construction.clone(),
                    ok: r.resultId == 1,
                    result_id: r.resultId,
                    errors: keys(&r.errorId),
                    successes: keys(&r.sucessId),
                    transport_price: r.transportPrice,
                    at: now,
                };
                if receipt.subaction == "startTransport" {
                    tracing::info!(
                        "skylab: transport receipt: resultId {}, errors {:?}, success ids {:?}, transportPrice {}, construction {:?}",
                        receipt.result_id,
                        receipt.errors,
                        receipt.successes,
                        receipt.transport_price,
                        receipt.construction
                    );
                    self.skylab.transport_receipt = Some(receipt.clone());
                }
                self.skylab.receipt = Some(receipt);
            }
            _ => {}
        }
    }
}

/// The dispatch, as the server last said.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Dispatch {
    /// Retriever slots free and in all (`DispatchSlotInfoCommand`).
    pub slots: Option<(i16, i16)>,
    /// The retrievers running, when that list came and how many lists came.
    pub running: Vec<Retriever>,
    pub list_at: Option<Ms>,
    pub lists: u32,
    /// The server's last message and collect news, each counted.
    pub message: Option<(u32, DispatchMessageCommandMessageType)>,
    pub loot: Option<(u32, DispatchLootMessageCommandMessageType)>,
    /// The galaxy gates to dispatch: each gate's id, state and seconds left
    /// (`DispatchGetGateListCommand`), and when that list came.
    pub gates: Vec<(i16, DispatchGateModuleStatusType, i64)>,
    pub gates_at: Option<Ms>,
}

/// The auction, as its last list said (`AuctionListCommand`).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Auction {
    pub lots: Vec<Lot>,
    /// The seconds left in the hourly, daily and weekly slots when the list came, and when it
    /// came; how many lists came.
    pub left: [i64; 3],
    pub at: Option<Ms>,
    pub lists: u32,
    /// The last bid's answer, counted: accepted, or refused and why (a `BaseKey`).
    pub answer: Option<(u32, bool, BaseKey)>,
    /// The last rounds' results, as the list had them (`historyList`).
    pub results: Vec<AuctionResult>,
}

impl Auction {
    /// A slot's round ran out since the last list (its countdown reached 0): the list has the
    /// old lots and not yet that round's results.
    pub fn round_ended(&self, now: Ms) -> bool {
        self.at.is_some_and(|at| {
            self.left
                .iter()
                .any(|&s| s >= 0 && secs_left(s, at, now) <= 0)
        })
    }
}

/// A lot won in a past round: its item, slot (`hour`, `day`, `week`), category, the winning
/// bid and the winner.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AuctionResult {
    pub loot: String,
    pub kind: String,
    pub group: String,
    pub price: i64,
    pub winner_id: i32,
    pub winner: String,
}

/// The galaxy gate builder (`GalaxyGateBuilderInfoCommand` and the like).
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Gg {
    /// When its info last came.
    pub info_at: Option<Ms>,
    /// The spins are on sale (`spinOnSale`).
    pub sale: bool,
    /// Uridium per spin, extra energy (free spins), and the spin amounts offered.
    pub spin_cost: i64,
    pub free: i64,
    pub amounts: Vec<i64>,
    /// The gates by name (`alpha`…).
    pub gates: BTreeMap<String, GgGate>,
    /// How many spin answers and gate completions came.
    pub spins: u32,
    pub completed: u32,
    /// The last gate completion the log said (`log_msg_gg_completed_<gate>`): its key, the map
    /// the hero was on then, and when.
    pub completed_log: Option<(String, Option<u32>, Ms)>,
    /// Galaxy Gate day and bonus rewards day (`galaxyGateDay`, `bonusRewardsDay`).
    pub gate_day: bool,
    pub bonus_day: bool,
}

impl Gg {
    /// The gates Kronos still needs finished, by key: `None` while that isn't known (no Kronos,
    /// or none of its entries names a gate) or once it's complete (every entry full, or Kronos
    /// built or on the map).
    pub fn kronos_short(&self) -> Option<Vec<&'static str>> {
        let kronos = self.gates.get("kronos")?;
        if kronos.built("kronos") || kronos.lives > 0 {
            return None;
        }
        let short: Vec<&'static str> = (kronos.progress.iter())
            .filter(|p| p.current < p.total)
            .filter_map(|p| p.gate)
            .collect();
        (!short.is_empty()).then_some(short)
    }

    /// The gate with this builder id.
    fn gate_mut(&mut self, id: i8) -> Option<&mut GgGate> {
        self.gates.values_mut().find(|g| g.id == id)
    }
}

/// An auction lot: its item (`lootId`), slot (`hour`, `day`, `week`), category, the highest
/// bid and who made it, ours (0: none), and its buy-now price, if it can be bought now.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Lot {
    pub loot: String,
    pub kind: String,
    pub group: String,
    pub highest: i64,
    pub highest_by: i32,
    pub mine: i64,
    pub buy_now: Option<i64>,
}

fn lot(l: &orbiter_protocol::AuctionDataCommand) -> Lot {
    Lot {
        loot: l.id.clone(),
        kind: l.r#type.clone(),
        group: l.group.clone(),
        highest: l.highestBid,
        highest_by: l.highestBidderId,
        mine: l.myBid,
        buy_now: l.instantBuy.then_some(l.price),
    }
}

/// A galaxy gate in the builder: its id, parts built of how many (0: not said), lives left on
/// the map, its multiplier, and whether it's finished.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct GgGate {
    pub id: i8,
    pub parts: i64,
    pub total: i64,
    pub lives: i32,
    pub multiplier: i8,
    pub finished: bool,
    /// The wave it's on.
    pub wave: i16,
    /// Kronos's parts by the gates finished for them (`multiGateProgressModules`).
    pub progress: Vec<GgProgress>,
}

/// A gate Kronos takes finished, how many times of how many: its name as the server said it,
/// and the gate's key where known.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct GgProgress {
    pub name: String,
    pub gate: Option<&'static str>,
    pub current: i64,
    pub total: i64,
}

/// The gate a Kronos progress entry names: by key (`alpha`, `GG Alpha`, `gg_alpha`), symbol
/// (`α`) or builder id (`1`); `None` for no gate, or more than one.
pub fn progress_gate(name: &str) -> Option<&'static str> {
    const KEYS: [(&str, char); 8] = [
        ("alpha", 'α'),
        ("beta", 'β'),
        ("gamma", 'γ'),
        ("delta", 'δ'),
        ("epsilon", 'ε'),
        ("zeta", 'ζ'),
        ("kappa", 'κ'),
        ("lambda", 'λ'),
    ];
    let name = name.trim().to_lowercase();
    if let Ok(id) = name.parse::<i8>() {
        return KEYS.iter().map(|k| k.0).find(|&k| gg_gate(k).0 == id);
    }
    let mut named = (KEYS.iter())
        .filter(|(key, symbol)| name.contains(key) || name.contains(*symbol))
        .map(|k| k.0);
    match (named.next(), named.next()) {
        (Some(key), None) => Some(key),
        _ => None,
    }
}

impl GgGate {
    /// Its parts in all: the server's word, else the catalogue's (by its builder name).
    pub fn total(&self, name: &str) -> i64 {
        if self.total > 0 {
            self.total
        } else {
            gg_gate(name).1
        }
    }

    /// Built: finished, or all its parts.
    pub fn built(&self, name: &str) -> bool {
        self.finished || self.parts >= self.total(name)
    }
}

/// A galaxy gate by its builder name: its id and parts in all (when the server doesn't say).
pub fn gg_gate(name: &str) -> (i8, i64) {
    match name {
        "alpha" => (1, 34),
        "beta" => (2, 48),
        "gamma" => (3, 82),
        "delta" => (4, 128),
        "epsilon" => (5, 99),
        "zeta" => (6, 111),
        "kappa" => (7, 120),
        "lambda" => (8, 45),
        "kronos" => (12, 21),
        "hades" => (13, 45),
        _ => (19, 100),
    }
}

/// A dispatch retriever running: which (its catalogue id), in which slot, and the seconds it
/// had left when the list came.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Retriever {
    pub id: i16,
    pub slot: i16,
    pub left_s: i64,
}

/// The Skylab as the server last said: its modules by their wire
/// name and its ores (`SkylabMainViewCommand`, and when that came), each module's details as
/// last looked at (`SkylabViewModuleBackCommand`, its robots also from a
/// `SkylabModuleProductivityCommand` after a purchase), the module a robot was last bought for,
/// and the last action's answer (`SkylabUnifiedReceiptCommand`). Also what was asked and when,
/// so the Skylab window can say it's waiting, and the module that window shows the details of.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Skylab {
    pub modules: BTreeMap<String, SkylabModuleState>,
    pub ores: Vec<SkylabOre>,
    pub main_at: Option<Ms>,
    pub details: BTreeMap<String, SkylabDetails>,
    pub robot_bought_for: Option<String>,
    pub receipt: Option<SkylabReceipt>,
    /// The last answer to a transport (started, refused, arrived): kept apart, as the refresh
    /// sent after it answers too.
    pub transport_receipt: Option<SkylabReceipt>,
    /// When a transport was last sent.
    pub transport_asked: Option<Ms>,
    /// When a transport was last held back (Palladium's sell ship).
    pub transport_held: Option<Ms>,
    /// When the main view was last asked for.
    pub main_asked: Option<Ms>,
    /// When each module's view was last asked for.
    pub views_asked: BTreeMap<String, Ms>,
    /// The last upgrade asked for: the module, and when.
    pub upgrade_asked: Option<(String, Ms)>,
    /// The module the Skylab window shows the details of.
    pub selected: Option<String>,
}

/// A module of the main view: its level of how many, its state (`ACTIVE`, `UPGRADE`…), its
/// power (now, at most; -1 for none) and efficiency.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkylabModuleState {
    pub level: i32,
    pub max_level: i32,
    pub state: String,
    pub power: i32,
    pub max_power: i32,
    pub efficiency: i32,
}

impl SkylabModuleState {
    /// Being upgraded.
    pub fn upgrading(&self) -> bool {
        self.state == "UPGRADE"
    }

    /// Running.
    pub fn active(&self) -> bool {
        self.state == "ACTIVE"
    }
}

/// An ore the Skylab stores (`SkylabStorageOreCommand`): its name, how much, and its room.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkylabOre {
    pub name: String,
    pub stored: i32,
    pub capacity: i32,
}

impl SkylabOre {
    fn list(ores: &[Option<Box<orbiter_protocol::SkylabStorageOreCommand>>]) -> Vec<Self> {
        (ores.iter().flatten())
            .map(|o| Self {
                name: o.oreName.clone(),
                stored: o.current,
                capacity: o.capacity,
            })
            .collect()
    }
}

/// A module looked at, when that came: its upgrade (seconds left, cost, seconds it takes,
/// uridium to finish at once), its collector (production, seconds left and at most), its robots
/// (active, in storage, at most, bonus, efficiency) and their two price tiers (`priceType`,
/// value), and the Xenomit module's energy.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkylabDetails {
    pub at: Ms,
    pub upgrade_left_s: i64,
    pub upgrade_s: i64,
    pub upgrade_credits: i32,
    pub upgrade_prometium: i32,
    pub upgrade_endurium: i32,
    pub upgrade_terbium: i32,
    pub upgrade_uridium: i32,
    pub production: i32,
    pub collector_left_s: i64,
    pub collector_max_s: i64,
    pub robots_active: i32,
    pub robots_stored: i32,
    pub robots_max: i32,
    pub robots_bonus: i32,
    pub robots_efficiency: i32,
    pub prices: [Option<(String, i32)>; 2],
    /// Active energy, active consumption, active efficiency, inactive consumption.
    pub xeno: [i32; 4],
}

impl SkylabDetails {
    fn read(back: &orbiter_protocol::SkylabViewModuleBackCommand, now: Ms) -> Self {
        let mut details = Self {
            at: now,
            ..Self::default()
        };
        if let Some(u) = &back.upgrade {
            details.upgrade_left_s = u.timeLeft;
            details.upgrade_s = u.timeNormal;
            details.upgrade_credits = u.credits;
            details.upgrade_prometium = u.prometium;
            details.upgrade_endurium = u.endurium;
            details.upgrade_terbium = u.terbium;
            details.upgrade_uridium = u.uridiumInstant;
        }
        if let Some(c) = &back.collectorInfo {
            details.production = c.production;
            details.collector_left_s = c.leftTime;
            details.collector_max_s = c.maxTime;
        }
        if let Some(p) = &back.productivity {
            details.robots(p);
        }
        if let Some(x) = &back.xenoInfo {
            details.xeno = [
                x.activeEnergy,
                x.activeConsumption,
                x.activeEfficiency,
                x.inactiveConsumption,
            ];
        }
        details
    }

    fn robots(&mut self, p: &orbiter_protocol::SkylabModuleProductivityCommand) {
        let price = |p: &Option<Box<orbiter_protocol::SkylabRobotPriceCommand>>| {
            p.as_ref().map(|p| (p.priceType.clone(), p.value))
        };
        self.robots_active = p.active;
        self.robots_stored = p.inStorage;
        self.robots_max = p.maxActive;
        self.robots_bonus = p.bonus;
        self.robots_efficiency = p.efficienty;
        self.prices = [price(&p.type1Price), price(&p.type2Price)];
    }
}

/// The answer to a Skylab action: its `subaction` and `construction`, done (`resultId` 1), the
/// keys of its `errorId` and `sucessId` lists (`skylab_message_transport_alreadyActive`…), the
/// uridium a paid transport costs, when.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SkylabReceipt {
    pub subaction: String,
    pub construction: String,
    pub ok: bool,
    pub result_id: i32,
    pub errors: Vec<String>,
    pub successes: Vec<String>,
    pub transport_price: i32,
    pub at: Ms,
}

/// What a transport's receipt says.
#[derive(Clone, Debug, PartialEq)]
pub enum TransportAnswer {
    /// Under way (`skylab_history_transfer_ship_started`).
    Started,
    /// In the cargo (`skylab_history_transfer_ship_finished`, sent when it lands).
    Arrived,
    /// Refused, and why (a `skylab_message_transport_…` key).
    Refused(String),
    /// None of those.
    Unclear,
}

impl SkylabReceipt {
    /// What it says of a transport, by its keys in either list (the game may put a success's
    /// text in `errorId` too).
    pub fn transport(&self) -> TransportAnswer {
        let keys = || self.errors.iter().chain(&self.successes);
        if keys().any(|k| k == "skylab_history_transfer_ship_finished") {
            TransportAnswer::Arrived
        } else if let Some(k) = keys().find(|k| k.starts_with("skylab_message_transport_")) {
            TransportAnswer::Refused(k.clone())
        } else if self.ok || keys().any(|k| k == "skylab_history_transfer_ship_started") {
            TransportAnswer::Started
        } else {
            TransportAnswer::Unclear
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiter_protocol::{
        GalaxyGateBuilderGateModule, GalaxyGateBuilderInfoCommand,
        GalaxyGateBuilderMultiGateProgressModule,
    };

    fn entry(
        name: &str,
        current: i16,
        total: i16,
    ) -> Option<Box<GalaxyGateBuilderMultiGateProgressModule>> {
        Some(Box::new(GalaxyGateBuilderMultiGateProgressModule {
            current,
            total,
            name: name.into(),
        }))
    }

    #[test]
    fn kronos_keeps_its_progress_by_gate_and_the_days() {
        let kronos = GalaxyGateBuilderGateModule {
            id: 12,
            mode: "kronos".into(),
            currPart: 9,
            multiGateProgressModules: vec![
                entry("alpha", 4, 4),
                entry("GG Beta", 1, 3),
                entry("γ", 1, 1),
                entry("4", 0, 1),
                entry("gg_epsilon", 0, 4),
                entry("zeta", 1, 1),
                entry("kappa", 2, 2),
                entry("lambda", 0, 5),
            ],
            ..Default::default()
        };
        let mut world = World::default();
        world.apply(
            &Message::GalaxyGateBuilderInfoCommand(GalaxyGateBuilderInfoCommand {
                gates: vec![Some(Box::new(kronos))],
                galaxyGateDay: true,
                bonusRewardsDay: true,
                ..Default::default()
            }),
            0,
        );
        assert!(world.gg.gate_day && world.gg.bonus_day);
        let kronos = &world.gg.gates["kronos"];
        assert_eq!(kronos.total, 21);
        let gates: Vec<_> = kronos.progress.iter().map(|p| p.gate).collect();
        assert_eq!(
            gates,
            [
                "alpha", "beta", "gamma", "delta", "epsilon", "zeta", "kappa", "lambda"
            ]
            .map(Some)
        );
        assert_eq!(
            world.gg.kronos_short(),
            Some(vec!["beta", "delta", "epsilon", "lambda"])
        );
    }

    #[test]
    fn a_progress_name_maps_to_one_gate_or_none() {
        assert_eq!(progress_gate(" Lambda "), Some("lambda"));
        assert_eq!(progress_gate("κ"), Some("kappa"));
        assert_eq!(progress_gate("8"), Some("lambda"));
        assert_eq!(progress_gate("kronos"), None);
        assert_eq!(progress_gate("alpha_beta"), None);
        assert_eq!(progress_gate("12"), None);
    }

    #[test]
    fn kronos_complete_or_unnamed_is_not_short() {
        let mut gg = Gg::default();
        assert_eq!(gg.kronos_short(), None);
        let full = GgProgress {
            name: "alpha".into(),
            gate: Some("alpha"),
            current: 4,
            total: 4,
        };
        let unnamed = GgProgress {
            name: "?".into(),
            current: 0,
            total: 3,
            ..GgProgress::default()
        };
        let kronos = GgGate {
            total: 7,
            progress: vec![full, unnamed],
            ..GgGate::default()
        };
        gg.gates.insert("kronos".into(), kronos);
        assert_eq!(gg.kronos_short(), None);
    }
}
