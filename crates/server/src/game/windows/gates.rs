//! The Galaxy Gates, Dispatch and Gate Dispatch pages.

use orbiter_protocol::Message;

use super::parts::{
    age, cards, chip, choice, coin, credits, fill, gate_icon, go, have, initials, loading, menu,
    plain, primary, table, toggle, uridium,
};
use crate::api::Look;
use crate::api::{Cell, Chip, GatesAction, Item, Kpi, Line, Section, Timer, Tone, WindowPage};
use crate::game::behaviours::dispatch::DispatchOrder;
use crate::game::behaviours::gate_dispatch::GateOrder;
use crate::game::bot::Orders;
use crate::game::fmt::{capital, icon, item_name, thousands};
use crate::game::modules::gate_spinner::GgOrder;
use crate::game::world::GgProgress;
use crate::game::world::{self, Ms, World, secs_left};

pub(super) fn dispatch(page: &mut WindowPage, world: &World, now: Ms) {
    use crate::game::behaviours::dispatch::catalogue;
    page.wallet.push(credits(world));
    page.wallet.push(uridium(world));
    page.actions
        .push(
            plain("Buy slot", GatesAction::DispatchBuySlot).off(match world.dispatch.slots {
                None => Some("No slot count yet"),
                Some((_, all)) if all >= 5 => Some("All 5 slots owned"),
                _ => None,
            }),
        );
    let Some(at) = world.dispatch.list_at else {
        page.state = loading("Reading the dispatch list…", 3, Look::Table);
        return;
    };
    page.age = age("list", at, now);
    let retriever = |id: i16| catalogue().find(|d| d.id == id);
    let mut slots: Vec<Item> = (world.dispatch.running.iter())
        .map(|r| {
            let s = secs_left(r.left_s, at, now);
            let def = retriever(r.id);
            let title = def.map_or_else(|| format!("Retriever {}", r.id), |d| d.name.to_owned());
            let mut it = Item::new(r.slot, title.clone()).sub(format!("Slot {}", r.slot));
            it.icon = def.map(|d| icon(d.icon));
            it.initials = Some(initials(&title));
            if s <= 0 {
                it.tone(Tone::Ok)
                    .chip("Ready", Tone::Ok)
                    .act(go("Collect", GatesAction::DispatchCollect { slot: r.slot }))
            } else {
                it.timer = Some(Timer {
                    left_s: s,
                    total_s: None,
                });
                it.tone(Tone::Run).act(menu(
                    "Instant",
                    GatesAction::DispatchInstant { slot: r.slot },
                ))
            }
        })
        .collect();
    let free = world.dispatch.slots.map_or(0, |(free, _)| free.max(0));
    for i in 0..free {
        let mut it = Item::new(format!("free{i}"), "Free slot");
        it.empty = true;
        slots.push(it);
    }
    let mut s = Section::new("Slots", cards(4), slots, "No slots");
    s.count = world
        .dispatch
        .slots
        .map(|(free, all)| format!("{} / {all} used", all - free));
    page.sections.push(s);
    let offered = catalogue()
        .map(|d| {
            let cost = (d.costs.iter())
                .map(|(loot, amount)| {
                    let unit = match *loot {
                        "currency_credits" => "credits".to_owned(),
                        "currency_uridium" => "uridium".to_owned(),
                        other => item_name(other).to_lowercase(),
                    };
                    format!("{} {unit}", thousands(*amount))
                })
                .collect::<Vec<_>>()
                .join(" + ");
            let short = (d.costs.iter())
                .find(|(loot, a)| have(world, loot) < *a)
                .map(|(loot, a)| {
                    let unit = coin(loot).map_or_else(
                        || item_name(loot).to_lowercase(),
                        |_| loot.trim_start_matches("currency_").to_owned(),
                    );
                    format!("Short {} {unit}", thousands(a - have(world, loot)))
                });
            let count = (world.dispatch.running.iter())
                .filter(|r| r.id == d.id)
                .count();
            let mut it = Item::new(d.id, d.name).cells(vec![
                Cell::text(d.name).of(d.icon),
                Cell::text(cost),
                Cell::text(count.to_string()),
            ]);
            it.icon = Some(icon(d.icon));
            it.act(
                plain("Send", GatesAction::DispatchSend { retriever: d.id })
                    .off((free <= 0).then(|| "No free slot".to_owned()).or(short)),
            )
        })
        .collect();
    page.sections.push(Section::new(
        "Retrievers",
        table(&[("Retriever", false), ("Cost", false), ("Running", true)]),
        offered,
        "",
    ));
    let mut foot = Vec::new();
    if let Some((_, m)) = world.dispatch.loot {
        foot.push(format!("Last loot: {m:?}"));
    }
    if let Some((_, m)) = world.dispatch.message {
        foot.push(format!("Last message: {m:?}"));
    }
    if !foot.is_empty() {
        page.foot = Some(foot.join(" · "));
    }
}

