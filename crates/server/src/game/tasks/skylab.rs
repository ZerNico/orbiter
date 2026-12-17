//! Skylab Builder: every Check every
//! minutes (5 s while the Skylab hasn't answered) it asks for the Skylab's main view and looks at
//! each module, then, 700 ms on, acts one step at a time: with Buy collector robots a robot for
//! each collector short of its most (at most 12), at the price that isn't uridium, 400 ms apart;
//! then the upgrades ticked, the Base module first and the others below its level (any level once
//! it's at 20, or before it's known), 2 s apart. An upgrade the Skylab refused isn't asked again
//! until the next check; a collector whose robot didn't register is left until the next check.
//!
//! Upgrades are paid in credits and the Skylab's own ores, robots in credits; never uridium. One
//! whose looked-at cost is more than the Skylab stores or the credits isn't asked (the game
//! doesn't answer it), and what's short is said once a check.
//!
//! With Promerium or Seprom ticked, each check (before the robots and upgrades) sends each to
//! the ship while the cargo holds less than Keep in cargo: Per send at most, no more than the
//! Skylab stores, the cargo has room for right then (one unit takes one) less 100 kept free
//! for what the ship collects meanwhile, or the cargo needs to reach Keep in
//! cargo; under Min send, none. Refused for the room, none goes until the cargo holds less than
//! it did then, and the next sends half that room (down to a sixteenth) until one starts. One transport at a time: the next once the one
//! sent is in (the Skylab says it landed, or the cargo holds more of an ore sent), the Skylab
//! refused it, or once it should long be in (7.2 s an ore, 3.6 s with premium, and 5 minutes;
//! the Skylab then says if one still runs). Sent as the game's own Send button does: the
//! transport module's page opened, then the transport from it in the free mode (none named),
//! never a paid one. The Skylab's whole answer is logged, and when none came in 10 s.
//!
//! Never from Palladium's sell ship (or a third ship in its hangar mode): the transport lands in
//! the cargo of the ship flown, and the sell ship only rides to 5-2 and back to sell palladium;
//! the game refused the transports sent from it. The collect ship sends them.

use std::collections::{BTreeMap, BTreeSet};

use crate::api::{ModuleKind, Profile, SkylabModule, SkylabModuleView, SkylabSettings};
use crate::game::bot::Orders;
use crate::game::fmt::{left, thousands};
use crate::game::modules::palladium::{self, Role};
use crate::game::said::Said;
use crate::game::world::{Ms, SkylabModuleState, TransportAnswer, World, due, mins, secs_left};

/// The Base module's last level (`MAX_MODULE_LEVEL`).
const MAX_MODULE_LEVEL: i32 = 20;
const MAX_ACTIVE_ROBOTS: i32 = 12;
/// From asking for the views to acting on them (`REFRESH_SETTLE_MS`).
const SETTLE: Ms = 700;
/// Between checks while the Skylab hasn't answered (`EMPTY_RETRY_MS`).
const EMPTY_RETRY: Ms = 5000;
const ROBOT_SPACING: Ms = 400;
const UPGRADE_SPACING: Ms = 2000;
/// Promerium's and Seprom's `OreType`s.
const PROMERIUM: i32 = 6;
const SEPROM: i32 = 7;
/// The transport module's wire name: the page the game's Send button is on.
pub const TRANSPORT_MODULE: &str = "TRANSPORT_MODULE";
/// A transport's time an ore, and with premium.
const TRANSPORT_PER_ORE: Ms = 7200;
const TRANSPORT_PER_ORE_PREMIUM: Ms = 3600;
/// A transport not seen in this long after it should have landed is no longer waited for.
const TRANSPORT_MARGIN: Ms = 5 * 60_000;
/// No answer to a transport in this long is logged.
const TRANSPORT_SILENCE: Ms = 10_000;
/// The Skylab's answer when one runs already.
const ALREADY_ACTIVE: &str = "skylab_message_transport_alreadyActive";
/// The Skylab's answer when the ship's cargo hasn't the room.
const NO_ROOM: &str = "skylab_message_transport_notEnoughSpaceInShipStorage";
/// The cargo's room kept free of a transport: for what the ship collects meanwhile.
const KEPT_FREE: i64 = 100;
/// The room halved at most this often after the Skylab refused for it.
const MAX_ROOM_HALVINGS: u32 = 4;

/// What to ask of the Skylab (`SkylabActionRequest`, `SkylabViewModuleRequest`,
/// `SkylabPurchaseRobotRequest`): its main view, a module's view, a module's upgrade, a robot
/// for a module at a price tier (1 or 2).
#[derive(Debug, PartialEq, Clone, Copy)]
pub enum SkylabOrder {
    Refresh,
    View(&'static str),
    Upgrade(&'static str),
    BuyRobot {
        construction: &'static str,
        tier: i32,
    },
    /// Promerium and Seprom to the ship, as the game's Send button.
    Transport {
        promerium: i32,
        seprom: i32,
    },
}

#[derive(Default)]
pub struct SkylabBuilder {
    checked_at: Option<Ms>,
    actions_at: Ms,
    next_upgrade: Ms,
    next_robot: Ms,
    /// Collectors left alone until the next check.
    blocked: BTreeSet<SkylabModule>,
    /// Modules whose upgrade the Skylab refused since the last check (the receipt is only the
    /// last one: two refused would otherwise take turns).
    refused: BTreeSet<SkylabModule>,
    /// The level each module's upgrade was asked at since the last check: still there and not
    /// upgrading at the next turn, the Skylab took no notice (no receipt either), so it counts as
    /// refused.
    asked: BTreeMap<SkylabModule, i32>,
    /// Modules whose upgrade costs more than there is, said since the last check.
    short: BTreeSet<SkylabModule>,
    /// The robots a collector should have once the last one bought registered.
    expected: BTreeMap<SkylabModule, i32>,
    /// The transport under way, as far as known.
    transport: Option<Transport>,
    /// The room halved this often: the Skylab refused for it since one last started.
    room_halvings: u32,
    /// The cargo when the Skylab last refused for the room: none goes until it holds less.
    refused_at_cargo: Option<i32>,
    /// A transport looked at on this check.
    transport_checked: bool,
    /// The last transport receipt acted on, and the last transport whose silence was logged
    /// (by when each came or went).
    answered: Option<Ms>,
    silence_said: Option<Ms>,
    /// Why no transport went, said once.
    said: Said,
}

/// A transport sent (or the Skylab's word that one runs): when, how much of each, the cargo's
/// Promerium and Seprom then, when it should long be in, and whether the Skylab said it started.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Transport {
    at: Ms,
    promerium: i64,
    seprom: i64,
    cargo: (i64, i64),
    until: Ms,
    started: bool,
}

impl SkylabBuilder {
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        // The Skylab window's transports too.
        self.silence(world, now);
        let settings = &profile.tasks.skylab;
        if !settings.enabled {
            return;
        }
        self.transport_answer(world, now);
        let interval = interval(world, profile);
        if due(self.checked_at, interval, now) {
            self.checked_at = Some(now);
            self.blocked.clear();
            self.expected.clear();
            self.refused.clear();
            self.asked.clear();
            self.short.clear();
            self.transport_checked = false;
            orders.skylab.push(SkylabOrder::Refresh);
            orders
                .skylab
                .extend(SkylabModule::ALL.map(|m| SkylabOrder::View(m.construction())));
            self.actions_at = now + SETTLE;
            return;
        }
        if let Some(r) = &world.skylab.receipt
            && r.subaction == "upgrade"
            && !r.ok
            && self.checked_at.is_some_and(|at| r.at >= at)
            && let Some(module) = SkylabModule::ALL
                .into_iter()
                .find(|m| m.construction() == r.construction)
        {
            self.refused.insert(module);
        }
        if now < self.actions_at {
            return;
        }
        if !self.transport_checked && !world.skylab.modules.is_empty() {
            self.transport_checked = true;
            self.transport(world, profile, now, orders);
        }
        if settings.buy_collector_robots {
            for module in SkylabModule::ALL.into_iter().filter(|m| m.collector()) {
                if self.robot(world, module, now, orders) {
                    return;
                }
            }
        }
        if self.upgrade(world, profile, SkylabModule::BaseModule, now, orders) {
            return;
        }
        let base = state(world, SkylabModule::BaseModule).map_or(-1, |m| m.level);
        for module in SkylabModule::ALL {
            if module == SkylabModule::BaseModule {
                continue;
            }
            let level = state(world, module).map_or(0, |m| m.level.max(0));
            let below_base = base == MAX_MODULE_LEVEL || base < 0 || level < base;
            if below_base && self.upgrade(world, profile, module, now, orders) {
                return;
            }
        }
    }

