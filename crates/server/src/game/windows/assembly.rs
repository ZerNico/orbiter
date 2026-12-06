//! The Assembly and Assembly Upgrade pages.

use std::collections::{BTreeMap, BTreeSet};

use super::parts::{
    cards, chip, choice, fill, go, number, plain, primary, table, tabs_of, toggle, uridium, wait,
};
use crate::api::{AssemblyAction, Cell, Item, Kpi, Line, Section, Tone, WindowPage};
use crate::game::behaviours::assembly::AssemblyOrder;
use crate::game::bot::Orders;
use crate::game::fmt::{capital, item_name, thousands};
use crate::game::world::Recipe as R;
use crate::game::world::{Recipe, World};

/// The category the client's assembly files a recipe under, by what it makes.
fn recipe_category(recipe: &str) -> &'static str {
    let product = crate::game::behaviours::assembly::produces(recipe).unwrap_or_default();
    let of = if product.is_empty() { recipe } else { &product };
    let parts: Vec<&str> = of.split('_').collect();
    match parts.as_slice() {
        ["booster", ..] => "boosters",
        ["ammunition", ..] => "ammunition",
        ["drone", ..] | ["equipment", "drone", ..] => "drones",
        ["equipment", "weapon", ..] => "weapons",
        ["equipment", "generator", ..] => "generators",
        ["ship", ..] => "ships and designs",
        ["equipment", "petgear", ..] | ["pet", ..] => "pet",
        ["module", ..] => "modules",
        ["tech", ..] => "techs",
        _ => "extras",
    }
}

pub(super) fn assembly(page: &mut WindowPage, world: &World) {
    use crate::game::behaviours::assembly::{card, produces};
    let ready = world.recipes.values().filter(|s| **s == R::Ready).count();
    page.actions
        .push(plain("Refresh", AssemblyAction::AssemblyRefresh));
    page.actions.push(
        go(
            &format!("Collect all · {ready}"),
            AssemblyAction::AssemblyCollectAll,
        )
        .off((ready == 0).then_some("Nothing ready")),
    );
    if world.recipes.is_empty() {
        page.waiting = wait(
            "Reading the recipes…",
            Some(primary("Refresh", AssemblyAction::AssemblyRefresh)),
        );
        return;
    }
    let loaded = !world.inventory.is_empty();
    let rank = |s: &R| match s {
        R::Ready => 0,
        R::Building => 1,
        R::Available => 2,
        R::Unavailable => 3,
    };
    let mut recipes: Vec<(&String, &R)> = world.recipes.iter().collect();
    recipes.sort_by_key(|(recipe, s)| (rank(s), recipe_category(recipe), item_name(recipe)));
    let mut open = Vec::new();
    let mut locked = Vec::new();
    for (recipe, status) in recipes {
        let category = recipe_category(recipe);
        let loot = produces(recipe).unwrap_or_else(|| recipe.clone());
        let building = world.recipe_builds.get(recipe).map_or(0, |b| b.0);
        let title = if building > 1 {
            format!("{} ×{}", item_name(&loot), thousands(building))
        } else {
            item_name(&loot)
        };
        let mut it = Item::new(recipe, title).of(&loot).group(category);
        match status {
            R::Ready => {
                it = it
                    .sub(capital(category))
                    .tone(Tone::Ok)
                    .chip("Ready", Tone::Ok)
                    .act(go(
                        "Collect",
                        AssemblyAction::AssemblyCollect {
                            recipe: recipe.clone(),
                        },
                    ));
            }
            R::Building => {
                it = it
                    .sub(capital(category))
                    .tone(Tone::Run)
                    .chip("Building", Tone::Run);
            }
            R::Unavailable => {
                locked.push(it.sub(capital(category)).tone(Tone::Mute));
                continue;
            }
            R::Available => {
                let card = card(world, recipe);
                let most = card.as_ref().and_then(|(_, m)| *m).filter(|_| loaded);
                it = it.sub(match most {
                    Some(m) => format!("{} · can make {}", capital(category), thousands(m)),
                    None => capital(category),
                });
                let mut short = None;
                for (part, held, need) in card.iter().flat_map(|(p, _)| p) {
                    it.lines.push(Line {
                        label: item_name(part),
                        fill: loaded.then(|| fill(*held, *need, Tone::Bad)),
                        text: (!loaded).then(|| format!("? / {}", thousands(*need))),
                        done: false,
                    });
                    if loaded && held < need && short.is_none() {
                        short = Some(format!(
                            "{} {} short",
                            thousands(need - held),
                            item_name(part)
                        ));
                    }
                }
                if card.is_none() {
                    it.note = Some(chip("Cost not catalogued", Tone::Mute));
                } else if !loaded {
                    it.note = Some(chip("Inventory not loaded", Tone::Mute));
                } else if let Some(s) = &short {
                    it.note = Some(chip(s.clone(), Tone::Warn));
                }
                let build = primary(
                    "Build",
                    AssemblyAction::AssemblyBuild {
                        recipe: recipe.clone(),
                        amount: 1,
                    },
                );
                it = it.act(if most == Some(0) {
                    build.off(Some(short.unwrap_or_else(|| "Short".into())))
                } else {
                    build.with(number("amount", None, 1, 1, most.filter(|m| *m > 0)))
                });
            }
        }
        open.push(it);
    }
    let groups: Vec<&str> = (open.iter().chain(&locked))
        .filter_map(|i| i.group.as_deref())
        .collect();
    let mut section = Section::new("Recipes", cards(3), open.clone(), "Nothing to build");
    section.tabs = tabs_of(groups);
    section.items = open;
    page.sections.push(section);
    if !locked.is_empty() {
        let mut section = Section::new("Locked", cards(3), locked, "");
        section.count = Some(section.items.len().to_string());
        section.folded = true;
        page.sections.push(section);
    }
}