pub(super) fn galaxy_gates(page: &mut WindowPage, world: &World, now: Ms) {
    if world.gg.info_at.is_none() && world.gg.gates.is_empty() {
        page.state = loading("Reading the gates…", 4, Look::Cards);
        return;
    }
    page.age = world.gg.info_at.and_then(|at| age("info", at, now));
    page.kpis.push(Kpi {
        money: Some(uridium(world)),
        ..Kpi::new("Uridium", "")
    });
    page.kpis
        .push(Kpi::new("Extra energy", thousands(world.gg.free)));
    page.kpis
        .push(Kpi::new("Spins", world.gg.spins.to_string()).sub("this session"));
    page.kpis
        .push(Kpi::new("Gates done", world.gg.completed.to_string()));
    let days: Vec<Chip> = [
        (world.gg.gate_day, "Galaxy Gate day"),
        (world.gg.bonus_day, "Bonus rewards day"),
    ]
    .into_iter()
    .filter(|(on, _)| *on)
    .map(|(_, day)| chip(day, Tone::Ok))
    .collect();
    page.kpis.push(Kpi {
        value: days.is_empty().then(|| "–".into()),
        chips: days,
        ..Kpi::new("Today", "")
    });
    let amounts: Vec<i64> = if world.gg.amounts.is_empty() {
        vec![1, 5, 10, 100]
    } else {
        world.gg.amounts.clone()
    };
    let gates: Vec<(String, String)> = (world.gg.gates.keys())
        .map(|g| (g.clone(), capital(g)))
        .collect();
    if let Some((first, _)) = gates.first() {
        page.kpis.push(Kpi {
            value: None,
            hint: (world.gg.spin_cost > 0)
                .then(|| format!("{} U a spin", thousands(world.gg.spin_cost))),
            wide: true,
            act: Some(
                primary(
                    "Spin",
                    GatesAction::GgSpin {
                        gate: first.clone(),
                        amount: 1,
                        multiplier: true,
                    },
                )
                .with(choice("gate", None, first, gates.clone()))
                .with(choice(
                    "amount",
                    None,
                    &amounts[0].to_string(),
                    amounts
                        .iter()
                        .map(|a| (a.to_string(), a.to_string()))
                        .collect(),
                ))
                .with(toggle("multiplier", "Multiplier", true)),
            ),
            ..Kpi::new("Spin", "")
        });
    }
    let rows = (world.gg.gates.iter())
        .map(|(gate, g)| {
            let (complete, total) = (g.built(gate), g.total(gate));
            let mut it = Item::new(gate, capital(gate));
            it.icon = Some(gate_icon(gg_gate(world, gate)));
            it.bar = Some(fill(g.parts, total, Tone::Run));
            it.subtitle = Some(if g.wave > 0 {
                format!("Wave {}", g.wave)
            } else {
                format!("{} / {total} parts", g.parts)
            });
            if g.lives > 0 {
                it.meta.push(("Lives".into(), g.lives.to_string()));
            }
            // Kronos: the gates still short for its parts as bars, every gate in the details.
            if gate == "kronos" {
                let label = |p: &GgProgress| p.gate.map_or_else(|| p.name.clone(), capital);
                it.lines = (g.progress.iter())
                    .filter(|p| p.current < p.total)
                    .map(|p| Line {
                        label: label(p),
                        fill: Some(fill(p.current, p.total, Tone::Run)),
                        ..Line::default()
                    })
                    .collect();
                it.details = (g.progress.iter())
                    .map(|p| (label(p), format!("{} / {}", p.current, p.total)))
                    .collect();
            }
            if complete {
                it = it.tone(Tone::Ok).chip("Complete", Tone::Ok).act(go(
                    "Place gate",
                    GatesAction::GgPlace { gate: gate.clone() },
                ));
            } else if g.multiplier > 1 {
                it = it.chip(format!("×{}", g.multiplier), Tone::None);
            }
            it.act(menu(
                "Fetch parts",
                GatesAction::GgParts { gate: gate.clone() },
            ))
            .act(menu(
                "Buy life",
                GatesAction::GgBuyLife { gate: gate.clone() },
            ))
        })
        .collect();
    page.sections
        .push(Section::new("Gates", cards(3), rows, "No gates yet"));
}

