//! The Hangar, Equipment and Warp pages.

use std::collections::BTreeMap;

use orbiter_protocol::Message;

use super::Seen;
use super::parts::{age, cards, chip, fill, plain, primary, table, wait};
use crate::api::{
    Act, ActStyle, Cell, Coin, HangarAction, Item, Kpi, Layout, Money, Run, Section, Tab, Tone,
    WindowPage,
};
use crate::game::behaviours::auto_loadout::EquipOrder;
use crate::game::bot::Orders;
use crate::game::fmt::{ago, capital, dash, icon, item_name, thousands};
use crate::game::world::{DockSwitch, Ms, World, map_name};

/// The ship's rows as the Equipment page names them.
const SHIP_ROWS: [(&str, &str); 10] = [
    ("lasers", "Lasers"),
    ("heavy_guns", "Rockets"),
    ("cannons", "Cannons"),
    ("cannon_shields", "Cannon shields"),
    ("generators", "Generators"),
    ("extras", "Extras"),
    ("ship_upgrades", "Upgrades"),
    ("drives", "Drives"),
    ("lenses", "Lenses"),
    ("QuantumFluidCore", "Fluid core"),
];

pub(super) fn equipment(page: &mut WindowPage, world: &World, now: Ms) {
    page.actions
        .push(plain("Refresh", HangarAction::HangarList));
    let loot = (world.equipment.as_ref())
        .map(|e| e.loot.clone())
        .or_else(|| world.hero.as_ref().map(|h| h.ship_type.clone()));
    page.kpis.push(Kpi {
        icon: loot.as_deref().map(icon),
        ..Kpi::new("Ship", dash(loot.as_deref().map(item_name)))
    });
    let Some(e) = &world.equipment else {
        page.waiting = wait(
            if world.equip_ready {
                "Reading the fit…"
            } else {
                "Fit not read yet · dock to read it"
            },
            None,
        );
        return;
    };
    page.age = age("read", e.at, now);
    page.kpis
        .push(Kpi::new("Active config", e.active.to_string()).sub("of 2"));
    let active = &e.configs[usize::from(e.active == 2)];
    for (row, label) in [("lasers", "Lasers"), ("generators", "Generators")] {
        let fitted = active.ship.get(row).map_or(0, Vec::len);
        page.kpis.push(Kpi::new(label, fitted.to_string()));
    }
    let [used, all] = e.extras;
    page.kpis.push(Kpi {
        hint: Some(format!("{used} / {all}")),
        value: None,
        bar: Some(fill(used as i64, all as i64, Tone::Run)),
        ..Kpi::new("Extras", "")
    });
    let tile = |id: &i64| {
        world.inventory.get(id).map_or_else(
            || Item::new(id, format!("#{id}")),
            |i| {
                let mut t = Item::new(id, item_name(&i.loot)).of(&i.loot);
                if i.level > 0 {
                    t.level = Some(format!(
                        "L{}",
                        crate::game::behaviours::upgrade::display(i.level)
                    ));
                }
                t
            },
        )
    };
    let empty = |key: String| Item {
        empty: true,
        ..Item::new(key, "")
    };
    let mut ship = Vec::new();
    let mut drones = Vec::new();
    let mut pet = Vec::new();
    for (i, fit) in e.configs.iter().enumerate() {
        let config = (i + 1).to_string();
        for (row, label) in SHIP_ROWS {
            let ids = fit.ship.get(row).map(Vec::as_slice).unwrap_or_default();
            let slots = if row == "extras" { all } else { ids.len() };
            if slots == 0 {
                continue;
            }
            let mut it = Item::new(format!("{config}|{row}"), label).group(&config);
            it.tiles = ids.iter().map(tile).collect();
            for k in ids.len()..slots {
                it.tiles.push(empty(format!("{config}|{row}|{k}")));
            }
            ship.push(it);
        }
        let mut by_drone: BTreeMap<i32, Vec<i64>> = BTreeMap::new();
        for ((drone, _), ids) in &fit.drones {
            by_drone.entry(*drone).or_default().extend(ids);
        }
        for (k, (drone, ids)) in by_drone.iter().enumerate() {
            let kind = world
                .drone_kinds
                .get(drone)
                .map_or_else(String::new, |k| item_name(k));
            let mut it = Item::new(
                format!("{config}|{drone}"),
                format!("{} {}", capital(&kind.to_lowercase()), k + 1),
            )
            .group(&config);
            it.tiles = ids.iter().map(tile).collect();
            drones.push(it);
        }
        for (row, ids) in &fit.pet {
            let slots = world
                .pet_slots
                .get(row)
                .copied()
                .unwrap_or(ids.len())
                .max(ids.len());
            if slots == 0 {
                continue;
            }
            let mut it = Item::new(format!("{config}|pet|{row}"), capital(row)).group(&config);
            it.tiles = ids.iter().map(tile).collect();
            for k in ids.len()..slots {
                it.tiles.push(empty(format!("{config}|pet|{row}|{k}")));
            }
            pet.push(it);
        }
    }
    page.tabs = ["1", "2"]
        .map(|c| Tab {
            id: c.into(),
            label: format!("Config {c}"),
            on: c == e.active.to_string(),
            act: None,
            switch: false,
        })
        .into();
    page.sections
        .push(Section::new("Ship", Layout::Strips, ship, "Nothing fitted"));
    let count = by_config_count(&drones, &e.active.to_string());
    page.sections
        .push(Section::new("Drones", cards(5), drones, "No drones").count(count));
    page.sections
        .push(Section::new("P.E.T.", Layout::Strips, pet, "No P.E.T. fit"));
    let mut spare: BTreeMap<&str, i64> = BTreeMap::new();
    for i in world.inventory.values().filter(|i| i.hangar == 0) {
        *spare.entry(&i.loot).or_default() += i.amount.max(1);
    }
    let rows = (spare.iter())
        .map(|(loot, amount)| {
            Item::new(loot, item_name(loot)).of(loot).cells(vec![
                Cell::text(item_name(loot)).of(loot),
                Cell::text(thousands(*amount)),
            ])
        })
        .collect::<Vec<_>>();
    let mut s = Section::new(
        "Spare",
        table(&[("Item", false), ("Amount", true)]),
        rows,
        "No spare items",
    );
    s.count = Some(format!("{} kinds", s.items.len()));
    s.filter = true;
    s.side = true;
    page.sections.push(s);
}

