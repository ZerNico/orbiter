//! The Equipment page: a ship's fit per config (the flown one, or another of the roster picked
//! in the header), every slot of each row (the empty ones too), its drones' and P.E.T.'s; the
//! items that fit a free slot put in, a fitted one taken off, as Auto Loadout moves them. The
//! fit is read anywhere; changing it needs the dock, which the page's Fly to dock reaches and
//! stays at (see [`ByHand::Dock`]). A move names the ship by its hangar, so another ship's fit
//! is changed the same way. The ammo- and rocket-buy CPUs, fitted or spare, show the ammo they
//! buy by themselves, and their menus set it.

use std::collections::{BTreeMap, BTreeSet};

use super::Context;
use super::parts::{age, chip, fill, loading, menu, plain, primary, table};
use crate::api::Look;
use crate::api::{
    Cell, EquipPlace, EquipmentAction, Item, Kpi, Layout, Section, Tab, Tone, WindowPage,
};
use crate::game::behaviours::auto_loadout::{EquipOrder, On, move_order, slots, takes};
use crate::game::behaviours::upgrade::display;
use crate::game::bot::Orders;
use crate::game::fmt::{capital, dash, icon, item_name, thousands};
use crate::game::manual::{ByHand, DOCK_HOLD};
use crate::game::world::{Equipment, Fit, Ms, World};

/// The ship's rows as the page names them, in the game's order.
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
/// Never moved: its slot token has never been seen on the wire.
const READ_ONLY: &str = "QuantumFluidCore";
const PET_ROWS: [&str; 5] = ["lasers", "generators", "gears", "protocols", "heat"];
const DRONE_ROWS: [&str; 2] = ["default", "design"];
/// Moves at least this far apart, as a run paces them.
const PACE: Ms = 400;
/// The CPUs that buy ammo by themselves, and what each can buy: the ammo-buy CPU the shop's laser
/// ammo, the rocket-buy CPU its rockets.
const BUY_CPUS: [(&str, &[&str]); 2] = [
    (
        "equipment_extra_cpu_alb-x",
        &[
            "ammunition_laser_lcb-10",
            "ammunition_laser_mcb-25",
            "ammunition_laser_mcb-50",
            "ammunition_laser_ucb-100",
            "ammunition_laser_sab-50",
            "ammunition_laser_rsb-75",
        ],
    ),
    (
        "equipment_extra_cpu_rb-x",
        &[
            "ammunition_rocket_r-310",
            "ammunition_rocket_plt-2026",
            "ammunition_rocket_plt-2021",
            "ammunition_rocket_plt-3030",
        ],
    ),
];

/// The ammo a CPU of this loot id can be set to buy; none: not such a CPU.
fn buys(loot: &str) -> Option<&'static [&'static str]> {
    (BUY_CPUS.iter())
        .find(|(cpu, _)| cpu.eq_ignore_ascii_case(loot))
        .map(|(_, ammo)| *ammo)
}

/// A buy CPU's menu: each ammo it can buy, the one set off.
fn ammo_menu(item: i64, loot: &str, set: &str) -> Vec<crate::api::Act> {
    (buys(loot).unwrap_or_default().iter())
        .map(|ammo| {
            let action = EquipmentAction::EquipmentCpuAmmo {
                item,
                ammo: (*ammo).into(),
            };
            let mut act = menu(&format!("Buy {}", item_name(ammo)), action);
            if ammo.eq_ignore_ascii_case(set) {
                act.disabled = Some("set".into());
            }
            act
        })
        .collect()
}

fn on_of(place: EquipPlace, drone: i32) -> On {
    match place {
        EquipPlace::Ship => On::Ship,
        EquipPlace::Pet => On::Pet,
        EquipPlace::Drone => On::Drone(drone),
    }
}

fn place_of(on: On) -> (EquipPlace, i32) {
    match on {
        On::Ship => (EquipPlace::Ship, 0),
        On::Pet => (EquipPlace::Pet, 0),
        On::Drone(id) => (EquipPlace::Drone, id),
    }
}

/// The row's token as the moves name it; none: no such row there.
fn row_token(on: On, row: &str) -> Option<&'static str> {
    match on {
        On::Ship => SHIP_ROWS.iter().map(|(r, _)| *r).find(|r| *r == row),
        On::Pet => PET_ROWS.into_iter().find(|r| *r == row),
        On::Drone(_) => DRONE_ROWS.into_iter().find(|r| *r == row),
    }
}

fn row_of(fit: &Fit, on: On, row: &str) -> Vec<i64> {
    let list = match on {
        On::Ship => fit.ship.get(row),
        On::Pet => fit.pet.get(row),
        On::Drone(id) => fit.drones.get(&(id, row_token(on, row).unwrap_or(""))),
    };
    list.cloned().unwrap_or_default()
}

/// Every item a config wears: the ship's, the P.E.T.'s and the drones'.
fn worn(fit: &Fit) -> BTreeSet<i64> {
    (fit.ship
        .values()
        .chain(fit.pet.values())
        .chain(fit.drones.values()))
    .flatten()
    .copied()
    .collect()
}

/// The drones, by position (as the fit lists them, else its rows').
fn drones(world: &World, eq: &Equipment) -> Vec<i32> {
    let mut list = world.drones.clone();
    for c in &eq.configs {
        for (id, _) in c.drones.keys() {
            if !list.contains(id) {
                list.push(*id);
            }
        }
    }
    list
}

/// The items free for config `config` (0 or 1): this ship's or no ship's, not worn in it.
fn free<'a>(
    world: &'a World,
    eq: &'a Equipment,
    config: usize,
) -> impl Iterator<Item = (i64, &'a str, i32)> {
    let worn = worn(&eq.configs[config]);
    (world.inventory.iter())
        .filter(move |(id, i)| (i.hangar == 0 || i.hangar == eq.hangar) && !worn.contains(id))
        .map(|(id, i)| (*id, i.loot.as_str(), i.level))
}

