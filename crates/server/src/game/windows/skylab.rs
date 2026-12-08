//! The Skylab page.

use super::parts::{age, cards, chip, loading, menu, number, plain, primary, table};
use crate::api::{Cell, Fill, Item, Kpi, Line, Section, SkylabAction, Tone, WindowPage};
use crate::api::{Look, PageState};
use crate::game::bot::Orders;
use crate::game::fmt::{ago, capital, left, thousands};
use crate::game::requests;
use crate::game::tasks::skylab::{SkylabOrder, stored};
use crate::game::world::{Ms, SkylabModuleState, World, secs_left};

/// How long the Skylab window waits on an answer before saying none came.
const SKYLAB_WAIT: Ms = 10_000;

/// An ask at `asked` that `answered` hasn't answered: waiting until [`SKYLAB_WAIT`] is up
/// (`Some(true)`), then no reply (`Some(false)`).
fn unanswered(asked: Option<Ms>, answered: Option<Ms>, now: Ms) -> Option<bool> {
    let asked = asked?;
    if answered.is_some_and(|at| at >= asked) {
        return None;
    }
    Some(now < asked + SKYLAB_WAIT)
}

/// A module's name by its wire name (`BASE_MODULE`), else the wire name.
fn skylab_name(wire: &str) -> String {
    (crate::api::SkylabModule::ALL.iter())
        .find(|m| m.construction() == wire)
        .map_or_else(|| wire.to_owned(), |m| m.name().to_owned())
}