fn by_config_count(items: &[Item], config: &str) -> usize {
    (items.iter())
        .filter(|i| i.group.as_deref() == Some(config))
        .count()
}

pub(super) fn hangar(page: &mut WindowPage, world: &World, context: &super::Context, now: Ms) {
    page.actions
        .push(plain("Refresh roster", HangarAction::HangarList));
    let flown = world.hangar_ships.iter().find(|(_, _, f)| *f);
    let ship = flown
        .map(|(_, loot, _)| item_name(loot))
        .or_else(|| world.hero.as_ref().map(|h| item_name(&h.ship_type)));
    let mut k = Kpi::new("Flying", dash(ship));
    if let Some(h) = world.hangar {
        k = k.sub(format!("Hangar {h}"));
    }
    page.kpis.push(k);
    page.kpis
        .push(Kpi::new("Ships", world.hangar_ships.len().to_string()));
    if let Some((ok, loot, at)) = &world.ship_activated {
        page.kpis.push(
            Kpi::new("Last switch", ago(*at, now))
                .sub(if *ok {
                    format!("→ {}", item_name(loot))
                } else {
                    "refused".into()
                })
                .tone(if *ok { Tone::None } else { Tone::Bad }),
        );
    }
    if let Some(d) = &world.dock_switch {
        page.chip = Some(chip(
            format!("Docking to switch to {}", item_name(&d.loot)),
            Tone::Run,
        ));
    } else if let Some((end, at)) = &world.dock_switch_end {
        page.foot = Some(format!("Dock & switch {}: {end}", ago(*at, now)));
    }
    let Some(at) = world.hangar_ships_at else {
        page.waiting = wait(
            "No roster yet",
            Some(primary("Refresh roster", HangarAction::HangarList)),
        );
        return;
    };
    page.age = age("roster", at, now);
    let mut ships: Vec<&(i64, String, bool)> = world.hangar_ships.iter().collect();
    ships.sort_by_key(|(_, _, f)| !*f);
    let cards_ = (ships.into_iter())
        .map(|(id, loot, flown)| ship_card(world, context, *id, loot, *flown))
        .collect();
    let mut s = Section::new("Ships", cards(3), cards_, "No ships");
    if world.hangars.len() > 1 {
        s.tabs = (world.hangars.iter())
            .map(|(h, _)| Tab {
                id: h.to_string(),
                label: format!("Hangar {h}"),
                on: world.hangar == Some(*h),
                act: (world.hangar != Some(*h)).then(|| {
                    Act::new(
                        "Switch hangar",
                        Run::SwitchHangar { hangar: *h as i32 },
                        ActStyle::Plain,
                    )
                }),
                switch: true,
            })
            .collect();
    }
    page.sections.push(s);
}

