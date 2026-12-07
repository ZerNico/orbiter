//! Skylab Builder: every Check every
//! minutes (5 s while the Skylab hasn't answered) it asks for the Skylab's main view and looks at
//! each module, then, 700 ms on, acts one step at a time: with Buy collector robots a robot for
//! each collector short of its most (at most 12), at the price that isn't uridium, 400 ms apart;
//! then the upgrades ticked, the Base module first and the others below its level (any level once
//! it's at 20, or before it's known), 2 s apart. An upgrade the Skylab refused isn't asked again
//! until the next check; a collector whose robot didn't register is left until the next check.
//!
//! Upgrades are paid in credits and the Skylab's own ores, robots in credits; never uridium.
//!
//! With Promerium or Seprom ticked, each check (before the robots and upgrades) sends each to
//! the ship while the cargo holds less than Keep in cargo: Per send at most, no more than the
//! Skylab stores, the cargo has room for right then (one unit takes one) or the cargo needs to
//! reach Keep in cargo; under Min send, none. One transport at a time: the next once the one
//! sent is in (the cargo holds more of an ore sent), the Skylab refused it, or after an hour
//! (the Skylab then says if one still runs). Sent in the transport mode the game's own button
//! sends (none named), never a paid one.

use std::collections::{BTreeMap, BTreeSet};

use crate::api::{Profile, SkylabModule, SkylabModuleView, SkylabSettings};
use crate::game::bot::Orders;
use crate::game::fmt::thousands;
use crate::game::requests;
use crate::game::said::Said;
use crate::game::world::{Ms, SkylabModuleState, World, due, mins, secs_left};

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
/// A transport not seen in after this long is no longer waited for.
const TRANSPORT_GIVE_UP: Ms = 60 * 60_000;
/// The Skylab's answer when one runs already.
const ALREADY_ACTIVE: &str = "skylab_message_transport_alreadyActive";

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
    /// The robots a collector should have once the last one bought registered.
    expected: BTreeMap<SkylabModule, i32>,
    /// The transport under way, as far as known.
    transport: Option<Transport>,
    /// A transport looked at on this check.
    transport_checked: bool,
    /// Why no transport went, said once.
    said: Said,
}

/// A transport sent (or the Skylab's word that one runs): when, how much of each, and the
/// cargo's Promerium and Seprom then.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Transport {
    at: Ms,
    promerium: i64,
    seprom: i64,
    cargo: (i64, i64),
}

