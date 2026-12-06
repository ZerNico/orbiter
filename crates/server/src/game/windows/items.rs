//! The Hero Items and Inventory pages.

use std::collections::BTreeMap;

use super::parts::{chip, loading, primary, tabs_of};
use crate::api::Look;
use crate::api::{ClientAction, Item, Kpi, Layout, Section, Tone, WindowPage};
use crate::game::fmt::{capital, item_name, thousands};
use crate::game::world::World;

/// The item bar's groups, by the item's id.
fn bar_group(id: &str) -> &'static str {
    let parts: Vec<&str> = id.split('_').collect();
    match parts.as_slice() {
        ["ammunition", "laser", ..] => "Laser ammo",
        ["ammunition", "rocket" | "rocketlauncher", ..] => "Rockets",
        ["ammunition", "mine", ..] => "Mines",
        ["ammunition", "specialammo", ..] => "Special ammo",
        ["ammunition", ..] => "Ammo",
        ["tech", ..] => "Tech",
        ["ability", ..] => "Abilities",
        ["equipment", ..] => "Extras",
        ["drone", ..] => "Drone formations",
        ["ship", ..] => "Ship",
        _ => "Other",
    }
}

pub(super) fn hero_items(page: &mut WindowPage, world: &World) {
    if world.menu.is_empty() {
        page.state = loading("Waiting for the item bar…", 0, Look::Tiles);
        return;
    }
    let mut groups: Vec<(&str, Vec<Item>)> = Vec::new();
    for (id, m) in &world.menu {
        let usable = !m.blocked && m.available;
        let mut it = Item::new(id, item_name(id)).of(id);
        it.amount = (m.count > 0).then_some(m.count);
        it.selected = m.selected;
        it.faded = !usable;
        it.subtitle = Some(id.clone());
        it = it.act(
            primary("Use", ClientAction::UseItem { item: id.clone() })
                .off((!usable).then_some("Not available now")),
        );
        let g = bar_group(id);
        match groups.iter_mut().find(|(name, _)| *name == g) {
            Some((_, items)) => items.push(it),
            None => groups.push((g, vec![it])),
        }
    }
    for (title, items) in groups {
        let count = items.len();
        page.sections
            .push(Section::new(title, Layout::Tiles { small: false }, items, "").count(count));
    }
    page.foot = Some("Ringed: selected · faded: not available now · click: use".into());
}

/// The inventory's types, by an item's id.
fn item_type(loot: &str) -> &'static str {
    let parts: Vec<&str> = loot.split('_').collect();
    match parts.as_slice() {
        ["equipment", "weapon", ..] => "lasers",
        ["equipment", "generator", ..] => "generators",
        ["equipment", "extra", ..] => "extras",
        ["drone", ..] | ["equipment", "drone", ..] => "drones",
        ["resource", ..] => "resources",
        ["ammunition", ..] => "ammo",
        _ => "other",
    }
}

pub(super) fn inventory(page: &mut WindowPage, world: &World) {
    if world.inventory.is_empty() {
        page.state = loading("Reading the inventory…", 4, Look::Table);
        return;
    }
    let mut kinds: BTreeMap<&str, Vec<&crate::game::world::Item>> = BTreeMap::new();
    for i in world.inventory.values() {
        kinds.entry(&i.loot).or_default().push(i);
    }
    page.kpis
        .push(Kpi::new("Entries", world.inventory.len().to_string()));
    page.kpis.push(Kpi::new("Kinds", kinds.len().to_string()));
    page.kpis.push(Kpi::new(
        "Equipped",
        world
            .inventory
            .values()
            .filter(|i| i.hangar != 0)
            .count()
            .to_string(),
    ));
    if !world.booty_keys.is_empty() {
        page.kpis.push(Kpi {
            value: None,
            wide: true,
            chips: (world.booty_keys.iter())
                .map(|(k, v)| chip(format!("{} {v}", capital(k)), Tone::None))
                .collect(),
            ..Kpi::new("Booty keys", "")
        });
    }
    let tiles: Vec<Item> = (kinds.iter())
        .map(|(loot, copies)| {
            let amount: i64 = copies.iter().map(|i| i.amount.max(1)).sum();
            let equipped: i64 = (copies.iter())
                .filter(|i| i.hangar != 0)
                .map(|i| i.amount.max(1))
                .sum();
            let top = copies.iter().map(|i| i.level).max().unwrap_or(0);
            let mut levels: BTreeMap<std::cmp::Reverse<i32>, usize> = BTreeMap::new();
            for i in copies {
                *levels.entry(std::cmp::Reverse(i.level)).or_default() += 1;
            }
            let mut it = Item::new(loot, item_name(loot))
                .of(loot)
                .group(item_type(loot));
            it.amount = Some(amount);
            it.equipped = equipped > 0;
            if top > 0 {
                it.level = Some(format!(
                    "L{}",
                    crate::game::behaviours::upgrade::display(top)
                ));
            }
            it.subtitle = Some((*loot).to_owned());
            it.details = vec![
                ("Amount".into(), thousands(amount)),
                ("Spare".into(), thousands(amount - equipped)),
                ("Equipped".into(), thousands(equipped)),
            ];
            if levels.len() > 1 || top > 0 {
                it.details.push((
                    "Levels".into(),
                    (levels.iter())
                        .map(|(l, c)| {
                            format!("L{} ×{c}", crate::game::behaviours::upgrade::display(l.0))
                        })
                        .collect::<Vec<_>>()
                        .join(" · "),
                ));
            }
            it
        })
        .collect();
    let mut s = Section::new(
        "Items",
        Layout::Tiles { small: false },
        tiles,
        "Nothing here",
    );
    s.tabs = tabs_of(
        [
            "lasers",
            "generators",
            "extras",
            "drones",
            "ammo",
            "resources",
            "other",
        ]
        .into_iter()
        .filter(|t| s.items.iter().any(|i| i.group.as_deref() == Some(*t))),
    );
    s.filter = true;
    page.sections.push(s);
}