/// A row's slots: as the hull, drone or P.E.T. says, at least what it holds.
fn row_slots(world: &World, eq: &Equipment, config: usize, on: On, row: &str) -> usize {
    let held = row_of(&eq.configs[config], on, row).len();
    slots(world, eq, config, on, row).unwrap_or(held).max(held)
}

fn level(level: i32) -> Option<String> {
    (level > 0).then(|| format!("L{}", display(level)))
}

/// A slot holding item `id`.
fn tile(world: &World, id: i64) -> Item {
    match world.inventory.get(&id) {
        Some(i) => Item {
            level: level(i.level),
            subtitle: (buys(&i.loot).is_some() && !i.attached_ammo.is_empty())
                .then(|| item_name(&i.attached_ammo)),
            ..Item::new(id, item_name(&i.loot)).of(&i.loot)
        },
        None => Item::new(id, format!("#{id}")),
    }
}

/// A move of `item` on a row, as the page's action.
fn move_action(config: usize, on: On, row: &str, item: i64, equip: bool) -> EquipmentAction {
    let (on, drone) = place_of(on);
    EquipmentAction::EquipmentMove {
        config: config as i32 + 1,
        on,
        drone,
        row: row.into(),
        item,
        equip,
    }
}

/// A row of config `config` as a strip: its slots, the fitted ones (each taken off from its
/// menu) then the empty ones; docked, the row's menu puts in what fits, one entry per item and
/// level.
fn strip(
    world: &World,
    eq: &Equipment,
    config: usize,
    (on, row): (On, &str),
    (key, title): (String, String),
    editable: bool,
) -> Option<Item> {
    let n = row_slots(world, eq, config, on, row);
    if n == 0 {
        return None;
    }
    let ids = row_of(&eq.configs[config], on, row);
    let editable = editable && row != READ_ONLY;
    let mut it = Item::new(&key, title).group((config + 1).to_string());
    it.tiles = (ids.iter())
        .map(|id| {
            let mut t = tile(world, *id);
            if editable {
                t.actions
                    .push(menu("Take off", move_action(config, on, row, *id, false)));
                if let Some(i) = world.inventory.get(id) {
                    t.actions.extend(ammo_menu(*id, &i.loot, &i.attached_ammo));
                }
            }
            t
        })
        .collect();
    for k in ids.len()..n {
        it.tiles.push(Item {
            empty: true,
            ..Item::new(format!("{key}|{k}"), "")
        });
    }
    if editable && ids.len() < n {
        let mut kinds: BTreeMap<(String, i32), (i64, usize)> = BTreeMap::new();
        for (id, loot, lvl) in free(world, eq, config).filter(|(_, l, _)| takes(on, row, l)) {
            kinds.entry((loot.to_owned(), lvl)).or_insert((id, 0)).1 += 1;
        }
        it.actions = (kinds.iter())
            .map(|((loot, lvl), (id, count))| {
                let mut label = item_name(loot);
                if let Some(l) = level(*lvl) {
                    label = format!("{label} {l}");
                }
                if *count > 1 {
                    label = format!("{label} ×{count}");
                }
                menu(&label, move_action(config, on, row, *id, true))
            })
            .collect();
    }
    Some(it)
}

/// The ship the page shows: the one picked, else the flown one.
pub(super) fn shown_ship(world: &World) -> Option<i64> {
    world.picked_ship().or_else(|| world.flown_ship())
}

/// The shown ship's fit, once read (the flown ship's: the last read, unless the roster says
/// it's another's).
pub(super) fn shown(world: &World) -> Option<&Equipment> {
    match world.picked_ship() {
        Some(ship) => world.other_fit.as_ref().filter(|e| e.ship == ship),
        None => {
            (world.equipment.as_ref()).filter(|e| world.flown_ship().is_none_or(|f| f == e.ship))
        }
    }
}

/// The roster's ships to pick from, the shown one on; none with one ship.
fn ship_pick(world: &World) -> Vec<Tab> {
    if world.hangar_ships.len() < 2 {
        return Vec::new();
    }
    let shown = shown_ship(world);
    (world.hangar_ships.iter())
        .map(|(id, loot, flown)| {
            let mut label = item_name(loot);
            if *flown {
                label = format!("{label} · flown");
            }
            let act = plain(&label, EquipmentAction::EquipmentShip { ship: *id });
            Tab {
                id: id.to_string(),
                label,
                on: shown == Some(*id),
                act: Some(act),
                switch: true,
            }
        })
        .collect()
}

/// The page's read: the shown ship's fit, by its Refresh.
pub(super) fn read(world: &World) -> Option<super::load::Load> {
    Some(super::load::Load {
        key: "fit".into(),
        action: EquipmentAction::EquipmentRefresh.into(),
        data: shown(world).map_or(super::load::Data::Missing, |e| {
            super::load::Data::At(e.at as i64)
        }),
    })
}