impl SkylabBuilder {
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let settings = &profile.tasks.skylab;
        if !settings.enabled {
            return;
        }
        let interval = interval(world, profile);
        if due(self.checked_at, interval, now) {
            self.checked_at = Some(now);
            self.blocked.clear();
            self.expected.clear();
            self.refused.clear();
            self.asked.clear();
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
        self.transport_answer(world);
        if now < self.actions_at {
            return;
        }
        if !self.transport_checked && !world.skylab.modules.is_empty() {
            self.transport_checked = true;
            self.transport(world, settings, now, orders);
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

    /// The Skylab's answer to the transport sent: refused, it's off (none runs while it says
    /// one does already).
    fn transport_answer(&mut self, world: &World) {
        let (Some(t), Some(r)) = (&mut self.transport, &world.skylab.receipt) else {
            return;
        };
        if r.subaction != "startTransport" || r.at < t.at || r.ok {
            return;
        }
        let error = r.error.as_deref().unwrap_or("no reason given");
        if error == ALREADY_ACTIVE {
            if t.promerium + t.seprom > 0 {
                tracing::info!("skylab: a transport runs already, waiting for it");
                (t.promerium, t.seprom) = (0, 0);
            }
            return;
        }
        tracing::warn!("skylab: transport refused ({error})");
        self.transport = None;
    }

    /// Sends Promerium and Seprom to the ship as set, if none is under way.
    fn transport(
        &mut self,
        world: &World,
        settings: &SkylabSettings,
        now: Ms,
        orders: &mut Orders,
    ) {
        if !settings.transport_promerium && !settings.transport_seprom {
            return;
        }
        let cargo = |ore| world.ores.get(&ore).copied().unwrap_or(0);
        let held = (cargo(PROMERIUM), cargo(SEPROM));
        if let Some(t) = self.transport {
            if held.0 > t.cargo.0 || held.1 > t.cargo.1 {
                tracing::info!("skylab: transport in after {} min", (now - t.at) / 60_000);
                self.transport = None;
            } else if now >= t.at + TRANSPORT_GIVE_UP {
                self.transport = None;
            } else {
                self.say("waiting for the transport under way");
                return;
            }
        }
        if let Some(m) = world.skylab.modules.get("TRANSPORT_MODULE")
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
        let (used, max) = (i64::from(hero.cargo), i64::from(hero.cargo_max));
        let mut free = (max - used).max(0);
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
        tracing::info!(
            "skylab: sending {what} to the ship (cargo {}/{})",
            thousands(used),
            thousands(max)
        );
        self.said.forget();
        let count = |n: i64| i32::try_from(n).unwrap_or(0);
        (orders.requests).push(requests::skylab(
            "",
            "startTransport",
            count(promerium),
            count(seprom),
        ));
        orders.skylab.push(SkylabOrder::Refresh);
        self.transport = Some(Transport {
            at: now,
            promerium,
            seprom,
            cargo: held,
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
    use crate::game::world::{SkylabDetails, SkylabReceipt};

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
            error: None,
            at: 4000,
        });
        assert!(tick(&mut builder, &world, &profile, 4700).is_empty());
        // Another refused after it: neither asked again (the receipt is only the last).
        world.skylab.receipt = Some(SkylabReceipt {
            subaction: "upgrade".into(),
            construction: "STORAGE_MODULE".into(),
            ok: false,
            error: None,
            at: 5000,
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
        (orders.requests.iter())
            .filter_map(|m| match m {
                orbiter_protocol::Message::SkylabActionRequest(r)
                    if r.subaction == "startTransport" =>
                {
                    // No transport mode named: the game's own (free) one.
                    assert_eq!(r.transportMode, "");
                    Some((r.countPromerium, r.countSeprom))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn sends_promerium_and_seprom_one_transport_at_a_time_each_check() {
        let mut profile = profile(&[], false);
        let s = &mut profile.tasks.skylab;
        (s.transport_promerium, s.transport_seprom) = (true, true);
        (s.keep_in_cargo, s.per_send, s.min_send) = (1000, 300, 50);
        // 3,880 of 4,000 used: 120 of room, all Promerium; Seprom then has none.
        let mut world = transport_world(3880, 0, 0);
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
        let check = 30 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert!(transports(&mut builder, &world, &profile, check + 700).is_empty());
        // In (the cargo holds more Promerium): the next check sends both, Per send each.
        world.ores.insert(PROMERIUM, 120);
        let check = 60 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert_eq!(
            transports(&mut builder, &world, &profile, check + 700),
            vec![(300, 300)]
        );
        // Refused: tried again at the next check; full: nothing.
        world.skylab.receipt = Some(SkylabReceipt {
            subaction: "startTransport".into(),
            error: Some("skylab_message_transport_notEnoughSpaceInShipStorage".into()),
            at: check + 900,
            ..SkylabReceipt::default()
        });
        transports(&mut builder, &world, &profile, check + 1000);
        assert_eq!(builder.transport, None);
        world.hero.as_mut().unwrap().cargo = 3990;
        let check = 90 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert!(transports(&mut builder, &world, &profile, check + 700).is_empty());
        // Room again, but the Skylab says one runs already: waited for.
        world.hero.as_mut().unwrap().cargo = 0;
        let check = 120 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert_eq!(
            transports(&mut builder, &world, &profile, check + 700),
            vec![(300, 300)]
        );
        world.skylab.receipt = Some(SkylabReceipt {
            subaction: "startTransport".into(),
            error: Some(ALREADY_ACTIVE.into()),
            at: check + 900,
            ..SkylabReceipt::default()
        });
        let check = 150 * 60_000;
        transports(&mut builder, &world, &profile, check);
        assert!(transports(&mut builder, &world, &profile, check + 700).is_empty());
        // The transport module busy: nothing.
        builder.transport = None;
        world
            .skylab
            .modules
            .insert("TRANSPORT_MODULE".into(), module(1, "TRANSPORT"));
        let check = 180 * 60_000;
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