/// The Skylab page: a card per module (level, upgrade, robots, state;
/// Details opens what the game said of it), the Skylab's ores and their transport. Each ask
/// says it's waiting, then that no reply came in 10 s.
pub(super) fn skylab(page: &mut WindowPage, world: &World, now: Ms) {
    use crate::api::SkylabModule as M;
    let sky = &world.skylab;
    let main = unanswered(sky.main_asked, sky.main_at, now);
    match (main, sky.main_at) {
        (Some(false), None) => {
            page.state = PageState::Failed {
                text: "No answer from the game".into(),
            };
        }
        (_, None) => page.state = loading("Reading the Skylab…", 3, Look::Cards),
        _ => {}
    }
    if let Some(at) = sky.main_at {
        page.age = age("main view", at, now);
    }
    if sky.main_at.is_none() {
        return;
    }
    let known = || {
        M::ALL
            .iter()
            .filter_map(|m| sky.modules.get(m.construction()))
    };
    let upgrading = known().filter(|m| m.upgrading()).count();
    page.kpis
        .push(Kpi::new("Upgrading", upgrading.to_string()).sub(format!("of {}", known().count())));
    let next = (M::ALL.iter())
        .filter(|m| {
            sky.modules
                .get(m.construction())
                .is_some_and(SkylabModuleState::upgrading)
        })
        .filter_map(|m| {
            let d = sky.details.get(m.construction())?;
            (d.upgrade_left_s > 0).then(|| (secs_left(d.upgrade_left_s, d.at, now), m.name()))
        })
        .min_by_key(|(s, _)| *s);
    if let Some((s, module)) = next {
        page.kpis.push(Kpi::new("Next done", left(s)).sub(module));
    }
    // The upgrade asked, until its receipt; else the last receipt that was for an action (a
    // refresh's has none).
    let receipt = sky.receipt.as_ref();
    let asked = sky.upgrade_asked.as_ref().and_then(|(wire, at)| {
        let answered = receipt.filter(|r| r.subaction == "upgrade").map(|r| r.at);
        unanswered(Some(*at), answered, now).map(|waiting| {
            let how = if waiting { "waiting…" } else { "no answer" };
            (format!("upgrade {}: {how}", skylab_name(wire)), !waiting)
        })
    });
    let done = (receipt.filter(|r| !r.subaction.is_empty() && r.subaction != "startTransport"))
        .map(|r| {
            let what = if r.construction.is_empty() {
                r.subaction.clone()
            } else {
                format!("{} {}", r.subaction, skylab_name(&r.construction))
            };
            let ok = if r.ok { "ok" } else { "refused" };
            (format!("{what}: {ok}, {}", ago(r.at, now)), !r.ok)
        });
    // A transport sent or held back since the last upgrade asked: how it went.
    let upgrade_at = sky.upgrade_asked.as_ref().map(|(_, at)| *at);
    let transport = transport_line(sky, now).filter(|(_, _, at)| upgrade_at < Some(*at));
    let shown = match transport {
        Some((text, bad, _)) => Some((text, bad)),
        None => asked.or(done),
    };
    if let Some((text, bad)) = shown {
        if bad {
            page.notice = Some(capital(&text));
        }
        page.kpis.push(Kpi {
            wide: true,
            ..Kpi::new("Last receipt", text).tone(if bad { Tone::Bad } else { Tone::None })
        });
    }
    let card = |m: &M| {
        let wire = m.construction();
        let key = serde_json::to_value(m)
            .ok()
            .and_then(|v| v.as_str().map(str::to_owned))
            .unwrap_or_default();
        let state = sky.modules.get(wire);
        let details = sky.details.get(wire);
        let asking = unanswered(
            sky.views_asked.get(wire).copied(),
            details.map(|d| d.at),
            now,
        ) == Some(true);
        let mut it = Item::new(&key, m.name());
        it.big = state.map(|s| s.level.to_string());
        let mut sub = Vec::new();
        if let Some(d) = details.filter(|_| m.collector()) {
            sub.push(format!("Robots {} / {}", d.robots_active, d.robots_max));
        }
        if let Some(d) = details.filter(|d| d.production > 0) {
            sub.push(format!("{}/h", thousands(d.production.into())));
        }
        if let Some(s) = state.filter(|s| !s.upgrading() && !s.active() && !s.state.is_empty()) {
            sub.push(capital(&s.state.to_lowercase()));
        }
        it.subtitle = (!sub.is_empty()).then(|| sub.join(" · "));
        match state {
            None => it.faded = true,
            Some(s) if s.upgrading() => {
                it.tone = Tone::Run;
                let mut line = Line {
                    label: format!("Upgrading → {}", s.level + 1),
                    ..Line::default()
                };
                match details.filter(|d| d.upgrade_left_s > 0) {
                    Some(d) => {
                        let s_left = secs_left(d.upgrade_left_s, d.at, now);
                        line.text = Some(left(s_left));
                        if d.upgrade_s > 0 {
                            line.fill = Some(Fill {
                                have: (d.upgrade_s - s_left).max(0),
                                need: d.upgrade_s,
                                tone: Tone::Run,
                            });
                        }
                    }
                    None => line.text = Some("upgrading".into()),
                }
                it.lines.push(line);
            }
            Some(s) if s.level >= s.max_level => {
                it.chip = Some(chip("Max level", Tone::Ok));
            }
            Some(s) => {
                if let Some(d) = details.filter(|d| d.upgrade_credits > 0) {
                    let mut note = format!(
                        "→{} · {} credits",
                        s.level + 1,
                        thousands(d.upgrade_credits.into())
                    );
                    if d.upgrade_s > 0 {
                        note.push_str(&format!(" · {}", left(d.upgrade_s)));
                    }
                    it.note = Some(chip(note, Tone::Mute));
                }
            }
        }
        if asking {
            it.chip = Some(chip("asking…", Tone::Run));
        }
        it.details = skylab_details(sky, wire, now);
        it = it.act(plain("Details", SkylabAction::Details { module: *m }));
        // Not in the main view: nothing to do with it but look.
        let Some(s) = state else {
            return it;
        };
        if !s.upgrading() {
            it = it.act(
                primary("Upgrade", SkylabAction::Upgrade { module: *m })
                    .off((s.level >= s.max_level).then_some("At its maximum level")),
            );
        }
        it.act(menu(
            if s.active() {
                "Set inactive"
            } else {
                "Set active"
            },
            SkylabAction::Toggle { module: *m },
        ))
    };
    let (collectors, rest): (Vec<&M>, Vec<&M>) = M::ALL.iter().partition(|m| m.collector());
    page.sections.push(Section::new(
        "Collectors",
        cards(4),
        collectors.into_iter().map(card).collect(),
        "",
    ));
    page.sections.push(Section::new(
        "Refineries & base",
        cards(4),
        rest.into_iter().map(card).collect(),
        "",
    ));
    let ores = (sky.ores.iter())
        .map(|o| {
            let full = o.capacity > 0 && o.stored >= o.capacity;
            let mut it = Item::new(&o.name, o.name.clone()).cells(vec![
                Cell::text(o.name.clone()),
                Cell::text(thousands(o.stored.into())).tone(if full {
                    Tone::Warn
                } else {
                    Tone::None
                }),
                Cell::text(thousands(o.capacity.into())),
            ]);
            it.bar = Some(Fill {
                have: o.stored.into(),
                need: o.capacity.into(),
                tone: if full { Tone::Warn } else { Tone::Run },
            });
            it
        })
        .collect::<Vec<_>>();
    page.sections.push(Section::new(
        "Storage",
        table(&[("Ore", false), ("Stored", true), ("Capacity", true)]),
        ores,
        "No ores listed",
    ));
    let (prom, sep) = (stored(world, "Promerium"), stored(world, "Seprom"));
    let transport = Item::new("transport", "Transport to the ship")
        .sub("Promerium and Seprom")
        .act(
            primary(
                "Transport",
                SkylabAction::Transport {
                    promerium: 0,
                    seprom: 0,
                },
            )
            .with(number(
                "promerium",
                Some("Promerium"),
                0,
                0,
                Some(prom.into()),
            ))
            .with(number("seprom", Some("Seprom"), 0, 0, Some(sep.into())))
            .off((prom <= 0 && sep <= 0).then_some("No Promerium or Seprom stored")),
        );
    page.sections
        .push(Section::new("", cards(2), vec![transport], ""));
}