pub(super) fn assembly_upgrade(page: &mut WindowPage, world: &World) {
    let items = crate::game::behaviours::upgrade::upgradeable(world);
    let ready: BTreeSet<i64> = (world.upgrades.iter())
        .filter(|(_, r)| **r == R::Ready)
        .map(|((_, item), _)| *item)
        .collect();
    page.wallet.push(uridium(world));
    page.actions.push(
        go(
            &format!("Collect · {}", ready.len()),
            AssemblyAction::UpgradeCollect,
        )
        .off(ready.is_empty().then_some("Nothing ready")),
    );
    page.kpis
        .push(Kpi::new("Item types", items.len().to_string()));
    page.kpis.push(Kpi::new(
        "Upgrading",
        items.iter().map(|i| i.upgrading).sum::<i32>().to_string(),
    ));
    page.kpis.push(
        Kpi::new("Ready", ready.len().to_string()).tone(if ready.is_empty() {
            Tone::None
        } else {
            Tone::Ok
        }),
    );
    page.kpis.push(Kpi::new(
        "Uridium price",
        match world.discounts {
            Some((p, r, h)) if p + r + h > 0 => format!("{}% off", p + r + h),
            _ => "full".into(),
        },
    ));
    if world.inventory.is_empty() {
        page.waiting = wait("Inventory not loaded", None);
        return;
    }
    let rows = (items.iter())
        .map(|i| {
            let ready_n = (world.inventory.iter())
                .filter(|(id, it)| it.loot == i.item && ready.contains(id))
                .count();
            let mut counts: BTreeMap<std::cmp::Reverse<i32>, usize> = BTreeMap::new();
            for l in &i.levels {
                *counts.entry(std::cmp::Reverse(*l)).or_default() += 1;
            }
            let levels = (counts.iter())
                .map(|(l, c)| format!("L{} ×{c}", l.0))
                .collect::<Vec<_>>()
                .join(" · ");
            let maxed = i.levels.iter().filter(|l| **l >= i.max_level).count();
            let mut it = Item::new(&i.item, item_name(&i.item))
                .of(&i.item)
                .cells(vec![
                    Cell::text(item_name(&i.item)).of(&i.item),
                    Cell::text(i.levels.len().to_string()),
                    Cell::text(format!("{levels} / cap {}", i.max_level)),
                    Cell::text(i.upgrading.to_string()).tone(if i.upgrading > 0 {
                        Tone::Run
                    } else {
                        Tone::None
                    }),
                    Cell::text(ready_n.to_string()).tone(if ready_n > 0 {
                        Tone::Ok
                    } else {
                        Tone::None
                    }),
                ]);
            it.bar = Some(fill(maxed as i64, i.levels.len() as i64, Tone::Run));
            if ready_n > 0 {
                it.tone = Tone::Ok;
            }
            if maxed == i.levels.len() {
                it.chip = Some(chip("Maxed", Tone::Ok));
            } else {
                it = it.act(
                    primary(
                        "Upgrade",
                        AssemblyAction::Upgrade {
                            item: i.item.clone(),
                            level: i.max_level,
                            copies: i.levels.len() as i32,
                            fill: crate::api::UpgradeFill::EvenOut,
                            skip_equipped: false,
                        },
                    )
                    .with(number(
                        "level",
                        Some("To level"),
                        i64::from(i.max_level),
                        2,
                        Some(i64::from(i.max_level)),
                    ))
                    .with(number(
                        "copies",
                        Some("Copies"),
                        i.levels.len() as i64,
                        1,
                        Some(i.levels.len() as i64),
                    ))
                    .with(choice(
                        "fill",
                        None,
                        "evenOut",
                        vec![
                            ("evenOut".into(), "Even out".into()),
                            ("finishFirst".into(), "Finish first".into()),
                        ],
                    ))
                    .with(toggle("skipEquipped", "Skip equipped", false)),
                );
            }
            it
        })
        .collect();
    page.sections.push(Section::new(
        "Items",
        table(&[
            ("Item", false),
            ("Owned", true),
            ("Levels", false),
            ("Upgrading", true),
            ("Ready", true),
        ]),
        rows,
        "Nothing to upgrade",
    ));
}