pub(super) fn gate_dispatch(page: &mut WindowPage, world: &World, now: Ms) {
    use crate::game::behaviours::gate_dispatch::GATES;
    use orbiter_protocol::DispatchGateModuleStatusType as S;
    if world.dispatch.gates_at.is_none() && world.dispatch.gates.is_empty() {
        page.state = loading("Reading the gate list…", 4, Look::Table);
        return;
    }
    let at = world.dispatch.gates_at.unwrap_or(now);
    page.age = age("list", at, now);
    let ggeu = world.amount(crate::game::items::GGEU);
    let count = |s: S| world.dispatch.gates.iter().filter(|g| g.1 == s).count();
    page.kpis.push(Kpi::new("GGEU", thousands(ggeu)));
    page.kpis
        .push(Kpi::new("In progress", count(S::IN_PROGRESS).to_string()));
    let ready = count(S::READY_TO_COLLECT);
    page.kpis
        .push(Kpi::new("Ready", ready.to_string()).tone(if ready > 0 {
            Tone::Ok
        } else {
            Tone::None
        }));
    page.kpis
        .push(Kpi::new("Send cost", "1").sub("GGEU / gate"));
    let rows = (world.dispatch.gates.iter())
        .map(|&(id, status, secs)| {
            let known = GATES
                .iter()
                .find(|(g, ..)| *g == id)
                .map(|(.., name)| *name);
            let mut it = Item::new(
                id,
                known.map_or_else(|| format!("Gate {id}"), str::to_owned),
            );
            // The dispatch's ids aren't the gates' own: the icon goes by its name.
            it.icon = known.map(|name| gate_icon(world::gg_gate(&name.to_lowercase()).0));
            let s = secs_left(secs, at, now);
            match status {
                S::AVAILABLE => it.act(
                    plain("Send", GatesAction::GateSend { gate: id })
                        .off((ggeu <= 0).then_some("No GGEU")),
                ),
                S::READY_TO_COLLECT => it
                    .tone(Tone::Ok)
                    .act(go("Collect", GatesAction::GateCollect { gate: id })),
                S::IN_PROGRESS if s <= 0 => it.tone(Tone::Run).chip("Completing…", Tone::Run),
                S::IN_PROGRESS => {
                    it.timer = Some(Timer {
                        left_s: s,
                        total_s: None,
                    });
                    it.tone(Tone::Run)
                }
            }
        })
        .collect();
    page.sections
        .push(Section::new("Gates", cards(6), rows, "No gates listed"));
}

/// A galaxy gate's builder id, as the server said it, else the catalogue's.
fn gg_gate(world: &World, gate: &str) -> i8 {
    world
        .gg
        .gates
        .get(gate)
        .map_or_else(|| world::gg_gate(gate).0, |g| g.id)
}