/// The last transport: held back, waiting for its answer or none came, or what the Skylab
/// said; whether that's bad, and when it was sent.
fn transport_line(sky: &crate::game::world::Skylab, now: Ms) -> Option<(String, bool, Ms)> {
    use crate::game::world::TransportAnswer as A;
    let asked = sky.transport_asked;
    if let Some(held) = sky.transport_held.filter(|h| asked < Some(*h)) {
        return Some((
            "transport: not sent, not on Palladium's collect ship".into(),
            true,
            held,
        ));
    }
    let asked = asked?;
    let receipt = sky.transport_receipt.as_ref().filter(|r| r.at >= asked);
    let Some(r) = receipt else {
        let waiting = unanswered(Some(asked), None, now)?;
        let how = if waiting { "waiting…" } else { "no answer" };
        return Some((format!("transport: {how}"), !waiting, asked));
    };
    let (what, bad) = match r.transport() {
        A::Started => ("started".to_owned(), false),
        A::Arrived => ("in the cargo".to_owned(), false),
        A::Refused(why) => (format!("refused ({why})"), true),
        A::Unclear => ("answered, neither started nor refused".to_owned(), true),
    };
    Some((format!("transport: {what}, {}", ago(r.at, now)), bad, asked))
}

/// The module's fields: what Details said, by section.
fn skylab_details(sky: &crate::game::world::Skylab, wire: &str, now: Ms) -> Vec<(String, String)> {
    let mut rows: Vec<(String, String)> = Vec::new();
    let mut add = |field: &str, value: String| rows.push((field.into(), value));
    if let Some(s) = sky.modules.get(wire) {
        add("Level", format!("{} / {}", s.level, s.max_level));
        add(
            "Power",
            if s.max_power < 0 {
                s.power.to_string()
            } else {
                format!("{} / {}", s.power, s.max_power)
            },
        );
        add("Efficiency", s.efficiency.to_string());
    }
    let details = sky.details.get(wire);
    match unanswered(
        sky.views_asked.get(wire).copied(),
        details.map(|d| d.at),
        now,
    ) {
        Some(true) => add("Details", "asking…".into()),
        Some(false) if details.is_none() => add("Details", "no reply from the server".into()),
        _ if details.is_none() => add("Details", "not asked yet".into()),
        _ => {}
    }
    let Some(d) = details else {
        return rows;
    };
    add("Read", ago(d.at, now));
    if d.production > 0 || d.collector_max_s > 0 {
        add("Production", thousands(d.production.into()));
        add("Max time", left(d.collector_max_s));
        add("Left time", left(d.collector_left_s));
    }
    for (label, value) in [
        ("Credits", d.upgrade_credits),
        ("Prometium", d.upgrade_prometium),
        ("Endurium", d.upgrade_endurium),
        ("Terbium", d.upgrade_terbium),
        ("Uridium (instant)", d.upgrade_uridium),
    ] {
        if value > 0 {
            add(label, thousands(value.into()));
        }
    }
    if d.upgrade_s > 0 {
        add("Upgrade time", left(d.upgrade_s));
    }
    if d.upgrade_left_s > 0 {
        add("Time left", left(secs_left(d.upgrade_left_s, d.at, now)));
    }
    if d.robots_max > 0 || d.robots_active > 0 {
        add("Robots", format!("{} / {}", d.robots_active, d.robots_max));
        add("In storage", d.robots_stored.to_string());
        add(
            "Bonus",
            format!("{}, efficiency {}", d.robots_bonus, d.robots_efficiency),
        );
        for (label, price) in ["Type 1 price", "Type 2 price"].into_iter().zip(&d.prices) {
            if let Some((kind, value)) = price.as_ref().filter(|(_, v)| *v > 0) {
                add(label, format!("{} {kind}", thousands((*value).into())));
            }
        }
    }
    if d.xeno.iter().any(|v| *v != 0) {
        for (label, value) in [
            "Active energy",
            "Active consumption",
            "Active efficiency",
            "Inactive consumption",
        ]
        .into_iter()
        .zip(d.xeno)
        {
            add(label, value.to_string());
        }
    }
    rows
}