    /// Logs a transport sent (here or from the Skylab window) that got no answer in 10 s.
    fn silence(&mut self, world: &World, now: Ms) {
        let sky = &world.skylab;
        let Some(asked) = sky.transport_asked else {
            return;
        };
        let answered = (sky.transport_receipt.as_ref()).is_some_and(|r| r.at >= asked);
        if answered || now < asked + TRANSPORT_SILENCE || self.silence_said == Some(asked) {
            return;
        }
        self.silence_said = Some(asked);
        tracing::info!(
            "skylab: no transport receipt in {} s",
            TRANSPORT_SILENCE / 1000
        );
    }

    /// The Skylab's answers to the transport sent, each once: started, landed (it's over),
    /// refused (it's off; none runs while it says one does already).
    fn transport_answer(&mut self, world: &World, now: Ms) {
        let (Some(t), Some(r)) = (&mut self.transport, &world.skylab.transport_receipt) else {
            return;
        };
        if r.at < t.at || self.answered == Some(r.at) {
            return;
        }
        self.answered = Some(r.at);
        match r.transport() {
            TransportAnswer::Started => {
                (self.room_halvings, self.refused_at_cargo) = (0, None);
                if !t.started {
                    t.started = true;
                    let ms = (t.until - TRANSPORT_MARGIN).saturating_sub(now);
                    let left = left(i64::try_from(ms / 1000).unwrap_or(0));
                    tracing::info!("skylab: transport started, lands in about {left}");
                }
            }
            TransportAnswer::Arrived => {
                tracing::info!("skylab: transport in after {} min", (now - t.at) / 60_000);
                self.transport = None;
            }
            TransportAnswer::Refused(error) if error == ALREADY_ACTIVE => {
                if t.promerium + t.seprom > 0 {
                    tracing::info!("skylab: a transport runs already, waiting for it");
                    (t.promerium, t.seprom) = (0, 0);
                }
            }
            TransportAnswer::Refused(error) => {
                tracing::warn!("skylab: transport refused ({error})");
                if error == NO_ROOM {
                    self.room_halvings = (self.room_halvings + 1).min(MAX_ROOM_HALVINGS);
                    self.refused_at_cargo = world.hero.as_ref().map(|h| h.cargo);
                }
                self.transport = None;
            }
            TransportAnswer::Unclear => {
                tracing::info!(
                    "skylab: transport answer says neither started nor refused, waiting"
                );
            }
        }
    }

    /// Sends Promerium and Seprom to the ship as set, if none is under way.
    fn transport(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let settings = &profile.tasks.skylab;
        if !settings.transport_promerium && !settings.transport_seprom {
            return;
        }
        let cargo = |ore| world.ores.get(&ore).copied().unwrap_or(0);
        let held = (cargo(PROMERIUM), cargo(SEPROM));
        if let Some(t) = self.transport {
            if held.0 > t.cargo.0 || held.1 > t.cargo.1 {
                tracing::info!("skylab: transport in after {} min", (now - t.at) / 60_000);
                self.transport = None;
            } else if now >= t.until {
                tracing::info!(
                    "skylab: transport not seen in after {} min, no longer waited for",
                    (now - t.at) / 60_000
                );
                self.transport = None;
            } else {
                self.say("waiting for the transport under way");
                return;
            }
        }
        if let Some(why) = no_transport(world, profile, now) {
            self.say(why);
            return;
        }
        if let Some(m) = world.skylab.modules.get(TRANSPORT_MODULE)
            && !m.active()
        {
            self.say(&format!("transport module {}", m.state));
            return;
        }
        let Some(hero) = world.hero.as_ref().filter(|h| h.cargo_max > 0) else {
            self.say("cargo not known yet");
            return;
        };
        if !world.ores_known {
            self.say("ore count not known yet");
            return;
        }
        if let Some(at) = self.refused_at_cargo {
            if hero.cargo >= at {
                self.say(&format!(
                    "refused for room at cargo {}: waiting for less",
                    thousands(i64::from(at))
                ));
                return;
            }
            self.refused_at_cargo = None;
        }
        let (used, max) = (i64::from(hero.cargo), i64::from(hero.cargo_max));
        let mut free = (max - used - KEPT_FREE).max(0) >> self.room_halvings;
        let mut why = Vec::new();
        let mut send = [0, 0];
        let ores = [
            (settings.transport_promerium, "Promerium", held.0),
            (settings.transport_seprom, "Seprom", held.1),
        ];
        for (i, (on, name, have)) in ores.into_iter().enumerate() {
            if !on {
                continue;
            }
            let amount = amount(settings, have, stored(world, name), free);
            if amount.sent > 0 {
                send[i] = amount.sent;
                free -= amount.sent;
            } else {
                why.push(format!("{name}: {}", amount.why));
            }
        }
        let [promerium, seprom] = send;
        if promerium + seprom == 0 {
            self.say(&format!("nothing sent ({})", why.join(", ")));
            return;
        }
        let what = [(promerium, "Promerium"), (seprom, "Seprom")]
            .into_iter()
            .filter(|(n, _)| *n > 0)
            .map(|(n, name)| format!("{} {name}", thousands(n)))
            .collect::<Vec<_>>()
            .join(" and ");
        let takes = transport_time(promerium + seprom, hero.premium);
        tracing::info!(
            "skylab: sending {what} to the ship (cargo {}/{}), takes {}",
            thousands(used),
            thousands(max),
            left(i64::try_from(takes / 1000).unwrap_or(0))
        );
        self.said.forget();
        let count = |n: i64| i32::try_from(n).unwrap_or(0);
        orders.skylab.extend([
            SkylabOrder::Transport {
                promerium: count(promerium),
                seprom: count(seprom),
            },
            SkylabOrder::Refresh,
        ]);
        self.transport = Some(Transport {
            at: now,
            promerium,
            seprom,
            cargo: held,
            until: now + takes + TRANSPORT_MARGIN,
            started: false,
        });
    }