/// [`super::act_at`] for these actions.
pub(super) fn act(
    action: GatesAction,
    world: &mut World,
    orders: &mut Orders,
) -> Result<(), String> {
    use GatesAction as A;
    match action {
        A::GgInfo => orders.gg = Some(GgOrder::Info),
        A::GgSpin {
            gate,
            amount,
            multiplier,
        } => {
            orders.windows.push("ggBuilder");
            orders.gg = Some(GgOrder::Spin {
                gate: gg_gate(world, &gate),
                amount: i64::from(amount.max(1)),
                multiplier,
            });
        }
        A::GgPlace { gate } => orders.gg = Some(GgOrder::Place(gg_gate(world, &gate))),
        A::GgBuyLife { gate } => orders
            .requests
            .push(Message::GalaxyGateBuilderBuyLifeRequest(
                orbiter_protocol::GalaxyGateBuilderBuyLifeRequest {
                    gateId: gg_gate(world, &gate),
                },
            )),
        A::GgParts { gate } => orders
            .requests
            .push(Message::GalaxyGateBuilderGetGatePartsRequest(
                orbiter_protocol::GalaxyGateBuilderGetGatePartsRequest {
                    gateId: gg_gate(world, &gate),
                },
            )),
        A::DispatchList => orders.dispatch.push(DispatchOrder::List),
        A::DispatchSend { retriever } => {
            if world.dispatch.slots.is_some_and(|(free, _)| free <= 0) {
                return Err("No free slot".into());
            }
            orders.dispatch.push(DispatchOrder::Hire(retriever));
            orders.dispatch.push(DispatchOrder::List);
        }
        A::DispatchCollect { slot } => {
            orders.dispatch.push(DispatchOrder::Collect(slot));
            orders.dispatch.push(DispatchOrder::List);
        }
        A::DispatchInstant { slot } => orders.dispatch.push(DispatchOrder::Instant(slot)),
        // While under the 5 slots.
        A::DispatchBuySlot => {
            let (_, total) = world
                .dispatch
                .slots
                .ok_or("No slot count from the server yet")?;
            if total >= 5 {
                return Err("All 5 slots owned".into());
            }
            orders.requests.push(Message::DispatchBuySlotRequest(
                orbiter_protocol::DispatchBuySlotRequest {},
            ));
            orders.dispatch.push(DispatchOrder::List);
        }
        A::GateList => orders.gate_dispatch.push(GateOrder::List),
        A::GateSend { gate } => {
            orders.gate_dispatch.push(GateOrder::Send(gate));
            orders.gate_dispatch.push(GateOrder::List);
        }
        A::GateCollect { gate } => {
            orders.gate_dispatch.push(GateOrder::Collect(gate));
            orders.gate_dispatch.push(GateOrder::List);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{GameWindow, ShopAction};
    use crate::game::windows::testing::*;
    use crate::game::windows::{act, badges, view};

    #[test]
    fn a_dispatch_slot_and_an_auction_lot_are_bought() {
        let mut world = World::default();
        assert_eq!(
            act(GatesAction::DispatchBuySlot, &mut world).unwrap_err(),
            "No slot count from the server yet"
        );
        world.dispatch.slots = Some((0, 5));
        assert_eq!(
            act(GatesAction::DispatchBuySlot, &mut world).unwrap_err(),
            "All 5 slots owned"
        );
        world.dispatch.slots = Some((0, 3));
        let orders = act(GatesAction::DispatchBuySlot, &mut world).unwrap();
        let extra = orders.requests.clone();
        assert_eq!(
            extra,
            vec![Message::DispatchBuySlotRequest(
                orbiter_protocol::DispatchBuySlotRequest {}
            )]
        );
        assert_eq!(orders.dispatch, vec![DispatchOrder::List]);
        let buy = || ShopAction::AuctionQuickBuy {
            loot: "ship_x".into(),
            kind: "hour".into(),
        };
        assert!(act(buy(), &mut world).is_err());
        world.auction.lots.push(crate::game::world::Lot {
            loot: "ship_x".into(),
            kind: "hour".into(),
            ..Default::default()
        });
        assert_eq!(
            act(buy(), &mut world).unwrap_err(),
            "No instant buy on this lot"
        );
        world.auction.lots[0].buy_now = Some(5000);
        let extra = act(buy(), &mut world).unwrap().requests;
        assert_eq!(
            extra,
            vec![Message::AuctionQuickBuyRequest(
                orbiter_protocol::AuctionQuickBuyRequest {
                    r#type: "hour".into(),
                    lootId: "ship_x".into(),
                }
            )]
        );
        let v = view(GameWindow::Auction, &world, None, &context(), 0);
        let lot = item(&v, "ship_x|hour");
        assert!(labels(lot).contains(&("Quick buy · 5,000".into(), None)));
    }

    #[test]
    fn rows_carry_the_games_icons() {
        use crate::game::world::GgGate;
        use orbiter_protocol::DispatchGateModuleStatusType as S;
        let mut world = World::default();
        world.gg.gates.insert(
            "kronos".into(),
            GgGate {
                id: 12,
                ..Default::default()
            },
        );
        // Dispatch's Kronos is its 12, Delta its 5 (the gates' own 4).
        world.dispatch.gates = vec![(5, S::AVAILABLE, 0), (77, S::AVAILABLE, 0)];
        let icons = |w| {
            let v = view(w, &world, None, &context(), 0);
            let s = v.page.sections.iter().find(|s| s.title == "Gates").unwrap();
            s.items.iter().map(|r| r.icon.clone()).collect::<Vec<_>>()
        };
        assert_eq!(icons(GameWindow::GalaxyGates), [Some("gate/12".to_owned())]);
        assert_eq!(
            icons(GameWindow::GateDispatch),
            [Some("gate/4".to_owned()), None]
        );
    }

    #[test]
    fn kronos_shows_its_gates_and_the_page_the_days() {
        use crate::game::world::{GgGate, GgProgress};
        let mut world = World::default();
        let entry = |name: &str, gate, current| GgProgress {
            name: name.into(),
            gate,
            current,
            total: 4,
        };
        let kronos = GgGate {
            id: 12,
            progress: vec![entry("alpha", Some("alpha"), 2), entry("odd", None, 4)],
            ..Default::default()
        };
        world.gg.gates.insert("kronos".into(), kronos);
        let v = view(GameWindow::GalaxyGates, &world, None, &context(), 0);
        let today = v.page.kpis.iter().find(|k| k.label == "Today").unwrap();
        assert_eq!(today.value.as_deref(), Some("–"));
        let s = v.page.sections.iter().find(|s| s.title == "Gates").unwrap();
        let lines: Vec<_> = (s.items[0].lines.iter())
            .map(|l| (l.label.as_str(), l.fill.as_ref().unwrap().tone))
            .collect();
        // Only the gates still short as bars; all of them in the details.
        assert_eq!(lines, [("Alpha", Tone::Run)]);
        let details: Vec<_> = (s.items[0].details.iter())
            .map(|(k, v)| (k.as_str(), v.as_str()))
            .collect();
        assert_eq!(details, [("Alpha", "2 / 4"), ("odd", "4 / 4")]);
        world.gg.bonus_day = true;
        let v = view(GameWindow::GalaxyGates, &world, None, &context(), 0);
        let today = v.page.kpis.iter().find(|k| k.label == "Today").unwrap();
        assert_eq!(today.chips[0].text, "Bonus rewards day");
    }

    #[test]
    fn a_gate_with_no_total_from_the_server_is_built_by_the_catalogues() {
        use crate::game::world::GgGate;
        let mut world = World::default();
        let alpha = GgGate {
            parts: 34,
            ..Default::default()
        };
        world.gg.gates.insert("alpha".into(), alpha);
        let b = badges(&world, None, 0);
        assert_eq!(
            badge_of(&b, GameWindow::GalaxyGates),
            Some(("1 ready", true))
        );
        let v = view(GameWindow::GalaxyGates, &world, None, &context(), 0);
        let s = v.page.sections.iter().find(|s| s.title == "Gates").unwrap();
        assert_eq!(s.items[0].subtitle.as_deref(), Some("34 / 34 parts"));
        assert!(s.items[0].chip.is_some());
    }
}