/// [`super::act_at`] for these actions.
pub(super) fn act(
    action: SkylabAction,
    world: &mut World,
    orders: &mut Orders,
) -> Result<(), String> {
    use SkylabAction as A;
    match action {
        A::Refresh => {
            orders.skylab.push(SkylabOrder::Refresh);
            (orders.skylab)
                .extend(crate::api::SkylabModule::ALL.map(|m| SkylabOrder::View(m.construction())));
        }
        A::Details { module } => {
            world.skylab.selected = Some(module.construction().into());
            orders.skylab.push(SkylabOrder::View(module.construction()));
        }
        // Not without knowing it can.
        A::Upgrade { module } => {
            let wire = module.construction();
            let state = (world.skylab.modules.get(wire)).ok_or("Not in the main view yet")?;
            if state.level >= state.max_level {
                return Err("At its maximum level".into());
            }
            if state.upgrading() {
                return Err("Upgrading already".into());
            }
            world.skylab.selected = Some(wire.into());
            orders.skylab.extend([
                SkylabOrder::Upgrade(wire),
                SkylabOrder::Refresh,
                SkylabOrder::View(wire),
            ]);
        }
        // On when off, off when on (Set active / inactive).
        A::Toggle { module } => {
            let wire = module.construction();
            let state = (world.skylab.modules.get(wire)).ok_or("Not in the main view yet")?;
            let subaction = if state.active() {
                "setInactive"
            } else {
                "setActive"
            };
            world.skylab.selected = Some(wire.into());
            orders
                .requests
                .push(requests::skylab(wire, subaction, 0, 0));
            orders.skylab.push(SkylabOrder::Refresh);
        }
        A::Transport { promerium, seprom } => {
            if promerium <= 0 && seprom <= 0 {
                return Err("Set the Promerium or Seprom to send".into());
            }
            for (ore, amount) in [("Promerium", promerium), ("Seprom", seprom)] {
                let have = stored(world, ore);
                if amount > have {
                    return Err(format!("Only {} {ore} stored", thousands(have.into())));
                }
            }
            orders.skylab.extend([
                SkylabOrder::Transport { promerium, seprom },
                SkylabOrder::Refresh,
            ]);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use orbiter_protocol::Message;

    use super::*;
    use crate::api::{GameWindow, WindowView};
    use crate::game::windows::testing::*;
    use crate::game::windows::{act, view};

    /// The Skylab's answers as carfun's recorded ones (2026-12-04): the main view (with a
    /// transport module Orbiter doesn't list), the base module's view, a refresh's receipt.
    fn skylab_replies(world: &mut World, at: Ms) {
        use orbiter_protocol::{
            SkylabMainViewCommand, SkylabMainViewModuleCommand, SkylabModuleUpgradeCommand,
            SkylabStorageOreCommand, SkylabUnifiedReceiptCommand, SkylabViewModuleBackCommand,
        };
        let module = |kind: &str, level, state: &str, power, max_power| {
            Some(Box::new(SkylabMainViewModuleCommand {
                moduleType: kind.into(),
                level,
                maxLevel: if kind == "TRANSPORT_MODULE" { 1 } else { 20 },
                state: state.into(),
                currentPower: power,
                maxPower: max_power,
                efficiency: 0,
            }))
        };
        world.apply(
            &Message::SkylabViewModuleBackCommand(SkylabViewModuleBackCommand {
                moduleName: "BASE_MODULE".into(),
                upgrade: Some(Box::new(SkylabModuleUpgradeCommand {
                    timeLeft: 0,
                    credits: 64560,
                    uridiumInstant: 5869,
                    terbium: 33068,
                    timeNormal: 515,
                    endurium: 33068,
                    prometium: 33068,
                })),
                ..Default::default()
            }),
            at,
        );
        world.apply(
            &Message::SkylabMainViewCommand(SkylabMainViewCommand {
                listModule: vec![
                    module("BASE_MODULE", 5, "ACTIVE", 40, -1),
                    module("SOLAR_MODULE", 4, "ACTIVE", 180, 350),
                    module("XENO_MODULE", 0, "INACTIVE", 0, -1),
                    module("TRANSPORT_MODULE", 1, "ACTIVE", 16, -1),
                ],
                oreList: vec![Some(Box::new(SkylabStorageOreCommand {
                    oreName: "Prometium".into(),
                    current: 1200,
                    capacity: 1200,
                    oreId: 1,
                }))],
            }),
            at + 90,
        );
        world.apply(
            &Message::SkylabUnifiedReceiptCommand(SkylabUnifiedReceiptCommand {
                transportPrice: 1250,
                ..Default::default()
            }),
            at + 91,
        );
    }

    #[test]
    fn the_skylab_window_shows_what_it_asked_waiting_then_the_answers_or_that_none_came() {
        let profile = crate::api::Profile::default();
        let mut world = World::default();
        let show = |world: &World, now| view(GameWindow::Skylab, world, None, &context(), now);
        // Never asked: being read, Refresh at hand.
        let v = show(&world, 0);
        assert_eq!(waiting(&v).as_deref(), Some("Reading the Skylab…"));
        assert_eq!(
            v.page.refresh.as_ref().map(|a| a.label.as_str()),
            Some("Refresh")
        );
        assert!(v.page.sections.is_empty());
        assert_eq!(kpi(&v, "Last receipt"), None);
        // Upgrading blind is refused.
        let upgrade = SkylabAction::Upgrade {
            module: crate::api::SkylabModule::BaseModule,
        };
        assert_eq!(
            act(upgrade.clone(), &mut world).unwrap_err(),
            "Not in the main view yet"
        );

        // Refresh: the main view and every module asked; waiting on them.
        let orders = act(SkylabAction::Refresh, &mut world).unwrap();
        let sent = crate::game::bot::send(orders, &mut world, &profile, 1000);
        assert!(matches!(sent[0], Message::SkylabActionRequest(ref r) if r.subaction.is_empty()));
        assert_eq!(sent.len(), 12);
        let v = show(&world, 1200);
        assert_eq!(waiting(&v).as_deref(), Some("Reading the Skylab…"));

        // The answers.
        skylab_replies(&mut world, 1400);
        let v = show(&world, 1500);
        assert_eq!(waiting(&v), None);
        assert_eq!(kpi(&v, "Upgrading").as_deref(), Some("0"));
        let base = item(&v, "baseModule");
        assert_eq!(base.big.as_deref(), Some("5"));
        assert_eq!(
            base.note.as_ref().map(|n| n.text.as_str()),
            Some("→6 · 64,560 credits · 8m 35s")
        );
        assert_eq!(labels(base)[1], ("Upgrade".into(), None));
        assert_eq!(field(base, "Credits").as_deref(), Some("64,560"));
        // The solar module's view never came: it waits, then shows what the main view said.
        let chip = |v: &WindowView| item(v, "solarModule").chip.clone().map(|c| c.text);
        assert_eq!(chip(&v).as_deref(), Some("asking…"));
        assert_eq!(chip(&show(&world, 11_000)), None);
        // A refresh's receipt is no action's.
        assert_eq!(kpi(&v, "Last receipt"), None);
        let ore = item(&v, "Prometium");
        assert_eq!(texts(ore), ["Prometium", "1,200", "1,200"]);
        assert_eq!(ore.cells[1].tone, Tone::Warn);

        // Details: that module's fields, waiting until its view comes.
        let details = SkylabAction::Details {
            module: crate::api::SkylabModule::BaseModule,
        };
        let orders = act(details, &mut world).unwrap();
        crate::game::bot::send(orders, &mut world, &profile, 20_000);
        let v = show(&world, 20_100);
        let base = item(&v, "baseModule");
        assert_eq!(field(base, "Details").as_deref(), Some("asking…"));
        assert_eq!(field(base, "Power").as_deref(), Some("40"));
        skylab_replies(&mut world, 20_300);
        let v = show(&world, 21_300);
        let base = item(&v, "baseModule");
        assert_eq!(field(base, "Read").as_deref(), Some("1s ago"));
        assert_eq!(field(base, "Credits").as_deref(), Some("64,560"));
        assert_eq!(field(base, "Uridium (instant)").as_deref(), Some("5,869"));
        assert_eq!(field(base, "Upgrade time").as_deref(), Some("8m 35s"));
        assert_eq!(field(base, "Robots"), None);
        // A module never answered: no reply after 10 s.
        let details = SkylabAction::Details {
            module: crate::api::SkylabModule::XenoModule,
        };
        let orders = act(details, &mut world).unwrap();
        crate::game::bot::send(orders, &mut world, &profile, 30_000);
        let v = show(&world, 40_000);
        let xeno = item(&v, "xenoModule");
        assert_eq!(
            field(xeno, "Details").as_deref(),
            Some("no reply from the server")
        );
        assert_eq!(xeno.subtitle.as_deref(), Some("Inactive"));

        // An upgrade: waiting on its receipt, then the receipt.
        let orders = act(upgrade, &mut world).unwrap();
        crate::game::bot::send(orders, &mut world, &profile, 50_000);
        assert_eq!(
            kpi(&show(&world, 50_100), "Last receipt").as_deref(),
            Some("upgrade Base module: waiting…")
        );
        world.apply(
            &Message::SkylabUnifiedReceiptCommand(orbiter_protocol::SkylabUnifiedReceiptCommand {
                subaction: "upgrade".into(),
                construction: "BASE_MODULE".into(),
                resultId: 1,
                ..Default::default()
            }),
            50_400,
        );
        assert_eq!(
            kpi(&show(&world, 52_400), "Last receipt").as_deref(),
            Some("upgrade Base module: ok, 2s ago")
        );
        // The next Refresh: the last main view kept while it's asked, then said unanswered.
        let orders = super::super::act_at(SkylabAction::Refresh, &mut world, 60_000).unwrap();
        crate::game::bot::send(orders, &mut world, &profile, 60_000);
        let v = show(&world, 70_000);
        assert_eq!(
            (waiting(&v), v.page.update),
            (None, crate::api::Update::Asking)
        );
        assert_eq!(
            show(&world, 95_000).page.update,
            crate::api::Update::NoAnswer
        );
        // Never answered at all.
        let mut silent = World::default();
        let orders = act(SkylabAction::Refresh, &mut silent).unwrap();
        crate::game::bot::send(orders, &mut silent, &profile, 0);
        assert_eq!(
            waiting(&show(&silent, 10_000)).as_deref(),
            Some("No answer from the game")
        );
    }

    #[test]
    fn skylab_modules_are_switched_and_ore_sent_to_the_ship() {
        use crate::api::SkylabModule;
        use crate::game::world::SkylabModuleState;
        let mut world = World::default();
        let toggle = || SkylabAction::Toggle {
            module: SkylabModule::XenoModule,
        };
        assert_eq!(
            act(toggle(), &mut world).unwrap_err(),
            "Not in the main view yet"
        );
        let state = |state: &str| SkylabModuleState {
            state: state.into(),
            ..Default::default()
        };
        let sent = |subaction: &str| {
            vec![Message::SkylabActionRequest(
                orbiter_protocol::SkylabActionRequest {
                    construction: "XENO_MODULE".into(),
                    subaction: subaction.into(),
                    ..Default::default()
                },
            )]
        };
        // Active: turned off; anything else: turned on.
        world
            .skylab
            .modules
            .insert("XENO_MODULE".into(), state("ACTIVE"));
        let orders = act(toggle(), &mut world).unwrap();
        let extra = orders.requests.clone();
        assert_eq!(extra, sent("setInactive"));
        assert_eq!(orders.skylab, vec![SkylabOrder::Refresh]);
        assert_eq!(world.skylab.selected.as_deref(), Some("XENO_MODULE"));
        world
            .skylab
            .modules
            .insert("XENO_MODULE".into(), state("INACTIVE"));
        assert_eq!(
            act(toggle(), &mut world).unwrap().requests,
            sent("setActive")
        );

        let send = |promerium, seprom| SkylabAction::Transport { promerium, seprom };
        assert_eq!(
            act(send(0, 0), &mut world).unwrap_err(),
            "Set the Promerium or Seprom to send"
        );
        let ore = |name: &str, stored| crate::game::world::SkylabOre {
            name: name.into(),
            stored,
            capacity: 1000,
        };
        world.skylab.ores = vec![ore("PROMERIUM", 100), ore("SEPROM", 40)];
        assert_eq!(
            act(send(10, 50), &mut world).unwrap_err(),
            "Only 40 Seprom stored"
        );
        let orders = act(send(100, 40), &mut world).unwrap();
        assert!(orders.requests.is_empty());
        assert_eq!(
            orders.skylab,
            vec![
                SkylabOrder::Transport {
                    promerium: 100,
                    seprom: 40
                },
                SkylabOrder::Refresh
            ]
        );
    }

    #[test]
    fn the_skylab_window_shows_how_the_last_transport_went() {
        use orbiter_protocol::{BaseKey, BaseStackCommand, SkylabUnifiedReceiptCommand};
        let profile = crate::api::Profile::default();
        let mut world = World::default();
        skylab_replies(&mut world, 0);
        world.skylab.ores = vec![crate::game::world::SkylabOre {
            name: "Promerium".into(),
            stored: 500,
            capacity: 1000,
        }];
        let show = |world: &World, now| {
            let v = view(GameWindow::Skylab, world, None, &context(), now);
            kpi(&v, "Last receipt")
        };
        let send = SkylabAction::Transport {
            promerium: 200,
            seprom: 0,
        };
        let orders = act(send, &mut world).unwrap();
        crate::game::bot::send(orders, &mut world, &profile, 1000);
        assert_eq!(show(&world, 1500).as_deref(), Some("transport: waiting…"));
        assert_eq!(
            show(&world, 11_000).as_deref(),
            Some("transport: no answer")
        );
        // The answer, its text in `errorId` as the game sends it; a refresh's after it.
        let receipt = |key, subaction: &str| {
            Message::SkylabUnifiedReceiptCommand(SkylabUnifiedReceiptCommand {
                construction: "TRANSPORT_MODULE".into(),
                subaction: subaction.into(),
                transportPrice: 1250,
                errorId: vec![Some(Box::new(BaseStackCommand {
                    enumBaseKey: key,
                    ..Default::default()
                }))],
                ..Default::default()
            })
        };
        world.apply(
            &receipt(
                BaseKey::skylab_history_transfer_ship_started,
                "startTransport",
            ),
            12_000,
        );
        world.apply(
            &Message::SkylabUnifiedReceiptCommand(SkylabUnifiedReceiptCommand::default()),
            12_100,
        );
        assert_eq!(
            show(&world, 14_000).as_deref(),
            Some("transport: started, 2s ago")
        );
        let r = world.skylab.transport_receipt.as_ref().unwrap();
        assert_eq!(
            (r.transport_price, r.errors.as_slice()),
            (
                1250,
                ["skylab_history_transfer_ship_started".to_owned()].as_slice()
            )
        );
        world.apply(
            &receipt(
                BaseKey::skylab_message_transport_isNotActive,
                "startTransport",
            ),
            20_000,
        );
        assert_eq!(
            show(&world, 20_000).as_deref(),
            Some("transport: refused (skylab_message_transport_isNotActive), 0s ago")
        );
    }
}