/// A ship of the roster, under its own hangar (as the login says: the ship in each), with the
/// ways to fly it: docked, switched there; else flown to the dock (the bot running), or
/// logged out and switched over the web (a hangar of its own known).
fn ship_card(world: &World, context: &super::Context, id: i64, loot: &str, flown: bool) -> Item {
    let hangar = world.hangar_of(loot);
    let group = (hangar.or(world.hangar)).map(|h| h.to_string());
    let mut it = Item::new(id, item_name(loot)).of(loot);
    it.group = group;
    if let Some(h) = hangar {
        it = it.sub(format!("Hangar {h}"));
    }
    if flown {
        return it.tone(Tone::Ok).chip("Flying", Tone::Ok);
    }
    let ship = id as i32;
    if world.dock_switch.as_ref().is_some_and(|d| d.ship == id) {
        return it
            .chip("Docking", Tone::Run)
            .act(plain("Cancel", HangarAction::HangarDockSwitch { ship }));
    }
    if world.equip_ready {
        return it.act(plain("Switch", HangarAction::HangarActivate { ship }));
    }
    it = it.act(
        plain("Dock & switch", HangarAction::HangarDockSwitch { ship })
            .off((!context.running).then_some("Start the bot to dock")),
    );
    if let Some(h) = hangar.filter(|h| world.hangar != Some(*h)) {
        it = it.act(Act::new(
            "Log out & switch",
            Run::SwitchHangar { hangar: h as i32 },
            ActStyle::Plain,
        ));
    }
    it
}

pub(super) fn warp(page: &mut WindowPage, world: &World, now: Ms) {
    page.actions
        .push(plain("Refresh", HangarAction::WarpRefresh));
    let Some(o) = world.seen.warp.as_ref() else {
        page.waiting = wait(
            "No offer yet",
            Some(primary("Refresh", HangarAction::WarpRefresh)),
        );
        return;
    };
    page.wallet.push(Money {
        coin: Coin::Uridium,
        amount: o.uridium as f64,
    });
    page.age = age("offer", o.at, now);
    page.chip = Some(if o.near_station {
        chip("Near a station", Tone::Ok)
    } else {
        chip("Away from a station", Tone::None)
    });
    page.kpis
        .push(Kpi::new("Jump vouchers", o.vouchers.to_string()));
    let rows = (o.ships.iter())
        .map(|s| {
            let map = u32::try_from(s.map).map_or("–".into(), map_name);
            let mut it = Item::new(s.id, item_name(&s.kind)).sub(format!("{map} · {}", s.hangar));
            if s.kind.starts_with("ship_") {
                it.icon = Some(icon(&s.kind));
            }
            if s.uridium > 0 {
                it.price = Some(Money {
                    coin: Coin::Uridium,
                    amount: s.uridium.into(),
                });
            }
            if s.vouchers > 0 {
                it.meta
                    .push(("Or".into(), format!("{} voucher(s)", s.vouchers)));
            }
            it.act(primary("Warp in", HangarAction::Warp { ship: s.id }))
        })
        .collect();
    page.sections
        .push(Section::new("", cards(3), rows, "No ships on offer"));
    if let Some((what, at)) = &world.seen.warped {
        page.foot = Some(format!("Last warp {}: {what}", ago(*at, now)));
    }
}