/// [`super::act_at`] for these actions.
pub(super) fn act(
    action: AssemblyAction,
    world: &mut World,
    orders: &mut Orders,
) -> Result<(), String> {
    use AssemblyAction as A;
    match action {
        A::AssemblyRefresh => orders.assembly.push(AssemblyOrder::Open),
        A::AssemblyBuild { recipe, amount } => {
            match world.recipes.get(&recipe) {
                None => return Err("No such recipe".into()),
                Some(Recipe::Unavailable) => return Err("Not available to this account".into()),
                Some(Recipe::Building) => return Err("Already building".into()),
                Some(Recipe::Ready) => return Err("Collect it first".into()),
                Some(Recipe::Available) => {}
            }
            orders.assembly.push(AssemblyOrder::Open);
            orders.assembly.push(AssemblyOrder::Build {
                recipe,
                amount: i64::from(amount.max(1)),
            });
        }
        A::AssemblyCollect { recipe } => {
            if world.recipes.get(&recipe) != Some(&Recipe::Ready) {
                return Err("Nothing to collect on this recipe".into());
            }
            orders.assembly.push(AssemblyOrder::Collect(recipe));
        }
        A::AssemblyCollectAll => {
            let ready: Vec<String> = (world.recipes.iter())
                .filter(|(_, r)| **r == Recipe::Ready)
                .map(|(k, _)| k.clone())
                .collect();
            if ready.is_empty() {
                return Err("Nothing ready to collect".into());
            }
            orders
                .assembly
                .extend(ready.into_iter().map(AssemblyOrder::Collect));
        }
        A::Upgrade {
            item,
            level,
            copies,
            fill,
            skip_equipped,
        } => {
            let steps = crate::game::behaviours::upgrade::by_hand(
                world,
                &item,
                level,
                copies,
                fill,
                skip_equipped,
            )?;
            orders.assembly.extend(steps);
        }
        A::UpgradeCollect => {
            let keys: Vec<(String, i64)> = (world.upgrades.iter())
                .filter(|(_, r)| **r == Recipe::Ready)
                .map(|(k, _)| k.clone())
                .collect();
            if keys.is_empty() {
                return Err("Nothing ready to collect".into());
            }
            orders.assembly.push(AssemblyOrder::CollectUpgrades(keys));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{GameWindow, UpgradeFill};
    use crate::game::windows::testing::*;
    use crate::game::windows::{act, view};

    #[test]
    fn assembly_builds_an_unlocked_recipe_and_collects_the_ready_ones() {
        let mut world = World::default();
        world
            .recipes
            .insert("recipe_blueprint-1hbooster-cd".into(), Recipe::Available);
        world
            .recipes
            .insert("recipe_blueprint-1hbooster-hp".into(), Recipe::Ready);
        world.recipes.insert("recipe_x".into(), Recipe::Unavailable);
        let v = view(GameWindow::Assembly, &world, None, &context(), 0);
        assert_eq!(items(&v).count(), 3);
        let cd = item(&v, "recipe_blueprint-1hbooster-cd");
        assert_eq!(cd.group.as_deref(), Some("boosters"));
        assert_eq!(cd.title, "CD-B01");
        assert!(
            cd.lines
                .iter()
                .any(|l| l.label == "MUCOSUM" && l.text.as_deref() == Some("? / 30")),
            "{:?}",
            cd.lines
        );
        assert_eq!(labels(cd), [("Build".into(), None)]);
        let hp = item(&v, "recipe_blueprint-1hbooster-hp");
        assert_eq!(hp.tone, Tone::Ok);
        assert_eq!(labels(hp), [("Collect".into(), None)]);
        let locked = v
            .page
            .sections
            .iter()
            .find(|s| s.title == "Locked")
            .unwrap();
        assert!(locked.folded && locked.items[0].key == "recipe_x");
        let orders = act(
            AssemblyAction::AssemblyBuild {
                recipe: "recipe_blueprint-1hbooster-cd".into(),
                amount: 3,
            },
            &mut world,
        )
        .unwrap();
        assert_eq!(
            orders.assembly,
            vec![
                AssemblyOrder::Open,
                AssemblyOrder::Build {
                    recipe: "recipe_blueprint-1hbooster-cd".into(),
                    amount: 3
                }
            ]
        );
        assert_eq!(
            act(
                AssemblyAction::AssemblyBuild {
                    recipe: "recipe_x".into(),
                    amount: 1
                },
                &mut world
            )
            .unwrap_err(),
            "Not available to this account"
        );
        let orders = act(AssemblyAction::AssemblyCollectAll, &mut world).unwrap();
        assert_eq!(
            orders.assembly,
            vec![AssemblyOrder::Collect(
                "recipe_blueprint-1hbooster-hp".into()
            )]
        );
    }

    #[test]
    fn a_manual_upgrade_plans_as_auto_upgrade() {
        let mut world = World::default();
        let lf1 = "equipment_weapon_laser_lf-1";
        for id in [1, 2] {
            world.inventory.insert(
                id,
                crate::game::world::Item {
                    loot: lf1.into(),
                    amount: 1,
                    level: 0,
                    hangar: 0,
                    ..Default::default()
                },
            );
        }
        let err = act(
            AssemblyAction::Upgrade {
                item: lf1.into(),
                level: 3,
                copies: 2,
                fill: UpgradeFill::EvenOut,
                skip_equipped: false,
            },
            &mut world,
        )
        .unwrap_err();
        assert!(err.starts_with("short of"), "{err}");
        world.inventory.insert(
            9,
            crate::game::world::Item {
                loot: "currency_uridium".into(),
                amount: 10_000_000,
                level: 0,
                hangar: 0,
                ..Default::default()
            },
        );
        for (id, loot) in [
            (10, "currency_credits"),
            (11, "resource_collectable_prometium"),
        ] {
            world.inventory.insert(
                id,
                crate::game::world::Item {
                    loot: loot.into(),
                    amount: 100_000_000,
                    level: 0,
                    hangar: 0,
                    ..Default::default()
                },
            );
        }
        match act(
            AssemblyAction::Upgrade {
                item: lf1.into(),
                level: 3,
                copies: 2,
                fill: UpgradeFill::EvenOut,
                skip_equipped: false,
            },
            &mut world,
        ) {
            Ok(orders) => assert_eq!(orders.assembly.len(), 2),
            Err(e) => assert!(e.starts_with("short of"), "{e}"),
        }
    }
}