pub(super) fn equipment(page: &mut WindowPage, world: &World, context: &Context, now: Ms) {
    page.pick = ship_pick(world);
    let picked = world.picked_ship();
    let loot = match picked {
        Some(ship) => (world.hangar_ships.iter())
            .find(|(id, _, _)| *id == ship)
            .map(|(_, loot, _)| loot.clone()),
        None => (world.equipment.as_ref())
            .map(|e| e.loot.clone())
            .or_else(|| world.hero.as_ref().map(|h| h.ship_type.clone())),
    };
    let mut kpi = Kpi {
        icon: loot.as_deref().map(icon),
        ..Kpi::new("Ship", dash(loot.as_deref().map(item_name)))
    };
    if picked.is_some() {
        kpi = kpi.sub("not flown");
    }
    page.kpis.push(kpi);
    if context.auto_loadout {
        page.kpis.push(
            Kpi::new("Auto Loadout", "On")
                .sub("may change it back")
                .tone(Tone::Warn),
        );
    }
    let Some(e) = shown(world) else {
        page.state = loading("Reading the fit…", 4, Look::Tiles);
        return;
    };
    page.age = age("read", e.at, now);
    dock(page, world, now);
    if let Some((at, false, why)) = &world.equip_answer
        && world.seen.fit_changed.is_some_and(|c| *at >= c)
    {
        page.notice = Some(format!("Refused: {why}"));
    }
    let active = usize::from(e.active == 2);
    page.kpis
        .push(Kpi::new("Active config", e.active.to_string()).sub("of 2"));
    for (row, label) in [("lasers", "Lasers"), ("generators", "Generators")] {
        let fitted = row_of(&e.configs[active], On::Ship, row).len();
        let n = row_slots(world, e, active, On::Ship, row);
        page.kpis.push(Kpi::new(label, format!("{fitted} / {n}")));
    }
    let used = row_of(&e.configs[active], On::Ship, "extras").len();
    let all = e.extras[active];
    page.kpis.push(Kpi {
        hint: Some(format!("{used} / {all}")),
        value: None,
        bar: Some(fill(used as i64, all as i64, Tone::Run)),
        ..Kpi::new("Extras", "")
    });
    let editable = world.equip_ready;
    let (mut ship, mut drone_rows, mut pet) = (Vec::new(), Vec::new(), Vec::new());
    let drone_ids = drones(world, e);
    for config in 0..2 {
        let c = config + 1;
        for (row, label) in SHIP_ROWS {
            let key = (format!("{c}|ship|{row}"), label.to_owned());
            ship.extend(strip(world, e, config, (On::Ship, row), key, editable));
        }
        for (k, id) in drone_ids.iter().enumerate() {
            let kind = (world.drone_kinds.get(id)).map_or_else(String::new, |k| item_name(k));
            let name = format!("{} {}", capital(&kind.to_lowercase()), k + 1);
            for row in DRONE_ROWS {
                let title = if row == "design" {
                    format!("{name} design")
                } else {
                    name.clone()
                };
                let key = (format!("{c}|drone|{id}|{row}"), title.trim().to_owned());
                drone_rows.extend(strip(
                    world,
                    e,
                    config,
                    (On::Drone(*id), row),
                    key,
                    editable,
                ));
            }
        }
        for row in PET_ROWS {
            let key = (format!("{c}|pet|{row}"), capital(row));
            pet.extend(strip(world, e, config, (On::Pet, row), key, editable));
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
    page.sections.push(
        Section::new("Drones", Layout::Strips, drone_rows, "No drones").count(drone_ids.len()),
    );
    page.sections
        .push(Section::new("P.E.T.", Layout::Strips, pet, "No P.E.T."));
    // Spare: worn in neither config; a buy CPU on its own, with the ammo it buys.
    let worn: BTreeSet<i64> = e.configs.iter().flat_map(worn).collect();
    let mut spare: BTreeMap<&str, i64> = BTreeMap::new();
    let mut cpus = Vec::new();
    for (id, i) in &world.inventory {
        if (i.hangar == 0 || i.hangar == e.hangar) && !worn.contains(id) {
            if buys(&i.loot).is_some() {
                cpus.push((*id, i));
            } else {
                *spare.entry(&i.loot).or_default() += i.amount.max(1);
            }
        }
    }
    let mut rows = (spare.iter())
        .map(|(loot, amount)| {
            Item::new(loot, item_name(loot)).of(loot).cells(vec![
                Cell::text(item_name(loot)).of(loot),
                Cell::text(thousands(*amount)),
            ])
        })
        .collect::<Vec<_>>();
    for (id, i) in cpus {
        let name = match i.attached_ammo.as_str() {
            "" => item_name(&i.loot),
            ammo => format!("{} · {}", item_name(&i.loot), item_name(ammo)),
        };
        let mut row = Item::new(format!("cpu|{id}"), item_name(&i.loot))
            .of(&i.loot)
            .cells(vec![Cell::text(name).of(&i.loot), Cell::text("1")]);
        if editable {
            row.actions = ammo_menu(id, &i.loot, &i.attached_ammo);
        }
        rows.push(row);
    }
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

/// The dock: undocked, read only and the way there; a stay asked for, how it stands and its end.
fn dock(page: &mut WindowPage, world: &World, now: Ms) {
    let stay = match world.by_hand {
        Some(ByHand::Dock { until, .. }) => Some(until),
        _ => None,
    };
    match (world.equip_ready, stay) {
        (_, Some(Some(until))) => {
            let left = until.saturating_sub(now).div_ceil(1000);
            page.chip = Some(chip(format!("At the dock · {left} s"), Tone::Run));
            page.actions
                .push(plain("Done", EquipmentAction::EquipmentUndock));
        }
        (_, Some(None)) => {
            page.chip = Some(chip("Flying to the dock", Tone::Run));
            page.actions
                .push(plain("Cancel", EquipmentAction::EquipmentUndock));
        }
        (false, None) => {
            page.chip = Some(chip("Read only · dock to change", Tone::Mute));
            page.actions
                .push(primary("Fly to dock", EquipmentAction::EquipmentDock));
        }
        (true, None) => {}
    }
}

/// [`super::act_at`] for these actions.
pub(super) fn act(
    action: EquipmentAction,
    world: &mut World,
    now: Ms,
    orders: &mut Orders,
) -> Result<(), String> {
    use EquipmentAction as A;
    match action {
        A::EquipmentRefresh => {
            ask_fit(world, now, orders);
        }
        A::EquipmentShip { ship } => {
            if !world.hangar_ships.iter().any(|(id, _, _)| *id == ship) {
                return Err("Not a ship of this account".into());
            }
            world.seen.fit_ship = (world.flown_ship() != Some(ship)).then_some(ship);
            if world.other_fit.as_ref().is_some_and(|e| e.ship != ship) {
                world.other_fit = None;
            }
            ask_fit(world, now, orders);
        }
        A::EquipmentDock => {
            if world.hero.is_none() {
                return Err("Not on a map".into());
            }
            world.by_hand = Some(ByHand::dock(now, world.equip_ready));
        }
        A::EquipmentUndock => {
            if matches!(world.by_hand, Some(ByHand::Dock { .. })) {
                world.by_hand = None;
            }
        }
        A::EquipmentMove {
            config,
            on,
            drone,
            row,
            item,
            equip,
        } => {
            let order = check_move(world, (config, on, drone), &row, item, equip, now)?;
            orders.equip.push(order);
            changed(world, now);
        }
        A::EquipmentCpuAmmo { item, ammo } => {
            let order = check_ammo(world, item, &ammo, now)?;
            orders.equip.push(order);
            changed(world, now);
        }
        A::EquipmentSellDrone { drone } => {
            let order = check_sale(world, drone, now)?;
            let kind = world.drone_kinds.get(&drone).cloned().unwrap_or_default();
            tracing::info!("hangar: selling drone {drone} ({kind})");
            orders.equip.push(order);
            changed(world, now);
        }
    }
    Ok(())
}

/// The drone sale asked for, as the game takes it: docked, the fit read, a drone of the
/// account with nothing on it in either config.
fn check_sale(world: &World, drone: i32, now: Ms) -> Result<EquipOrder, String> {
    if !world.equip_ready {
        return Err("Dock first: Fly to dock".into());
    }
    let eq = shown(world).ok_or("Fit not read yet")?;
    if !world.drone_kinds.contains_key(&drone) && !drones(world, eq).contains(&drone) {
        return Err("Not a drone of this account".into());
    }
    let fitted = (eq.configs.iter()).any(|c| {
        DRONE_ROWS
            .iter()
            .any(|row| !row_of(c, On::Drone(drone), row).is_empty())
    });
    if fitted {
        return Err("Take its items off first, in both configs".into());
    }
    if world.seen.fit_changed.is_some_and(|at| now < at + PACE) {
        return Err("Too fast".into());
    }
    Ok(EquipOrder::SellDrone(drone))
}

/// A change sent: its answer watched, the fit read again, and a stay at the dock lasting a while
/// from it.
fn changed(world: &mut World, now: Ms) {
    world.seen.fit_changed = Some(now);
    if let Some(ByHand::Dock { asked, .. }) = world.by_hand {
        world.by_hand = Some(ByHand::Dock {
            asked,
            until: Some(now + DOCK_HOLD),
        });
    }
}

/// The ammo a buy CPU is set to, as the game takes it: docked, the CPU the shown ship's or no
/// ship's, the ammo one it buys.
fn check_ammo(world: &World, item: i64, ammo: &str, now: Ms) -> Result<EquipOrder, String> {
    if !world.equip_ready {
        return Err("Dock first: Fly to dock".into());
    }
    let eq = shown(world).ok_or("Fit not read yet")?;
    let cpu = (world.inventory.get(&item))
        .filter(|i| i.hangar == 0 || i.hangar == eq.hangar)
        .ok_or("Not in the inventory any more")?;
    let can = buys(&cpu.loot).ok_or("Not an ammo-buy CPU")?;
    let ammo = (can.iter())
        .find(|a| a.eq_ignore_ascii_case(ammo))
        .ok_or("That CPU can't buy it")?;
    if world.seen.fit_changed.is_some_and(|at| now < at + PACE) {
        return Err("Too fast".into());
    }
    Ok(EquipOrder::CpuAmmo {
        item,
        ammo: (*ammo).into(),
    })
}

/// The roster and the shown ship's fit asked for: where the ship is, the game answers.
pub(super) fn ask_fit(world: &mut World, now: Ms, orders: &mut Orders) {
    world.seen.fit_asked = Some(now);
    orders.equip.push(EquipOrder::List);
    if let Some(ship) = shown_ship(world) {
        orders.equip.push(EquipOrder::Fetch(ship));
    }
}

/// The move asked for, as the game takes it: docked, the fit read, the row there, the item free
/// for it with a slot open (or in it, to take off).
fn check_move(
    world: &World,
    (config, place, drone): (i32, EquipPlace, i32),
    row: &str,
    item: i64,
    equip: bool,
    now: Ms,
) -> Result<EquipOrder, String> {
    if !world.equip_ready {
        return Err("Dock first: Fly to dock".into());
    }
    let eq = shown(world).ok_or("Fit not read yet")?;
    let config = match config {
        1 | 2 => config as usize - 1,
        _ => return Err("No such config".into()),
    };
    let on = on_of(place, drone);
    let token = row_token(on, row)
        .filter(|r| *r != READ_ONLY)
        .ok_or("That row can't be changed")?;
    if let On::Drone(id) = on
        && !drones(world, eq).contains(&id)
    {
        return Err("No such drone".into());
    }
    if world.seen.fit_changed.is_some_and(|at| now < at + PACE) {
        return Err("Too fast".into());
    }
    let held = row_of(&eq.configs[config], on, token);
    if equip {
        let loot = (world.inventory.get(&item))
            .filter(|i| i.hangar == 0 || i.hangar == eq.hangar)
            .map(|i| i.loot.as_str())
            .ok_or("Not in the inventory any more")?;
        if worn(&eq.configs[config]).contains(&item) {
            return Err("Already fitted in this config".into());
        }
        if !takes(on, token, loot) {
            return Err("Doesn't go in that row".into());
        }
        if held.len() >= row_slots(world, eq, config, on, token) {
            return Err("No free slot".into());
        }
    } else if !held.contains(&item) {
        return Err("Not fitted there any more".into());
    }
    Ok(move_order(eq, config, on, token, equip, vec![item]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ActStyle, GameWindow, Run, WindowAction};
    use crate::game::behaviours::auto_loadout::Move;
    use crate::game::windows::testing::*;
    use crate::game::windows::{act_at, fetch_fit, view};
    use crate::game::world::Item as Owned;

    const HANGAR: i64 = 55;

    fn owned(world: &mut World, id: i64, loot: &str, hangar: i64) {
        world.inventory.insert(
            id,
            Owned {
                loot: loot.into(),
                amount: 1,
                level: 0,
                hangar,
                attached_ammo: String::new(),
            },
        );
    }

    /// A Goliath (15 lasers, 15 generators by its hull) with one laser fitted in config 1 and
    /// two spare lasers and a gear; a drone of one slot and a design; a P.E.T. of 2 lasers.
    fn fitted() -> World {
        let mut world = World::default();
        let mut eq = Equipment {
            ship: 9,
            hangar: HANGAR,
            loot: "ship_goliath".into(),
            active: 1,
            extras: [2, 2],
            at: 1000,
            ..Equipment::default()
        };
        eq.configs[0].ship.insert("lasers", vec![1]);
        eq.configs[0].drones.insert((70, "default"), vec![]);
        eq.configs[0].drones.insert((70, "design"), vec![]);
        world.equipment = Some(eq);
        world.drones = vec![70];
        world.drone_kinds.insert(70, "drone_flax".into());
        world.pet_slots.insert("lasers", 2);
        owned(&mut world, 1, "equipment_weapon_laser_lf-4", HANGAR);
        owned(&mut world, 2, "equipment_weapon_laser_lf-4", 0);
        owned(&mut world, 3, "equipment_weapon_laser_lf-4", 0);
        owned(&mut world, 4, "equipment_petgear_g-al1", 0);
        owned(&mut world, 5, "drone_designs_drone-goliath-helios", 0);
        owned(&mut world, 6, "equipment_weapon_laser_lf-4", 77);
        world.hangar_ships = vec![(9, "ship_goliath".into(), true)];
        world
    }

    fn page(world: &World, auto_loadout: bool) -> crate::api::WindowView {
        let context = Context {
            auto_loadout,
            ..context()
        };
        view(GameWindow::Equipment, world, None, &context, 2000)
    }

    fn mv(config: i32, on: EquipPlace, drone: i32, row: &str, item: i64, equip: bool) -> Move {
        Move {
            config,
            hangar: HANGAR,
            on: match on {
                EquipPlace::Ship => "ship",
                EquipPlace::Pet => "pet",
                EquipPlace::Drone => "drone",
            },
            drone,
            row: row_token(on_of(on, drone), row).unwrap(),
            equip,
            items: vec![item],
        }
    }

    fn sent(
        world: &mut World,
        action: EquipmentAction,
        now: Ms,
    ) -> Result<Vec<EquipOrder>, String> {
        act_at(action, world, now).map(|o| o.equip)
    }

    #[test]
    fn a_drone_is_sold_docked_and_only_with_nothing_on_it() {
        let mut world = fitted();
        let sell = |drone| EquipmentAction::EquipmentSellDrone { drone };
        assert_eq!(
            sent(&mut world, sell(70), 0).unwrap_err(),
            "Dock first: Fly to dock"
        );
        world.equip_ready = true;
        assert_eq!(
            sent(&mut world, sell(71), 0).unwrap_err(),
            "Not a drone of this account"
        );
        // A laser on it in config 2: it would go with it.
        let eq = world.equipment.as_mut().unwrap();
        eq.configs[1].drones.insert((70, "default"), vec![2]);
        assert_eq!(
            sent(&mut world, sell(70), 0).unwrap_err(),
            "Take its items off first, in both configs"
        );
        let eq = world.equipment.as_mut().unwrap();
        eq.configs[1].drones.insert((70, "default"), vec![]);
        assert_eq!(
            sent(&mut world, sell(70), 0),
            Ok(vec![EquipOrder::SellDrone(70)])
        );
    }

    #[test]
    fn every_slot_of_each_row_shows_the_empty_ones_too() {
        let world = fitted();
        let v = page(&world, false);
        let lasers = item(&v, "1|ship|lasers");
        assert_eq!(lasers.tiles.len(), 15);
        assert_eq!(lasers.tiles[0].title, "LF-4");
        assert!(lasers.tiles[1..].iter().all(|t| t.empty));
        // The extras as the config says; config 2 has its rows too.
        assert_eq!(item(&v, "1|ship|extras").tiles.len(), 2);
        assert_eq!(item(&v, "2|ship|lasers").tiles.len(), 15);
        assert_eq!(item(&v, "2|ship|lasers").group.as_deref(), Some("2"));
        // The drone's slot and its design; the P.E.T.'s lasers, not its rows without slots.
        assert_eq!(item(&v, "1|drone|70|default").tiles.len(), 1);
        assert_eq!(item(&v, "1|drone|70|design").tiles.len(), 1);
        assert_eq!(item(&v, "1|pet|lasers").tiles.len(), 2);
        assert!(items(&v).all(|i| i.key != "1|pet|gears"));
        assert_eq!(kpi(&v, "Lasers").as_deref(), Some("1 / 15"));
    }

    #[test]
    fn undocked_the_fit_is_read_only_with_the_way_to_the_dock() {
        let mut world = fitted();
        let v = page(&world, false);
        assert!(items(&v).all(|i| i.actions.is_empty()));
        assert!(
            items(&v)
                .flat_map(|i| &i.tiles)
                .all(|t| t.actions.is_empty())
        );
        assert_eq!(
            v.page.chip.as_ref().map(|c| c.text.as_str()),
            Some("Read only · dock to change")
        );
        let fly = v
            .page
            .actions
            .iter()
            .find(|a| a.label == "Fly to dock")
            .unwrap();
        assert!(matches!(
            &fly.run,
            Run::Window {
                action: WindowAction::Equipment(EquipmentAction::EquipmentDock)
            }
        ));
        // A move refused there.
        let put = move_action(0, On::Ship, "lasers", 2, true);
        assert_eq!(
            sent(&mut world, put, 0).unwrap_err(),
            "Dock first: Fly to dock"
        );
    }

    #[test]
    fn docked_a_free_slot_offers_what_fits_and_a_fitted_item_comes_off() {
        let mut world = fitted();
        world.equip_ready = true;
        let v = page(&world, false);
        let lasers = item(&v, "1|ship|lasers");
        // The two spare LF-4s as one entry: not the one fitted, nor another ship's.
        let labels: Vec<_> = lasers.actions.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["LF-4 ×2"]);
        assert_eq!(lasers.actions[0].style, ActStyle::Menu);
        assert_eq!(lasers.tiles[0].actions[0].label, "Take off");
        // In config 2 the one fitted in config 1 is free too.
        assert_eq!(item(&v, "2|ship|lasers").actions[0].label, "LF-4 ×3");
        assert_eq!(item(&v, "1|pet|lasers").actions[0].label, "LF-4 ×2");
        assert_eq!(
            item(&v, "1|drone|70|design").actions[0].label,
            "DRONE-GOLIATH-HELIOS"
        );
        // The fluid core never changes.
        let core = item(&v, "1|ship|QuantumFluidCore");
        assert!(core.actions.is_empty() && core.tiles.len() == 2);

        let put = move_action(0, On::Ship, "lasers", 2, true);
        assert_eq!(
            sent(&mut world, put.clone(), 5000).unwrap(),
            [EquipOrder::Move(mv(
                1,
                EquipPlace::Ship,
                0,
                "lasers",
                2,
                true
            ))]
        );
        assert_eq!(sent(&mut world, put, 5100).unwrap_err(), "Too fast");
        let off = move_action(0, On::Ship, "lasers", 1, false);
        assert_eq!(
            sent(&mut world, off, 6000).unwrap(),
            [EquipOrder::Move(mv(
                1,
                EquipPlace::Ship,
                0,
                "lasers",
                1,
                false
            ))]
        );
        let design = move_action(0, On::Drone(70), "design", 5, true);
        assert_eq!(
            sent(&mut world, design, 7000).unwrap(),
            [EquipOrder::Move(mv(
                1,
                EquipPlace::Drone,
                70,
                "design",
                5,
                true
            ))]
        );
        // What doesn't go there, isn't free, or has no slot left.
        let gear = move_action(0, On::Ship, "lasers", 4, true);
        assert_eq!(
            sent(&mut world, gear, 8000).unwrap_err(),
            "Doesn't go in that row"
        );
        let other_ship = move_action(0, On::Ship, "lasers", 6, true);
        assert_eq!(
            sent(&mut world, other_ship, 9000).unwrap_err(),
            "Not in the inventory any more"
        );
        let fitted = move_action(0, On::Pet, "lasers", 1, true);
        assert_eq!(
            sent(&mut world, fitted, 10_000).unwrap_err(),
            "Already fitted in this config"
        );
        let eq = world.equipment.as_mut().unwrap();
        eq.configs[0].pet.insert("lasers", vec![2, 3]);
        owned(&mut world, 8, "equipment_weapon_laser_lf-4", 0);
        let full = move_action(0, On::Pet, "lasers", 8, true);
        assert_eq!(sent(&mut world, full, 11_000).unwrap_err(), "No free slot");
    }

    #[test]
    fn after_a_change_the_fit_is_read_again_and_a_refusal_shown() {
        let mut world = fitted();
        world.equip_ready = true;
        // Read when the page opens, wherever the ship is.
        let orders = fetch_fit(&mut world, 2000).unwrap();
        assert_eq!(orders.equip, [EquipOrder::List, EquipOrder::Fetch(9)]);
        assert_eq!(fetch_fit(&mut world, 3000), None);
        sent(
            &mut world,
            move_action(0, On::Ship, "lasers", 2, true),
            4000,
        )
        .unwrap();
        // Shortly after the move, the fit asked for again until a newer one came.
        assert_eq!(fetch_fit(&mut world, 4200), None);
        let orders = fetch_fit(&mut world, 4800).unwrap();
        assert_eq!(orders.equip, [EquipOrder::Fetch(9)]);
        world.equipment.as_mut().unwrap().at = 5000;
        assert_eq!(fetch_fit(&mut world, 7000), None);
        world.equip_answer = Some((4500, false, "error_can_not_equip_to_slot".into()));
        let v = page(&world, false);
        assert_eq!(
            v.page.notice.as_deref(),
            Some("Refused: error_can_not_equip_to_slot")
        );
    }

    #[test]
    fn another_ship_is_picked_read_apart_and_changed_by_its_hangar() {
        use orbiter_protocol::{HangarShipEquipmentCommand, HangarShipEquipmentMsg, Message};
        let mut world = fitted();
        world.equip_ready = true;
        world
            .hangar_ships
            .push((12, "ship_vengeance".into(), false));
        let v = page(&world, false);
        let picks: Vec<_> = (v.page.pick.iter())
            .map(|t| (t.label.as_str(), t.on))
            .collect();
        assert_eq!(picks, [("GOLIATH · flown", true), ("VENGEANCE", false)]);

        let pick = EquipmentAction::EquipmentShip { ship: 12 };
        assert_eq!(
            sent(&mut world, pick, 3000).unwrap(),
            [EquipOrder::List, EquipOrder::Fetch(12)]
        );
        let v = page(&world, false);
        assert!(v.page.state != crate::api::PageState::Ready);
        assert_eq!(v.page.kpis[0].sub.as_deref(), Some("not flown"));
        // Its fit comes apart from the flown ship's, which Auto Loadout plans on.
        let answer = HangarShipEquipmentCommand {
            shipId: 12,
            hangarId: 77,
            lootId: "ship_vengeance".into(),
            currentConfigId: 1,
            shipConfigs: vec![Some(Box::new(HangarShipEquipmentMsg {
                setId: 1,
                laser: vec![6],
                ..Default::default()
            }))],
            ..Default::default()
        };
        world.apply(&Message::HangarShipEquipmentCommand(answer.clone()), 3500);
        assert_eq!(world.equipment.as_ref().map(|e| e.ship), Some(9));
        assert_eq!(world.fit_of(12).map(|e| e.hangar), Some(77));
        // Read again while not picked (Auto Loadout looking for items it holds): still apart,
        // the flown ship's fit kept.
        let picked = world.seen.fit_ship.take();
        world.apply(&Message::HangarShipEquipmentCommand(answer), 3600);
        assert_eq!(world.equipment.as_ref().map(|e| e.ship), Some(9));
        world.seen.fit_ship = picked;
        let v = page(&world, false);
        assert_eq!(v.page.state, crate::api::PageState::Ready);
        let lasers = item(&v, "1|ship|lasers");
        assert_eq!(lasers.tiles[0].title, "LF-4");
        // The account's free items fit it; the flown ship's own don't.
        let labels: Vec<_> = lasers.actions.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["LF-4 ×2"]);
        let put = move_action(0, On::Ship, "lasers", 2, true);
        let mut moved = mv(1, EquipPlace::Ship, 0, "lasers", 2, true);
        moved.hangar = 77;
        assert_eq!(
            sent(&mut world, put, 5000).unwrap(),
            [EquipOrder::Move(moved)]
        );
        let taken = move_action(0, On::Ship, "lasers", 1, true);
        assert_eq!(
            sent(&mut world, taken, 6000).unwrap_err(),
            "Not in the inventory any more"
        );
        // After the change, its fit is read again.
        assert_eq!(
            fetch_fit(&mut world, 6000).map(|o| o.equip),
            Some(vec![EquipOrder::List, EquipOrder::Fetch(12)])
        );

        // The flown ship picked again: its own fit.
        let back = EquipmentAction::EquipmentShip { ship: 9 };
        assert_eq!(
            sent(&mut world, back, 7000).unwrap(),
            [EquipOrder::List, EquipOrder::Fetch(9)]
        );
        assert_eq!(world.picked_ship(), None);
        let v = page(&world, false);
        assert_eq!(item(&v, "1|ship|lasers").tiles[0].title, "LF-4");
        let none = EquipmentAction::EquipmentShip { ship: 99 };
        assert!(sent(&mut world, none, 8000).is_err());
    }

    #[test]
    fn fly_to_dock_stays_a_minute_from_the_last_change_and_warns_of_auto_loadout() {
        let mut world = fitted();
        assert_eq!(
            kpi(&page(&world, true), "Auto Loadout").as_deref(),
            Some("On")
        );
        assert_eq!(kpi(&page(&world, false), "Auto Loadout"), None);
        assert!(sent(&mut world, EquipmentAction::EquipmentDock, 1000).is_err());
        world.apply(
            &orbiter_protocol::Message::ShipInitializationCommand(
                orbiter_protocol::ShipInitializationCommand {
                    mapId: 1,
                    ..Default::default()
                },
            ),
            0,
        );
        sent(&mut world, EquipmentAction::EquipmentDock, 1000).unwrap();
        assert_eq!(
            world.by_hand,
            Some(ByHand::Dock {
                asked: 1000,
                until: None
            })
        );
        let v = page(&world, false);
        assert_eq!(
            v.page.chip.as_ref().map(|c| c.text.as_str()),
            Some("Flying to the dock")
        );
        // Docked and held: a change holds it on.
        world.equip_ready = true;
        world.by_hand = Some(ByHand::Dock {
            asked: 1000,
            until: Some(30_000),
        });
        sent(
            &mut world,
            move_action(0, On::Ship, "lasers", 2, true),
            20_000,
        )
        .unwrap();
        assert_eq!(
            world.by_hand,
            Some(ByHand::Dock {
                asked: 1000,
                until: Some(80_000)
            })
        );
        sent(&mut world, EquipmentAction::EquipmentUndock, 21_000).unwrap();
        assert_eq!(world.by_hand, None);
    }

    /// The hangar's item list with these items: id, loot id, the ammo set.
    fn hangar_list(world: &mut World, list: &[(i64, &str, &str)]) {
        use orbiter_protocol::{
            HangarShipEquipmentInventoryItem, HangarShipsCommand, InventoryItemPack, Message,
        };
        let items = (list.iter())
            .map(|&(id, loot, ammo)| {
                Some(Box::new(HangarShipEquipmentInventoryItem {
                    itemid: id,
                    lootId: loot.into(),
                    attachedAmmo: ammo.into(),
                    itemCount: 1,
                    ..Default::default()
                }))
            })
            .collect();
        world.apply(
            &Message::HangarShipsCommand(HangarShipsCommand {
                items: vec![Some(Box::new(InventoryItemPack { items }))],
                ..Default::default()
            }),
            0,
        );
    }

    fn answer(world: &mut World, cpu: i64, ammo: &str, result: i32, why: &str, now: Ms) {
        use orbiter_protocol::{BaseStackCommand, HangarShipAutoBuyCpuAmmoCommand, Message};
        let answer = HangarShipAutoBuyCpuAmmoCommand {
            ammoLootId: ammo.into(),
            cpuItemId: cpu,
            errorMessage: (!why.is_empty()).then(|| {
                Box::new(BaseStackCommand {
                    stringBasekey: why.into(),
                    ..Default::default()
                })
            }),
            result,
        };
        world.apply(&Message::HangarShipAutoBuyCpuAmmoCommand(answer), now);
    }

    const ALB: &str = "equipment_extra_cpu_alb-x";
    const RB: &str = "equipment_extra_cpu_rb-x";
    const UCB: &str = "ammunition_laser_ucb-100";

    #[test]
    fn the_ammo_a_cpu_buys_comes_with_the_item_list_and_its_answer() {
        use orbiter_protocol::{InventoryItemModule, Message, UserInventoryModule};
        let mut world = World::default();
        owned(&mut world, 20, ALB, 0);
        hangar_list(&mut world, &[(20, ALB, UCB), (21, RB, "")]);
        assert_eq!(world.inventory[&20].attached_ammo, UCB);
        assert_eq!(world.inventory[&21].attached_ammo, "");
        // The inventory's list doesn't carry it: it stays.
        let inventory = UserInventoryModule {
            inventoryItemModules: vec![Some(Box::new(InventoryItemModule {
                itemId: 20,
                lootId: ALB.into(),
                amount: 1,
                ..Default::default()
            }))],
            ..Default::default()
        };
        world.apply(&Message::UserInventoryModule(inventory), 10);
        assert_eq!(world.inventory[&20].attached_ammo, UCB);
        // Set: the CPU buys the new one; refused: it stays, and why is said.
        answer(&mut world, 20, "ammunition_laser_mcb-50", 1, "", 100);
        assert_eq!(
            world.inventory[&20].attached_ammo,
            "ammunition_laser_mcb-50"
        );
        assert_eq!(world.equip_answer_since(100), Some((true, "")));
        answer(&mut world, 20, UCB, 0, "error_not_enough_slots", 200);
        assert_eq!(
            world.inventory[&20].attached_ammo,
            "ammunition_laser_mcb-50"
        );
        assert_eq!(
            world.equip_answer_since(200),
            Some((false, "error_not_enough_slots"))
        );
    }

    #[test]
    fn a_buy_cpu_shows_its_ammo_and_docked_its_menu_sets_it() {
        let mut world = fitted();
        owned(&mut world, 20, ALB, HANGAR);
        owned(&mut world, 21, RB, 0);
        owned(&mut world, 22, "equipment_extra_cpu_arol-x", 0);
        world.inventory.get_mut(&20).unwrap().attached_ammo = UCB.into();
        let eq = world.equipment.as_mut().unwrap();
        eq.configs[0].ship.insert("extras", vec![20]);
        // Read only undocked: the ammo shown, nothing to pick.
        let v = page(&world, false);
        let cpu = &item(&v, "1|ship|extras").tiles[0];
        assert_eq!(cpu.subtitle.as_deref(), Some("UCB-100"));
        assert!(cpu.actions.is_empty());
        let spare = item(&v, "cpu|21");
        assert_eq!(spare.cells[0].text, "RB-X");
        assert!(spare.actions.is_empty());
        assert!(items(&v).all(|i| i.key != "cpu|22"));

        world.equip_ready = true;
        let v = page(&world, false);
        let cpu = &item(&v, "1|ship|extras").tiles[0];
        let labels: Vec<_> = cpu.actions.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(
            labels,
            [
                "Take off",
                "Buy LCB-10",
                "Buy MCB-25",
                "Buy MCB-50",
                "Buy UCB-100",
                "Buy SAB-50",
                "Buy RSB-75"
            ]
        );
        assert_eq!(cpu.actions[4].disabled.as_deref(), Some("set"));
        let rockets: Vec<_> = (item(&v, "cpu|21").actions.iter())
            .map(|a| a.label.as_str())
            .collect();
        assert_eq!(
            rockets,
            ["Buy R-310", "Buy PLT-2026", "Buy PLT-2021", "Buy PLT-3030"]
        );

        let set = |item: i64, ammo: &str| EquipmentAction::EquipmentCpuAmmo {
            item,
            ammo: ammo.into(),
        };
        assert_eq!(
            sent(&mut world, set(21, "ammunition_rocket_plt-2026"), 5000).unwrap(),
            [EquipOrder::CpuAmmo {
                item: 21,
                ammo: "ammunition_rocket_plt-2026".into()
            }]
        );
        assert_eq!(
            sent(&mut world, set(20, UCB), 5100).unwrap_err(),
            "Too fast"
        );
        assert_eq!(
            sent(&mut world, set(21, UCB), 6000).unwrap_err(),
            "That CPU can't buy it"
        );
        assert_eq!(
            sent(&mut world, set(22, UCB), 6000).unwrap_err(),
            "Not an ammo-buy CPU"
        );
        // Refused: the game's reason as the page's notice.
        answer(
            &mut world,
            21,
            "ammunition_rocket_plt-2026",
            0,
            "error_cpu",
            5500,
        );
        assert_eq!(
            page(&world, false).page.notice.as_deref(),
            Some("Refused: error_cpu")
        );
        world.equip_ready = false;
        assert_eq!(
            sent(&mut world, set(20, UCB), 9000).unwrap_err(),
            "Dock first: Fly to dock"
        );
    }
}