/// [`super::act_at`] for these actions.
pub(super) fn act(
    action: HangarAction,
    world: &mut World,
    now: Ms,
    orders: &mut Orders,
) -> Result<(), String> {
    use HangarAction as A;
    match action {
        A::HangarList => orders.equip.push(EquipOrder::List),
        A::HangarActivate { ship } => {
            if !world.equip_ready {
                return Err("Dock first: the ship can be switched at a hangar".into());
            }
            orders.equip.push(EquipOrder::Activate(i64::from(ship)));
        }
        A::HangarDockSwitch { ship } => {
            let ship = i64::from(ship);
            if world.dock_switch.take().is_some_and(|d| d.ship == ship) {
                world.dock_switch_end = Some(("called off".into(), now));
                return Ok(());
            }
            let Some((_, loot, flown)) = world.hangar_ships.iter().find(|(id, _, _)| *id == ship)
            else {
                return Err("Not in the roster: Refresh roster".into());
            };
            if *flown {
                return Err("Already flying it".into());
            }
            if world.equip_ready {
                orders.equip.push(EquipOrder::Activate(ship));
            } else {
                tracing::info!(
                    "hangar: flying to the dock to switch to {}",
                    item_name(loot)
                );
                world.dock_switch = Some(DockSwitch {
                    ship,
                    loot: loot.clone(),
                    since: now,
                });
            }
        }
        A::WarpRefresh => orders.windows.push("ship_warp"),
        A::Warp { ship } => {
            let offered =
                (world.seen.warp.as_ref()).is_some_and(|o| o.ships.iter().any(|s| s.id == ship));
            if !offered {
                return Err("No longer on offer: Refresh".into());
            }
            orders.requests.push(Message::ShipWarpRequest(
                orbiter_protocol::ShipWarpRequest { shipId: ship },
            ));
        }
    }
    Ok(())
}

/// The warp window's offer (`ShipWarpWindowCommand`).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct WarpOffer {
    pub vouchers: i32,
    pub uridium: i64,
    pub near_station: bool,
    pub ships: Vec<WarpShip>,
    pub at: Ms,
}

/// A ship the warp offers.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct WarpShip {
    pub id: i32,
    pub kind: String,
    pub uridium: i32,
    pub vouchers: i32,
    pub hangar: String,
    pub map: i32,
}