    /// Logs why no transport went, when that changed.
    fn say(&mut self, what: &str) {
        self.said.say("skylab", what);
    }

    /// Upgrades `module` if it's ticked, can be upgraded, and the Skylab didn't refuse it since
    /// the last check; true if asked.
    fn upgrade(
        &mut self,
        world: &World,
        profile: &Profile,
        module: SkylabModule,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if !profile.tasks.skylab.upgrade.contains(&module) {
            return false;
        }
        let Some(state) = state(world, module).filter(|s| status(s) == "Available") else {
            return false;
        };
        if now < self.next_upgrade {
            return false;
        }
        if self.refused.contains(&module) {
            return false;
        }
        // The game doesn't answer an upgrade it can't be paid for: not asked, said once a check.
        if let Some(short) = short_for(world, module) {
            if self.short.insert(module) {
                tracing::info!("skylab: {} upgrade waits: {short}", module.name());
            }
            return false;
        }
        if self.asked.get(&module) == Some(&state.level) {
            self.refused.insert(module);
            return false;
        }
        self.asked.insert(module, state.level);
        let construction = module.construction();
        tracing::info!(
            "skylab: Triggering upgrade for {} (lv {} -> {})",
            module.name(),
            state.level,
            state.level + 1
        );
        // The views again, so the next step sees it upgrading.
        orders.skylab.extend([
            SkylabOrder::Upgrade(construction),
            SkylabOrder::Refresh,
            SkylabOrder::View(construction),
        ]);
        self.next_upgrade = now + UPGRADE_SPACING;
        true
    }

    /// Buys a robot for the collector `module` if it has fewer than it can run; true if bought
    /// (or waiting to buy).
    fn robot(&mut self, world: &World, module: SkylabModule, now: Ms, orders: &mut Orders) -> bool {
        if self.blocked.contains(&module) {
            return false;
        }
        let construction = module.construction();
        let Some(details) = world.skylab.details.get(construction) else {
            return false;
        };
        let target = details.robots_max.min(MAX_ACTIVE_ROBOTS);
        let total = details.robots_active + details.robots_stored;
        if total >= target {
            return false;
        }
        if now < self.next_robot {
            return true;
        }
        let name = module.name();
        if let Some(&expected) = self.expected.get(&module)
            && total < expected
        {
            self.blocked.insert(module);
            tracing::warn!(
                "skylab: Robot purchase for {name} did not register (still {total}/{target}, expected {expected}), likely out of credits; pausing this module until the next check"
            );
            return false;
        }
        let tier = (details.prices.iter()).position(|p| {
            p.as_ref()
                .is_some_and(|(kind, _)| !kind.to_lowercase().contains("uridium"))
        });
        let Some(tier) = tier else {
            self.blocked.insert(module);
            tracing::warn!(
                "skylab: Skipping robot buy for {name}: server offered no non-uridium price tier"
            );
            return false;
        };
        let tier = tier as i32 + 1;
        tracing::info!(
            "skylab: Buying 1 robot for {name} type={tier} (active={}/{target} stored={} target={target})",
            details.robots_active,
            details.robots_stored
        );
        orders
            .skylab
            .push(SkylabOrder::BuyRobot { construction, tier });
        self.expected.insert(module, total + 1);
        self.next_robot = now + ROBOT_SPACING;
        true
    }
}

/// Between checks.
fn interval(world: &World, profile: &Profile) -> Ms {
    if world.skylab.modules.is_empty() {
        EMPTY_RETRY
    } else {
        mins(profile.tasks.skylab.check_interval_min.max(1))
    }
}

/// How long a transport of `ores` takes: 7.2 s an ore, 3.6 s with premium.
fn transport_time(ores: i64, premium: bool) -> Ms {
    let per = if premium {
        TRANSPORT_PER_ORE_PREMIUM
    } else {
        TRANSPORT_PER_ORE
    };
    u64::try_from(ores).unwrap_or(0) * per
}

/// Why no transport may go now: in Palladium's hangar mode, on any ship but the collect ship.
/// The transport lands in the cargo of the ship flown; the sell ship only rides to 5-2 and
/// back to sell palladium (the game refused transports sent from it).
pub fn no_transport(world: &World, profile: &Profile, now: Ms) -> Option<&'static str> {
    if profile.module != ModuleKind::Palladium {
        return None;
    }
    match palladium::role(world, profile, now) {
        Role::Sell => Some("on Palladium's sell ship, the collect ship sends it"),
        Role::Other => Some("not on Palladium's collect ship"),
        Role::Unknown => Some("Palladium's ship not known yet"),
        Role::Single | Role::Collect => None,
    }
}

/// What a transport sends of an ore, or why none.
#[derive(Debug, PartialEq)]
struct Amount {
    sent: i64,
    why: String,
}

/// Of an ore the cargo holds `have` of and the Skylab `stock`, with `free` room in the cargo:
/// Per send at most, no more than the stock, the room or what reaches Keep in cargo; none
/// under Min send.
fn amount(settings: &SkylabSettings, have: i64, stock: i32, free: i64) -> Amount {
    let keep = i64::from(settings.keep_in_cargo);
    let none = |why: String| Amount { sent: 0, why };
    if have >= keep {
        return none(format!("{} in the cargo", thousands(have)));
    }
    let stock = i64::from(stock.max(0));
    if stock == 0 {
        return none("none in the Skylab".into());
    }
    if free <= 0 {
        return none("cargo full".into());
    }
    let sent = (keep - have)
        .min(i64::from(settings.per_send))
        .min(stock)
        .min(free);
    let min = i64::from(settings.min_send.max(1));
    if sent < min {
        return none(format!(
            "{} under the {} min",
            thousands(sent),
            thousands(min)
        ));
    }
    Amount {
        sent,
        why: String::new(),
    }
}