impl Seen {
    /// [`Seen::apply`] for the ship warp.
    pub(super) fn apply_warp(&mut self, message: &Message, now: Ms) {
        match message {
            Message::ShipWarpWindowCommand(w) => {
                self.warp = Some(WarpOffer {
                    vouchers: w.jumpVoucherCount,
                    uridium: w.uridium,
                    near_station: w.isNearSpacestation,
                    ships: (w.ships.iter().flatten())
                        .map(|s| WarpShip {
                            id: s.shipId,
                            kind: if s.shipDesignName.is_empty() {
                                s.typeId.clone()
                            } else {
                                s.shipDesignName.clone()
                            },
                            uridium: s.uridiumPrice,
                            vouchers: s.voucherPrice,
                            hangar: s.hangarName.clone(),
                            map: s.mapId,
                        })
                        .collect(),
                    at: now,
                });
            }
            Message::ShipWarpCompletedCommand(done) => {
                self.warped = Some((
                    format!("warped in {}", item_name(&done.currentShipLootId)),
                    now,
                ));
            }
            Message::ShipWarpNotAllowedCommand(_) => {
                self.warped = Some(("refused by the server".into(), now));
            }
            Message::ShipWarpCanceledCommand(_) => {
                self.warped = Some(("cancelled by the server".into(), now));
            }
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::GameWindow;
    use crate::game::windows::testing::*;
    use crate::game::windows::{act, view};

    /// Two hangars, 10 flying the Liberator (3) and 20 with the Vengeance (7), undocked.
    fn two_hangars() -> World {
        World {
            hangar: Some(10),
            hangars: vec![(10, "ship_liberator".into()), (20, "ship_vengeance".into())],
            hangar_ships: vec![
                (3, "ship_liberator".into(), true),
                (7, "ship_vengeance".into(), false),
            ],
            hangar_ships_at: Some(1000),
            ..World::default()
        }
    }

    #[test]
    fn each_ship_shows_its_own_hangar_and_how_it_can_be_flown() {
        let mut world = two_hangars();
        let v = view(GameWindow::Hangar, &world, None, &context(), 2000);
        let (liberator, vengeance) = (item(&v, "3"), item(&v, "7"));
        assert_eq!(liberator.subtitle.as_deref(), Some("Hangar 10"));
        assert_eq!(liberator.group.as_deref(), Some("10"));
        assert_eq!(vengeance.subtitle.as_deref(), Some("Hangar 20"));
        assert_eq!(vengeance.group.as_deref(), Some("20"));
        assert_eq!(
            labels(vengeance),
            [
                ("Dock & switch".into(), None),
                ("Log out & switch".into(), None)
            ]
        );
        assert_eq!(
            act_of(vengeance, "Log out & switch").run,
            Run::SwitchHangar { hangar: 20 }
        );
        let stopped = super::super::Context {
            running: false,
            ..context()
        };
        let v = view(GameWindow::Hangar, &world, None, &stopped, 2000);
        let off = act_of(item(&v, "7"), "Dock & switch").disabled.clone();
        assert_eq!(off.as_deref(), Some("Start the bot to dock"));
        // Docked: switched there.
        world.equip_ready = true;
        let v = view(GameWindow::Hangar, &world, None, &context(), 2000);
        assert_eq!(labels(item(&v, "7")), [("Switch".into(), None)]);
        // Switched: its hangar is the active one.
        world.apply(
            &Message::HangarShipActivateShipCommand(
                orbiter_protocol::HangarShipActivateShipCommand {
                    result: 1,
                    currentShipLootId: "ship_vengeance".into(),
                    ..Default::default()
                },
            ),
            3000,
        );
        assert_eq!(world.hangar, Some(20));
    }

    #[test]
    fn dock_and_switch_is_asked_and_called_off_on_the_card() {
        let mut world = two_hangars();
        assert!(act(HangarAction::HangarDockSwitch { ship: 3 }, &mut world).is_err());
        assert!(act(HangarAction::HangarDockSwitch { ship: 9 }, &mut world).is_err());
        let orders = act(HangarAction::HangarDockSwitch { ship: 7 }, &mut world).unwrap();
        assert!(orders.equip.is_empty());
        assert_eq!(world.dock_switch.as_ref().map(|d| d.ship), Some(7));
        let v = view(GameWindow::Hangar, &world, None, &context(), 2000);
        let card = item(&v, "7");
        assert_eq!(card.chip.as_ref().map(|c| c.text.as_str()), Some("Docking"));
        assert_eq!(labels(card), [("Cancel".into(), None)]);
        assert_eq!(
            v.page.chip.as_ref().map(|c| c.text.as_str()),
            Some("Docking to switch to VENGEANCE")
        );
        act(HangarAction::HangarDockSwitch { ship: 7 }, &mut world).unwrap();
        assert_eq!(world.dock_switch, None);
        // Docked already: switched at once.
        world.equip_ready = true;
        let orders = act(HangarAction::HangarDockSwitch { ship: 7 }, &mut world).unwrap();
        assert_eq!(orders.equip, vec![EquipOrder::Activate(7)]);
        assert_eq!(world.dock_switch, None);
    }

    #[test]
    fn the_warp_offer_is_read_and_a_warp_needs_a_ship_on_it() {
        let mut world = World::default();
        assert!(act(HangarAction::Warp { ship: 5 }, &mut world).is_err());
        world.seen.apply(
            &Message::ShipWarpWindowCommand(orbiter_protocol::ShipWarpWindowCommand {
                jumpVoucherCount: 2,
                uridium: 5000,
                isNearSpacestation: true,
                ships: vec![Some(Box::new(orbiter_protocol::ShipWarpModule {
                    shipId: 5,
                    typeId: "ship_goliath".into(),
                    uridiumPrice: 1500,
                    voucherPrice: 1,
                    hangarName: "Main".into(),
                    mapId: 3,
                    ..Default::default()
                }))],
            }),
            1000,
        );
        let v = view(GameWindow::Warp, &world, None, &context(), 2000);
        let ship = item(&v, "5");
        assert_eq!(ship.title, "GOLIATH");
        assert_eq!(ship.icon.as_deref(), Some("item/ship_goliath"));
        assert_eq!(ship.price.map(|p| p.amount), Some(1500.0));
        assert_eq!(ship.meta, [("Or".to_owned(), "1 voucher(s)".to_owned())]);
        let extra = act(HangarAction::Warp { ship: 5 }, &mut world)
            .unwrap()
            .requests;
        assert_eq!(
            extra,
            vec![Message::ShipWarpRequest(
                orbiter_protocol::ShipWarpRequest { shipId: 5 }
            )]
        );
    }
}