/// What `module`'s upgrade costs more of than there is ("needs 2,338 Endurium, has 0"), by
/// its looked-at cost; none when it's affordable or the cost isn't known yet.
fn short_for(world: &World, module: SkylabModule) -> Option<String> {
    let d = world.skylab.details.get(module.construction())?;
    let credits = world.hero.as_ref().map_or(i64::MAX, |h| h.credits);
    let mut short: Vec<String> = [
        ("Prometium", d.upgrade_prometium),
        ("Endurium", d.upgrade_endurium),
        ("Terbium", d.upgrade_terbium),
    ]
    .into_iter()
    .filter(|&(ore, need)| stored(world, ore) < need)
    .map(|(ore, need)| {
        let have = stored(world, ore);
        format!(
            "needs {} {ore}, has {}",
            thousands(need.into()),
            thousands(have.into())
        )
    })
    .collect();
    if credits < i64::from(d.upgrade_credits) {
        short.push(format!(
            "needs {} credits, has {}",
            thousands(d.upgrade_credits.into()),
            thousands(credits)
        ));
    }
    (!short.is_empty()).then(|| short.join(", "))
}

/// How much of `ore` (its name) the Skylab stores.
pub fn stored(world: &World, ore: &str) -> i32 {
    (world.skylab.ores.iter())
        .find(|o| o.name.eq_ignore_ascii_case(ore))
        .map_or(0, |o| o.stored)
}

/// The ores (`OreType`s) the Skylab sends to the ship, as set: not for the Ore Seller to sell.
pub fn transported(profile: &Profile) -> Vec<i32> {
    let s = &profile.tasks.skylab;
    let on = s.enabled;
    [
        (on && s.transport_promerium, PROMERIUM),
        (on && s.transport_seprom, SEPROM),
    ]
    .into_iter()
    .filter_map(|(on, ore)| on.then_some(ore))
    .collect()
}

fn state(world: &World, module: SkylabModule) -> Option<&SkylabModuleState> {
    world.skylab.modules.get(module.construction())
}

/// The module's status as the table has it.
fn status(state: &SkylabModuleState) -> &'static str {
    if state.level >= state.max_level {
        "Max level"
    } else if state.upgrading() {
        "Upgrading"
    } else {
        "Available"
    }
}

/// The Skylab's modules for the UI, in table order.
pub fn views(world: &World, now: Ms) -> Vec<SkylabModuleView> {
    SkylabModule::ALL
        .into_iter()
        .filter_map(|module| {
            let state = state(world, module)?;
            let details = world.skylab.details.get(module.construction());
            let status = status(state);
            Some(SkylabModuleView {
                module,
                level: state.level,
                max_level: state.max_level,
                status: status.to_owned(),
                upgrade_left_s: details
                    .filter(|_| status == "Upgrading")
                    .map(|d| secs_left(d.upgrade_left_s, d.at, now).max(0)),
                robots: details
                    .filter(|_| module.collector())
                    .map(|d| (d.robots_active, d.robots_max.min(MAX_ACTIVE_ROBOTS))),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::world::{SkylabDetails, SkylabOre, SkylabReceipt};

    fn module(level: i32, state: &str) -> SkylabModuleState {
        SkylabModuleState {
            level,
            max_level: 20,
            state: state.into(),
            ..SkylabModuleState::default()
        }
    }

    fn profile(upgrade: &[SkylabModule], robots: bool) -> Profile {
        let mut profile = Profile::default();
        let s = &mut profile.tasks.skylab;
        (s.enabled, s.buy_collector_robots, s.upgrade) = (true, robots, upgrade.to_vec());
        profile
    }

    fn tick(
        builder: &mut SkylabBuilder,
        world: &World,
        profile: &Profile,
        now: Ms,
    ) -> Vec<SkylabOrder> {
        let mut orders = Orders::default();
        builder.tick(world, profile, now, &mut orders);
        orders.skylab
    }

    fn looked_at() -> Vec<SkylabOrder> {
        let mut orders = vec![SkylabOrder::Refresh];
        orders.extend(SkylabModule::ALL.map(|m| SkylabOrder::View(m.construction())));
        orders
    }

    #[test]
    fn looks_every_5_s_until_the_skylab_answers_then_every_check_interval() {
        let profile = profile(&[], false);
        let mut world = World::default();
        let mut builder = SkylabBuilder::default();
        assert_eq!(tick(&mut builder, &world, &profile, 0), looked_at());
        assert!(tick(&mut builder, &world, &profile, 4999).is_empty());
        assert_eq!(tick(&mut builder, &world, &profile, 5000), looked_at());
        world
            .skylab
            .modules
            .insert("BASE_MODULE".into(), module(3, "ACTIVE"));
        assert!(tick(&mut builder, &world, &profile, 10_000).is_empty());
        assert_eq!(
            tick(&mut builder, &world, &profile, 5000 + 30 * 60_000),
            looked_at()
        );
        // Off: nothing asked.
        let off = Profile::default();
        assert!(tick(&mut SkylabBuilder::default(), &world, &off, 0).is_empty());
    }

    #[test]
    fn upgrades_the_base_first_then_the_others_below_its_level() {
        use SkylabModule::*;
        let profile = profile(
            &[BaseModule, SolarModule, StorageModule, PrometidRefinery],
            false,
        );
        let mut world = World::default();
        let modules = &mut world.skylab.modules;
        modules.insert("BASE_MODULE".into(), module(5, "ACTIVE"));
        modules.insert("SOLAR_MODULE".into(), module(5, "ACTIVE"));
        modules.insert("STORAGE_MODULE".into(), module(4, "ACTIVE"));
        modules.insert("PROMETID_REFINERY".into(), module(2, "ACTIVE"));
        let mut builder = SkylabBuilder::default();
        tick(&mut builder, &world, &profile, 0);
        assert!(tick(&mut builder, &world, &profile, 699).is_empty());
        let upgrade = |c| {
            vec![
                SkylabOrder::Upgrade(c),
                SkylabOrder::Refresh,
                SkylabOrder::View(c),
            ]
        };
        assert_eq!(
            tick(&mut builder, &world, &profile, 700),
            upgrade("BASE_MODULE")
        );
        assert!(tick(&mut builder, &world, &profile, 2000).is_empty());
        // The base upgrading: the storage (below it), not the solar module (at its level).
        world.skylab.modules.get_mut("BASE_MODULE").unwrap().state = "UPGRADE".into();
        assert_eq!(
            tick(&mut builder, &world, &profile, 2700),
            upgrade("STORAGE_MODULE")
        );
        world
            .skylab
            .modules
            .get_mut("STORAGE_MODULE")
            .unwrap()
            .state = "UPGRADE".into();
        // The refinery refused: not again until the next check.
        world.skylab.receipt = Some(SkylabReceipt {
            subaction: "upgrade".into(),
            construction: "PROMETID_REFINERY".into(),
            ok: false,
            at: 4000,
            ..SkylabReceipt::default()
        });
        assert!(tick(&mut builder, &world, &profile, 4700).is_empty());
        // Another refused after it: neither asked again (the receipt is only the last).
        world.skylab.receipt = Some(SkylabReceipt {
            subaction: "upgrade".into(),
            construction: "STORAGE_MODULE".into(),
            ok: false,
            at: 5000,
            ..SkylabReceipt::default()
        });
        (world
            .skylab
            .modules
            .get_mut("STORAGE_MODULE")
            .unwrap()
            .state) = "ACTIVE".into();
        assert!(tick(&mut builder, &world, &profile, 5100).is_empty());
        assert!(tick(&mut builder, &world, &profile, 8000).is_empty());
        // The next check: the refinery again.
        let next = 30 * 60_000;
        assert_eq!(tick(&mut builder, &world, &profile, next), looked_at());
        (world
            .skylab
            .modules
            .get_mut("STORAGE_MODULE")
            .unwrap()
            .state) = "UPGRADE".into();
        assert_eq!(
            tick(&mut builder, &world, &profile, next + 700),
            upgrade("PROMETID_REFINERY")
        );
        // The base at 20: any level goes.
        world
            .skylab
            .modules
            .insert("BASE_MODULE".into(), module(20, "ACTIVE"));
        world
            .skylab
            .modules
            .insert("PROMETID_REFINERY".into(), module(3, "UPGRADE"));
        assert_eq!(
            tick(&mut builder, &world, &profile, next + 3000),
            upgrade("SOLAR_MODULE")
        );
    }

    #[test]
    fn an_upgrade_short_of_an_ore_isnt_asked_for() {
        use SkylabModule::*;
        let profile = profile(&[BaseModule, StorageModule], false);
        let mut world = World::default();
        let modules = &mut world.skylab.modules;
        modules.insert("BASE_MODULE".into(), module(2, "ACTIVE"));
        modules.insert("STORAGE_MODULE".into(), module(1, "ACTIVE"));
        let cost = |ore| SkylabDetails {
            upgrade_credits: 10_000,
            upgrade_prometium: ore,
            upgrade_endurium: ore,
            upgrade_terbium: ore,
            ..SkylabDetails::default()
        };
        world
            .skylab
            .details
            .insert("BASE_MODULE".into(), cost(2338));
        world
            .skylab
            .details
            .insert("STORAGE_MODULE".into(), cost(566));
        let ore = |name: &str, stored| SkylabOre {
            name: name.into(),
            stored,
            capacity: 105_600,
        };
        world.skylab.ores = vec![
            ore("Prometium", 105_600),
            ore("Endurium", 1000),
            ore("Terbium", 105_600),
        ];
        let mut builder = SkylabBuilder::default();
        tick(&mut builder, &world, &profile, 0);
        let asked = |orders: Vec<SkylabOrder>| {
            orders.into_iter().find_map(|o| match o {
                SkylabOrder::Upgrade(c) => Some(c),
                _ => None,
            })
        };
        // The base needs 2,338 Endurium and there's 1,000: the storage, which needs 566.
        assert_eq!(
            asked(tick(&mut builder, &world, &profile, 700)),
            Some("STORAGE_MODULE")
        );
        assert_eq!(
            short_for(&world, BaseModule).as_deref(),
            Some("needs 2,338 Endurium, has 1,000")
        );
        assert_eq!(asked(tick(&mut builder, &world, &profile, 2700)), None);
    }

    #[test]
    fn an_upgrade_the_skylab_ignores_isnt_asked_again_until_the_next_check() {
        use SkylabModule::*;
        let profile = profile(&[BaseModule, StorageModule], false);
        let mut world = World::default();
        let modules = &mut world.skylab.modules;
        modules.insert("BASE_MODULE".into(), module(1, "ACTIVE"));
        modules.insert("STORAGE_MODULE".into(), module(0, "ACTIVE"));
        let mut builder = SkylabBuilder::default();
        tick(&mut builder, &world, &profile, 0);
        let asked = |orders: Vec<SkylabOrder>| {
            orders.into_iter().find_map(|o| match o {
                SkylabOrder::Upgrade(c) => Some(c),
                _ => None,
            })
        };
        assert_eq!(
            asked(tick(&mut builder, &world, &profile, 700)),
            Some("BASE_MODULE")
        );
        // Still available at level 1 two seconds on, no receipt: the storage instead, not the
        // base again.
        assert_eq!(
            asked(tick(&mut builder, &world, &profile, 2700)),
            Some("STORAGE_MODULE")
        );
        assert_eq!(asked(tick(&mut builder, &world, &profile, 4700)), None);
    }

    #[test]
    fn buys_collector_robots_at_the_price_that_isnt_uridium_until_one_doesnt_register() {
        let profile = profile(&[], true);
        let mut world = World::default();
        world
            .skylab
            .modules
            .insert("PROMETIUM_COLLECTOR".into(), module(5, "ACTIVE"));
        let robots = |active, prices: [Option<(String, i32)>; 2]| SkylabDetails {
            robots_active: active,
            robots_stored: 1,
            robots_max: 15,
            prices,
            ..SkylabDetails::default()
        };
        let both = [
            Some(("uridium".into(), 100)),
            Some(("credits".into(), 50_000)),
        ];
        world
            .skylab
            .details
            .insert("PROMETIUM_COLLECTOR".into(), robots(9, both.clone()));
        world.skylab.details.insert(
            "ENDURIUM_COLLECTOR".into(),
            robots(5, [Some(("URIDIUM".into(), 1)), None]),
        );
        let mut builder = SkylabBuilder::default();
        tick(&mut builder, &world, &profile, 0);
        let buy = vec![SkylabOrder::BuyRobot {
            construction: "PROMETIUM_COLLECTOR",
            tier: 2,
        }];
        assert_eq!(tick(&mut builder, &world, &profile, 700), buy);
        assert!(tick(&mut builder, &world, &profile, 1000).is_empty());
        // It registered: another, up to 12 (11 active and 1 stored).
        world
            .skylab
            .details
            .insert("PROMETIUM_COLLECTOR".into(), robots(10, both.clone()));
        assert_eq!(tick(&mut builder, &world, &profile, 1100), buy);
        // That one didn't: the collector is left; the endurium collector has only uridium.
        assert!(tick(&mut builder, &world, &profile, 1500).is_empty());
        assert!(builder.blocked.contains(&SkylabModule::PrometiumCollector));
        assert!(builder.blocked.contains(&SkylabModule::EnduriumCollector));
        // Full: nothing to buy after the next check.
        world
            .skylab
            .details
            .insert("PROMETIUM_COLLECTOR".into(), robots(11, both));
        tick(&mut builder, &world, &profile, 31 * 60_000);
        assert!(tick(&mut builder, &world, &profile, 32 * 60_000).is_empty());
    }

    fn transport_settings() -> SkylabSettings {
        SkylabSettings {
            keep_in_cargo: 1000,
            per_send: 300,
            min_send: 50,
            ..SkylabSettings::default()
        }
    }

    #[test]
    fn a_transport_is_capped_by_the_room_the_stock_and_the_target() {
        let s = transport_settings();
        let sent = |have, stock, free| amount(&s, have, stock, free).sent;
        // Per send.
        assert_eq!(sent(0, 5000, 4000), 300);
        // The room in the cargo now.
        assert_eq!(sent(0, 5000, 120), 120);
        // What the Skylab has.
        assert_eq!(sent(0, 80, 4000), 80);
        // What reaches Keep in cargo.
        assert_eq!(sent(900, 5000, 4000), 100);
        // Under Min send, full, none stored or enough aboard: none, and why.
        assert_eq!(amount(&s, 980, 5000, 4000).why, "20 under the 50 min");
        assert_eq!(amount(&s, 0, 5000, 30).why, "30 under the 50 min");
        assert_eq!(amount(&s, 0, 5000, 0).why, "cargo full");
        assert_eq!(amount(&s, 0, 0, 4000).why, "none in the Skylab");
        assert_eq!(amount(&s, 1200, 5000, 4000).why, "1,200 in the cargo");
    }

    /// The hero with `used` of a 4,000 cargo, `promerium` and `seprom` aboard, the Skylab
    /// storing 5,000 of each and its transport module idle.
    fn transport_world(used: i32, promerium: i64, seprom: i64) -> World {
        let mut world =
            crate::game::testing::with_hero(orbiter_protocol::ShipInitializationCommand {
                cargoSpace: 4000 - used,
                cargoSpaceMax: 4000,
                ..Default::default()
            });
        world.ores_known = true;
        world.ores.insert(PROMERIUM, promerium);
        world.ores.insert(SEPROM, seprom);
        let ore = |name: &str| crate::game::world::SkylabOre {
            name: name.into(),
            stored: 5000,
            capacity: 10_000,
        };
        world.skylab.ores = vec![ore("Promerium"), ore("Seprom")];
        world
            .skylab
            .modules
            .insert("TRANSPORT_MODULE".into(), module(1, "ACTIVE"));
        world
    }

    fn transports(
        builder: &mut SkylabBuilder,
        world: &World,
        profile: &Profile,
        now: Ms,
    ) -> Vec<(i32, i32)> {
        let mut orders = Orders::default();
        builder.tick(world, profile, now, &mut orders);
        (orders.skylab.iter())
            .filter_map(|o| match o {
                SkylabOrder::Transport { promerium, seprom } => Some((*promerium, *seprom)),
                _ => None,
            })
            .collect()
    }

    /// A transport receipt with these keys in `errorId`, as the game sends its texts.
    fn transport_receipt(world: &mut World, keys: &[&str], at: Ms) {
        world.skylab.transport_receipt = Some(SkylabReceipt {
            subaction: "startTransport".into(),
            construction: TRANSPORT_MODULE.into(),
            errors: keys.iter().map(|k| (*k).to_owned()).collect(),
            at,
            ..SkylabReceipt::default()
        });
    }

    fn transport_profile() -> Profile {
        let mut profile = profile(&[], false);
        let s = &mut profile.tasks.skylab;
        (s.transport_promerium, s.transport_seprom) = (true, true);
        (s.keep_in_cargo, s.per_send, s.min_send) = (1000, 300, 50);
        profile
    }

    #[test]
    fn sends_promerium_and_seprom_one_transport_at_a_time_each_check() {
        let profile = transport_profile();
        // 3,780 of 4,000 used, 100 kept free: 120 of room, all Promerium; Seprom then has none.
        let mut world = transport_world(3780, 0, 0);
        let mut builder = SkylabBuilder::default();
        assert!(transports(&mut builder, &world, &profile, 0).is_empty());
        assert_eq!(
            transports(&mut builder, &world, &profile, 700),
            vec![(120, 0)]
        );
        // Once a check: nothing more before the next.
        assert!(transports(&mut builder, &world, &profile, 1500).is_empty());
        // The next check, the room there but the transport not in: nothing.
        world.hero.as_mut().unwrap().cargo = 1000;
        let check = 10 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert!(transports(&mut builder, &world, &profile, check + 700).is_empty());
        // In (the cargo holds more Promerium): the next check sends both, Per send each.
        world.ores.insert(PROMERIUM, 120);
        let check = 40 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert_eq!(
            transports(&mut builder, &world, &profile, check + 700),
            vec![(300, 300)]
        );
        // Refused: tried again at the next check; full: nothing.
        transport_receipt(
            &mut world,
            &["skylab_message_transport_notEnoughSpaceInShipStorage"],
            check + 900,
        );
        transports(&mut builder, &world, &profile, check + 1000);
        assert_eq!(builder.transport, None);
        world.hero.as_mut().unwrap().cargo = 3990;
        let check = 70 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert!(transports(&mut builder, &world, &profile, check + 700).is_empty());
        // Room again, but the Skylab says one runs already: waited for.
        world.hero.as_mut().unwrap().cargo = 0;
        let check = 100 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert_eq!(
            transports(&mut builder, &world, &profile, check + 700),
            vec![(300, 300)]
        );
        transport_receipt(&mut world, &[ALREADY_ACTIVE], check + 900);
        transports(&mut builder, &world, &profile, check + 1000);
        assert!(builder.transport.is_some());
        let check = check + 30 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert!(transports(&mut builder, &world, &profile, check + 700).is_empty());
        // The transport module busy: nothing.
        builder.transport = None;
        world
            .skylab
            .modules
            .insert(TRANSPORT_MODULE.into(), module(1, "TRANSPORT"));
        let check = check + 30 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert!(transports(&mut builder, &world, &profile, check + 700).is_empty());
        // Neither ticked: never.
        let off = self::profile(&[], false);
        let mut builder = SkylabBuilder::default();
        let world = transport_world(0, 0, 0);
        transports(&mut builder, &world, &off, 0);
        assert!(transports(&mut builder, &world, &off, 700).is_empty());
        assert!(transported(&off).is_empty());
        assert_eq!(transported(&profile), vec![PROMERIUM, SEPROM]);
    }

    #[test]
    fn refused_for_the_room_the_next_sends_half_until_one_starts() {
        let mut profile = transport_profile();
        profile.tasks.skylab.per_send = 1000;
        // 3,100 used: 900 free, 100 kept free, 800 sent (Promerium only).
        profile.tasks.skylab.transport_seprom = false;
        let mut world = transport_world(3100, 0, 0);
        let mut builder = SkylabBuilder::default();
        let send = |world: &World, builder: &mut SkylabBuilder, check: Ms| {
            transports(builder, world, &profile, check);
            transports(builder, world, &profile, check + 700)
        };
        assert_eq!(send(&world, &mut builder, 0), vec![(800, 0)]);
        transport_receipt(&mut world, &[NO_ROOM], 900);
        transports(&mut builder, &world, &profile, 1000);
        // The cargo as full as then: none.
        assert!(send(&world, &mut builder, 40 * 60_000).is_empty());
        // A little less: half the room (901 less 100 kept free).
        world.hero.as_mut().unwrap().cargo = 3099;
        assert_eq!(send(&world, &mut builder, 80 * 60_000), vec![(400, 0)]);
        transport_receipt(&mut world, &[NO_ROOM], 80 * 60_000 + 900);
        transports(&mut builder, &world, &profile, 80 * 60_000 + 1000);
        world.hero.as_mut().unwrap().cargo = 3098;
        assert_eq!(send(&world, &mut builder, 120 * 60_000), vec![(200, 0)]);
        // Started: the whole room again next time.
        transport_receipt(
            &mut world,
            &["skylab_history_transfer_ship_started"],
            120 * 60_000 + 900,
        );
        transports(&mut builder, &world, &profile, 120 * 60_000 + 1000);
        builder.transport = None;
        assert_eq!(send(&world, &mut builder, 160 * 60_000), vec![(802, 0)]);
        // Another refusal leaves the room as it was, and doesn't wait.
        transport_receipt(
            &mut world,
            &["skylab_message_transport_isNotActive"],
            160 * 60_000 + 900,
        );
        transports(&mut builder, &world, &profile, 160 * 60_000 + 1000);
        assert_eq!(send(&world, &mut builder, 200 * 60_000), vec![(802, 0)]);
    }

    #[test]
    fn a_transport_takes_7_2_s_an_ore_and_half_with_premium() {
        assert_eq!(transport_time(500, false), 60 * 60_000);
        assert_eq!(transport_time(500, true), 30 * 60_000);
        assert_eq!(transport_time(200, false), 1_440_000);
        assert_eq!(transport_time(-5, false), 0);
        // Waited for that long and the margin: 600 ores, 72 min, then 5 more.
        let profile = transport_profile();
        let world = transport_world(0, 0, 0);
        let mut builder = SkylabBuilder::default();
        transports(&mut builder, &world, &profile, 0);
        assert_eq!(
            transports(&mut builder, &world, &profile, 700),
            vec![(300, 300)]
        );
        let until = 700 + 72 * 60_000 + TRANSPORT_MARGIN;
        assert_eq!(builder.transport.map(|t| t.until), Some(until));
        let check = 60 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert!(transports(&mut builder, &world, &profile, check + 700).is_empty());
        // Past it, never seen in: sent again.
        let check = 90 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert_eq!(
            transports(&mut builder, &world, &profile, check + 700),
            vec![(300, 300)]
        );
    }

    #[test]
    fn a_transport_started_is_waited_for_until_the_skylab_says_it_landed() {
        let profile = transport_profile();
        let mut world = transport_world(0, 0, 0);
        let mut builder = SkylabBuilder::default();
        transports(&mut builder, &world, &profile, 0);
        assert_eq!(transports(&mut builder, &world, &profile, 700).len(), 1);
        // Started (52): under way.
        transport_receipt(&mut world, &["skylab_history_transfer_ship_started"], 900);
        transports(&mut builder, &world, &profile, 1000);
        assert!(builder.transport.is_some_and(|t| t.started));
        // An answer that says nothing: still waited for.
        transport_receipt(&mut world, &[], 1100);
        transports(&mut builder, &world, &profile, 1200);
        assert!(builder.transport.is_some());
        // Landed (53, sent unasked when it's in): over, the next check sends again.
        transport_receipt(
            &mut world,
            &["skylab_history_transfer_ship_finished"],
            70 * 60_000,
        );
        transports(&mut builder, &world, &profile, 70 * 60_000 + 100);
        assert_eq!(builder.transport, None);
        // A receipt from before it was sent isn't for it.
        let check = 110 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert_eq!(
            transports(&mut builder, &world, &profile, check + 700).len(),
            1
        );
        transports(&mut builder, &world, &profile, check + 800);
        assert!(builder.transport.is_some());
    }

    #[test]
    fn the_receipt_says_started_landed_refused_or_neither_by_its_keys() {
        use crate::game::world::TransportAnswer as A;
        let receipt = |errors: &[&str], successes: &[&str], ok| SkylabReceipt {
            subaction: "startTransport".into(),
            errors: errors.iter().map(|k| (*k).to_owned()).collect(),
            successes: successes.iter().map(|k| (*k).to_owned()).collect(),
            ok,
            ..SkylabReceipt::default()
        };
        let started = "skylab_history_transfer_ship_started";
        let finished = "skylab_history_transfer_ship_finished";
        assert_eq!(receipt(&[started], &[], false).transport(), A::Started);
        assert_eq!(receipt(&[], &[started], false).transport(), A::Started);
        assert_eq!(receipt(&[], &[], true).transport(), A::Started);
        assert_eq!(receipt(&[finished], &[], false).transport(), A::Arrived);
        assert_eq!(
            receipt(&["skylab_message_transport_isNotActive"], &[], false).transport(),
            A::Refused("skylab_message_transport_isNotActive".into())
        );
        assert_eq!(receipt(&[], &[], false).transport(), A::Unclear);
    }

    #[test]
    fn no_transport_from_palladiums_sell_ship_or_a_third_ship() {
        let mut profile = transport_profile();
        let mut world = transport_world(0, 0, 0);
        // Not Palladium, or Palladium with one ship: sent.
        assert_eq!(no_transport(&world, &profile, 0), None);
        profile.module = ModuleKind::Palladium;
        assert_eq!(no_transport(&world, &profile, 0), None);
        // Hangar mode: only from the collect ship.
        (
            profile.palladium.sell_hangars,
            profile.palladium.collect_hangars,
        ) = (vec![1], vec![2]);
        world.hangars = vec![(1, String::new()), (2, String::new()), (3, String::new())];
        assert_eq!(
            no_transport(&world, &profile, 0),
            Some("Palladium's ship not known yet")
        );
        world.hangar = Some(2);
        assert_eq!(no_transport(&world, &profile, 0), None);
        world.hangar = Some(3);
        assert!(no_transport(&world, &profile, 0).is_some());
        world.hangar = Some(1);
        assert_eq!(
            no_transport(&world, &profile, 0),
            Some("on Palladium's sell ship, the collect ship sends it")
        );
        let mut builder = SkylabBuilder::default();
        transports(&mut builder, &world, &profile, 0);
        assert!(transports(&mut builder, &world, &profile, 700).is_empty());
        // Nor from the Skylab window: the order is dropped when sent.
        let mut orders = Orders::default();
        orders.skylab.push(SkylabOrder::Transport {
            promerium: 10,
            seprom: 0,
        });
        assert!(crate::game::bot::send(orders, &mut world, &profile, 1000).is_empty());
        assert_eq!(world.skylab.transport_held, Some(1000));
        assert_eq!(world.skylab.transport_asked, None);
    }

    #[test]
    fn a_transport_is_sent_as_the_games_send_button() {
        let mut world = World::default();
        let mut orders = Orders::default();
        orders.skylab.push(SkylabOrder::Transport {
            promerium: 200,
            seprom: 30,
        });
        let sent = crate::game::bot::send(orders, &mut world, &Profile::default(), 5000);
        assert_eq!(
            sent,
            vec![
                orbiter_protocol::Message::SkylabViewModuleRequest(
                    orbiter_protocol::SkylabViewModuleRequest {
                        moduleName: TRANSPORT_MODULE.into(),
                    }
                ),
                orbiter_protocol::Message::SkylabActionRequest(
                    orbiter_protocol::SkylabActionRequest {
                        construction: TRANSPORT_MODULE.into(),
                        subaction: "startTransport".into(),
                        transportMode: String::new(),
                        countPromerium: 200,
                        countSeprom: 30,
                        ..Default::default()
                    }
                ),
            ]
        );
        assert_eq!(world.skylab.transport_asked, Some(5000));
    }

    #[test]
    fn views_show_level_status_time_left_and_robots() {
        let mut world = World::default();
        world
            .skylab
            .modules
            .insert("TERBIUM_COLLECTOR".into(), module(7, "UPGRADE"));
        world
            .skylab
            .modules
            .insert("SEPROM_REFINERY".into(), module(20, "ACTIVE"));
        world.skylab.details.insert(
            "TERBIUM_COLLECTOR".into(),
            SkylabDetails {
                upgrade_left_s: 100,
                at: 1000,
                robots_active: 4,
                robots_max: 14,
                ..SkylabDetails::default()
            },
        );
        let views = views(&world, 11_000);
        assert_eq!(views.len(), 2);
        assert_eq!(views[0].module, SkylabModule::TerbiumCollector);
        assert_eq!(
            (
                views[0].status.as_str(),
                views[0].upgrade_left_s,
                views[0].robots
            ),
            ("Upgrading", Some(90), Some((4, 12)))
        );
        assert_eq!(
            (views[1].status.as_str(), views[1].robots),
            ("Max level", None)
        );
    }

    #[test]
    fn the_world_reads_the_skylab_messages() {
        use orbiter_protocol::{
            Message, SkylabMainViewCommand, SkylabMainViewModuleCommand,
            SkylabModuleProductivityCommand, SkylabModuleUpgradeCommand, SkylabRobotPriceCommand,
            SkylabUnifiedReceiptCommand, SkylabViewModuleBackCommand,
        };
        let mut world = World::default();
        world.apply(
            &Message::SkylabMainViewCommand(SkylabMainViewCommand {
                listModule: vec![Some(Box::new(SkylabMainViewModuleCommand {
                    moduleType: "BASE_MODULE".into(),
                    level: 4,
                    maxLevel: 20,
                    state: "UPGRADE".into(),
                    ..Default::default()
                }))],
                ..Default::default()
            }),
            0,
        );
        assert_eq!(world.skylab.modules["BASE_MODULE"], module(4, "UPGRADE"));
        let price = |kind: &str| {
            Some(Box::new(SkylabRobotPriceCommand {
                priceType: kind.into(),
                value: 5,
            }))
        };
        world.apply(
            &Message::SkylabViewModuleBackCommand(SkylabViewModuleBackCommand {
                moduleName: "ENDURIUM_COLLECTOR".into(),
                upgrade: Some(Box::new(SkylabModuleUpgradeCommand {
                    timeLeft: 60,
                    ..Default::default()
                })),
                productivity: Some(Box::new(SkylabModuleProductivityCommand {
                    active: 2,
                    inStorage: 1,
                    maxActive: 8,
                    type1Price: price("credits"),
                    ..Default::default()
                })),
                ..Default::default()
            }),
            100,
        );
        let details = &world.skylab.details["ENDURIUM_COLLECTOR"];
        assert_eq!(
            (
                details.upgrade_left_s,
                details.at,
                details.robots_active,
                details.robots_max
            ),
            (60, 100, 2, 8)
        );
        assert_eq!(details.prices, [Some(("credits".into(), 5)), None]);
        // A purchase's answer goes to the module it was for.
        let productivity =
            Message::SkylabModuleProductivityCommand(SkylabModuleProductivityCommand {
                active: 3,
                maxActive: 8,
                ..Default::default()
            });
        world.apply(&productivity, 200);
        assert_eq!(world.skylab.details["ENDURIUM_COLLECTOR"].robots_active, 2);
        world.skylab.robot_bought_for = Some("ENDURIUM_COLLECTOR".into());
        world.apply(&productivity, 200);
        assert_eq!(world.skylab.details["ENDURIUM_COLLECTOR"].robots_active, 3);
        world.apply(
            &Message::SkylabUnifiedReceiptCommand(SkylabUnifiedReceiptCommand {
                subaction: "upgrade".into(),
                construction: "BASE_MODULE".into(),
                resultId: 1,
                ..Default::default()
            }),
            300,
        );
        let receipt = world.skylab.receipt.as_ref().unwrap();
        assert!(receipt.ok && receipt.at == 300 && receipt.construction == "BASE_MODULE");
    }
}
