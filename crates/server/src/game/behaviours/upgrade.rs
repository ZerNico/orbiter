//! Auto Upgrade: every so often, finished upgrades are collected (one still finished after three
//! tries rests half an hour), then each enabled rule raises copies of its item toward its level, as
//! far as the resources go (the planner), so many upgrades at once. The costs come from the
//! catalogue (`upgrade_costs.json`): the server never says them. An upgrade the server hasn't
//! started 30 s on counts as refused; a rule with nothing to do rests its retry time. When the
//! server starts only some of those sent, it runs no more at once: what was building then is the
//! most sent for the rest of the connection (the setting's cap still applies).

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use serde::Deserialize;

use super::assembly::AssemblyOrder;
use crate::api::{Profile, UpgradeFill, UpgradeRule, UpgradeTarget, UpgradeableView};
use crate::game::bot::Orders;
use crate::game::said::Said;
use crate::game::world::{Ms, Recipe, World, due, mins, secs, short_loot};

/// After sending, a rule rests this long, and then the upgrade must be running.
const CONFIRM: Ms = 30_000;
/// After a login, the assembly opened again if its list of upgrades hasn't come in this long.
const REOPEN: Ms = 60_000;
const COLLECT_TRIES: u32 = 3;
const COLLECT_PARK: Ms = 1_800_000;
/// An item without a recipe in the catalogue: looked at again after this long.
const NOT_UPGRADEABLE: Ms = 86_400_000;
const URIDIUM: &str = "currency_uridium";
const CREDITS: &str = "currency_credits";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Doc {
    recipes: BTreeMap<String, Entry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Entry {
    max_level: i32,
    targets: Vec<String>,
    levels: BTreeMap<i32, Level>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Level {
    parts: Vec<(String, i64)>,
}

/// An upgrade recipe: its loot id, the highest level, and each level's step up (from it).
pub struct Upgrade {
    pub recipe: String,
    pub max_level: i32,
    levels: BTreeMap<i32, Vec<(String, i64)>>,
}

struct Catalogue {
    recipes: Vec<Upgrade>,
    by_target: HashMap<String, usize>,
}

static CATALOGUE: LazyLock<Catalogue> = LazyLock::new(|| {
    let doc: Doc = serde_json::from_str(include_str!("../data/upgrade_costs.json"))
        .expect("the bundled upgrade catalogue");
    let mut by_target = HashMap::new();
    let recipes = (doc.recipes.into_iter().enumerate())
        .map(|(i, (recipe, e))| {
            for t in e.targets {
                by_target.insert(t, i);
            }
            Upgrade {
                recipe,
                max_level: e.max_level,
                levels: (e.levels.into_iter()).map(|(l, v)| (l, v.parts)).collect(),
            }
        })
        .collect();
    Catalogue { recipes, by_target }
});

/// The upgrade recipe of an item, by its loot id.
pub fn for_item(loot: &str) -> Option<&'static Upgrade> {
    let c = &*CATALOGUE;
    c.by_target.get(loot).map(|&i| &c.recipes[i])
}

/// The level the game shows for an item's upgrade level (a new item is level 1).
pub fn display(level: i32) -> i32 {
    level.max(0) + 1
}

impl Upgrade {
    /// What `levels` levels up from `from` cost (fewer if it caps), uridium at `rate`.
    fn cost(&self, from: i32, levels: i32, rate: f64) -> Vec<(String, i64)> {
        let left = (self.max_level - from.max(1)).max(0);
        let mut sum: Vec<(String, i64)> = Vec::new();
        for l in from..from + levels.min(left) {
            let Some(parts) = self.levels.get(&l) else {
                break;
            };
            for (loot, amount) in parts {
                add(&mut sum, loot, *amount);
            }
        }
        if rate > 0.0 && rate != 1.0 {
            for (loot, n) in &mut sum {
                if loot == URIDIUM {
                    *n = (*n as f64 * rate).floor() as i64;
                }
            }
        }
        sum
    }
}

/// A plan: the level the copies are raised to, each copy's step (item id, from, levels), or
/// what's short.
#[derive(Debug, PartialEq, Default)]
pub struct Plan {
    pub level: i32,
    pub steps: Vec<(i64, i32, i32)>,
    pub short: Option<String>,
}

/// The planner: of `items` (id, shown level), `copies` more raised
/// toward `target`: the lowest together (even out) or the highest first, as high as `stock`
/// pays for all of them; what's left over takes the first ones a level further.
pub fn plan(
    recipe: &Upgrade,
    items: &[(i64, i32)],
    target: i32,
    copies: i32,
    fill: UpgradeFill,
    stock: &dyn Fn(&str) -> i64,
    rate: f64,
) -> Plan {
    let cap = target.min(recipe.max_level);
    if items.is_empty() || cap <= 1 || copies <= 0 {
        return Plan::default();
    }
    let need = copies - items.iter().filter(|(_, l)| *l >= cap).count() as i32;
    if need <= 0 {
        return Plan::default();
    }
    let mut chosen: Vec<(i64, i32)> = (items.iter().copied())
        .filter(|&(_, l)| l < cap && l < recipe.max_level)
        .collect();
    match fill {
        UpgradeFill::EvenOut => chosen.sort_by_key(|&(_, l)| l),
        UpgradeFill::FinishFirst => chosen.sort_by_key(|&(_, l)| -l),
    }
    chosen.truncate(need as usize);
    let Some(base) = chosen.iter().map(|&(_, l)| l).min() else {
        return Plan::default();
    };
    let cost_at = |to: i32| {
        let mut sum: Vec<(String, i64)> = Vec::new();
        for &(_, l) in chosen.iter().filter(|&&(_, l)| l < to) {
            for (loot, n) in recipe.cost(l, to - l, rate) {
                add(&mut sum, &loot, n);
            }
        }
        sum
    };
    let (mut best, mut short) = (base, None);
    for to in base + 1..=cap {
        let cost = cost_at(to);
        if let Some((loot, _)) = cost.iter().find(|(loot, n)| stock(loot) < *n) {
            short = Some(loot.clone());
            break;
        }
        best = to;
    }
    if best <= base {
        return Plan {
            short,
            ..Plan::default()
        };
    }
    let mut steps: Vec<(i64, i32, i32)> = (chosen.iter())
        .filter(|&&(_, l)| best > l)
        .map(|&(id, l)| (id, l, best - l))
        .collect();
    steps.sort_by_key(|&(id, from, _)| (from, id));
    // What's left: some of them one level further.
    if best < cap && best < recipe.max_level {
        let cost = cost_at(best);
        let spent = |loot: &str| {
            cost.iter()
                .find(|(id, _)| id == loot)
                .map_or(0, |(_, n)| *n)
        };
        let mut more = steps.len() as i64;
        let next = recipe.cost(best, 1, rate);
        if next.is_empty() {
            more = 0;
        }
        for (loot, n) in next.iter().filter(|(_, n)| *n > 0) {
            more = more.min((stock(loot) - spent(loot)).max(0) / n);
        }
        for step in steps.iter_mut().take(more as usize) {
            step.2 += 1;
        }
    }
    Plan {
        level: best,
        steps,
        short,
    }
}

/// A rule's state, by its item.
#[derive(Default)]
struct Rule {
    ready_at: Ms,
    /// The last send: when, and the items sent.
    sent: Option<(Ms, Vec<i64>)>,
    said: Said,
}

#[derive(Default)]
pub struct AutoUpgrade {
    checked_at: Option<Ms>,
    /// The assembly opened on this connection: how many whole lists of upgrades had come then,
    /// and when. Nothing is planned before the next one says what is running.
    opened: Option<(u32, Ms)>,
    rules: BTreeMap<String, Rule>,
    collects: BTreeMap<i64, u32>,
    parked: BTreeMap<i64, Ms>,
    /// The most upgrades the server runs at once, once it started only some of those sent; for
    /// this connection.
    server_cap: Option<u32>,
}

impl AutoUpgrade {
    /// A new connection: the assembly opened again; the rests stay.
    pub fn joined(&mut self) {
        self.opened = None;
        self.server_cap = None;
    }

    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let s = &profile.behaviours.upgrade;
        let interval = secs(s.check_every_s.max(10));
        if !s.enabled
            || world.hero.is_none()
            || world.inventory.is_empty()
            || !due(self.checked_at, interval, now)
        {
            return;
        }
        // After a login, the assembly opened and its list of upgrades awaited first: what's
        // already running isn't sent again (the server refuses it).
        match self.opened {
            Some((lists, _)) if world.upgrade_lists != lists => {}
            Some((_, at)) if now < at + REOPEN => return,
            _ => {
                self.opened = Some((world.upgrade_lists, now));
                orders.assembly.push(AssemblyOrder::Open);
                return;
            }
        }
        self.checked_at = Some(now);
        if s.auto_collect {
            self.collect(world, now, orders);
        }
        let busy = busy(world);
        let mut in_flight = (world.upgrades.values())
            .filter(|r| **r == Recipe::Building)
            .count() as u32;
        for rule in s.rules.iter().filter(|r| r.enabled && !r.item.is_empty()) {
            let state = self.rules.entry(rule.item.clone()).or_default();
            if now < state.ready_at {
                continue;
            }
            if let Some((started, sent)) = confirm(state, rule, &busy, now) {
                let cap = started.max(in_flight).max(1);
                if self.server_cap.is_none() {
                    tracing::info!(
                        "auto upgrade: the server took {started} of {sent} upgrades; waiting for a running one to finish"
                    );
                }
                self.server_cap = Some(cap);
            }
            if now < state.ready_at {
                continue;
            }
            let max = (self.server_cap).map_or(s.max_concurrent, |c| c.min(s.max_concurrent));
            if in_flight >= max {
                note(
                    state,
                    &rule.item,
                    "concurrency",
                    &format!("at {in_flight} upgrades"),
                );
                continue;
            }
            in_flight += run(
                state,
                rule,
                world,
                profile,
                &busy,
                max - in_flight,
                now,
                orders,
            );
        }
    }

    /// Every finished upgrade collected, the user's too.
    fn collect(&mut self, world: &World, now: Ms, orders: &mut Orders) {
        let mut keys = Vec::new();
        for ((recipe, id), status) in &world.upgrades {
            if *status != Recipe::Ready {
                self.collects.remove(id);
                self.parked.remove(id);
                continue;
            }
            if self.parked.get(id).is_some_and(|&until| now < until) {
                continue;
            }
            let tries = self.collects.entry(*id).or_default();
            if *tries >= COLLECT_TRIES {
                tracing::info!(
                    "auto upgrade: item {id} still ready after {COLLECT_TRIES} collects, resting {} min",
                    COLLECT_PARK / 60_000
                );
                self.parked.insert(*id, now + COLLECT_PARK);
                self.collects.remove(id);
                continue;
            }
            *tries += 1;
            keys.push((recipe.clone(), *id));
        }
        if !keys.is_empty() {
            tracing::info!(
                "auto upgrade: collecting {} finished upgrade(s)",
                keys.len()
            );
            orders.assembly.push(AssemblyOrder::CollectUpgrades(keys));
        }
    }
}

/// Said once until it changes (`note`).
fn note(state: &mut Rule, item: &str, key: &str, detail: &str) {
    if state.said.changed(key) {
        let name = short_loot(item);
        tracing::info!("auto upgrade: {name}: {detail}");
    }
}

fn back_off(state: &mut Rule, rule: &UpgradeRule, now: Ms) {
    state.ready_at = now + mins(rule.retry_min.max(1));
}

/// A rule's last send, once [`CONFIRM`] has passed: none of it started is a refusal (the rule
/// rests); some but not all is the server's limit (`Some`: how many started, of how many).
fn confirm(
    state: &mut Rule,
    rule: &UpgradeRule,
    busy: &BTreeSet<i64>,
    now: Ms,
) -> Option<(u32, u32)> {
    let (at, ids) = state.sent.as_ref()?;
    if now < at + CONFIRM {
        return None;
    }
    let started = ids.iter().filter(|id| busy.contains(id)).count();
    let all = ids.len();
    state.sent = None;
    if started == 0 {
        note(
            state,
            &rule.item,
            "refused",
            "the server took none of the upgrades sent",
        );
        back_off(state, rule, now);
        return None;
    }
    (started < all).then_some((started as u32, all as u32))
}

/// One rule's turn; the upgrades it sent.
#[allow(clippy::too_many_arguments)]
fn run(
    state: &mut Rule,
    rule: &UpgradeRule,
    world: &World,
    profile: &Profile,
    busy: &BTreeSet<i64>,
    slots: u32,
    now: Ms,
    orders: &mut Orders,
) -> u32 {
    let s = &profile.behaviours.upgrade;
    let Some(recipe) = for_item(&rule.item) else {
        note(
            state,
            &rule.item,
            "not-upgradeable",
            "no upgrade recipe for it",
        );
        state.ready_at = now + NOT_UPGRADEABLE;
        return 0;
    };
    let bonus = world.discounts.is_some_and(|(_, _, happy)| happy > 0);
    if rule.only_during_bonus_hour && !bonus {
        note(
            state,
            &rule.item,
            "bonus-hour",
            "waiting for the upgrade bonus hour",
        );
        return 0;
    }
    let eligible: Vec<(&i64, &crate::game::world::Item)> = (world.inventory.iter())
        .filter(|(_, i)| {
            i.loot == rule.item
                && !(rule.skip_equipped && i.hangar != 0)
                && !(rule.only_equipped && i.hangar == 0)
        })
        .collect();
    let climbing = eligible.iter().filter(|(id, _)| busy.contains(id)).count() as i32;
    let wanted = if rule.copies > 0 {
        rule.copies as i32
    } else {
        eligible.len() as i32
    };
    let need = wanted - climbing;
    if need <= 0 {
        note(
            state,
            &rule.item,
            "in-flight",
            &format!("{wanted} already climbing"),
        );
        back_off(state, rule, now);
        return 0;
    }
    let items: Vec<(i64, i32)> = (eligible.iter())
        .filter(|(id, _)| !busy.contains(id))
        .map(|(id, i)| (**id, display(i.level)))
        .collect();
    if items.is_empty() {
        note(
            state,
            &rule.item,
            "none-owned",
            "no copies that can be upgraded",
        );
        back_off(state, rule, now);
        return 0;
    }
    let deep = !rule.one_level_at_a_time
        || (rule.bonus_hour_go_deep && rule.only_during_bonus_hour && bonus);
    let target = rule.target_level as i32;
    let goal = if deep {
        target
    } else {
        target.min(items.iter().map(|(_, l)| *l).min().unwrap_or(1) + 1)
    };
    let plan = plan(
        recipe,
        &items,
        goal,
        need,
        rule.fill,
        &|loot| budget(world, s.keep_uridium, loot),
        rate(world, s.uridium_rebate),
    );
    if plan.steps.is_empty() {
        match &plan.short {
            None => note(
                state,
                &rule.item,
                "satisfied",
                &format!("already at level {target}"),
            ),
            Some(loot) => {
                let name = short_loot(loot);
                note(
                    state,
                    &rule.item,
                    &format!("short:{loot}"),
                    &format!("short of {name}"),
                );
            }
        }
        back_off(state, rule, now);
        return 0;
    }
    let sent = plan.steps.len().min(slots as usize);
    // The server refuses an upgrade with the assembly not opened shortly before (a general
    // error): opened anew first, as the game's window does.
    if sent > 0 {
        orders.assembly.push(AssemblyOrder::Open);
    }
    for &(item, from, levels) in plan.steps.iter().take(sent) {
        orders.assembly.push(AssemblyOrder::Upgrade {
            recipe: recipe.recipe.clone(),
            item,
            to: from + levels,
        });
    }
    if sent == 0 {
        back_off(state, rule, now);
        return 0;
    }
    state.said.forget();
    state.sent = Some((now, plan.steps.iter().take(sent).map(|s| s.0).collect()));
    state.ready_at = now + CONFIRM;
    let name = short_loot(&rule.item);
    let held = plan.steps.len() - sent;
    tracing::info!(
        "auto upgrade: sent {sent} upgrade(s) of {name} toward level {}{}",
        plan.level,
        if held > 0 {
            format!(" ({held} held back by the cap)")
        } else {
            String::new()
        }
    );
    sent as u32
}

/// What there is to spend of a part: the inventory's, not what's fitted; uridium less what's
/// kept. Without the currencies in the inventory, the hero's.
fn budget(world: &World, keep: u32, loot: &str) -> i64 {
    let listed = world.inventory.values().any(|i| i.loot == loot);
    let have = if listed {
        (world.inventory.values())
            .filter(|i| i.loot == loot && i.hangar == 0)
            .map(|i| i.amount)
            .sum()
    } else {
        match loot {
            URIDIUM => world.uridium(),
            CREDITS => world.credits(),
            _ => 0,
        }
    };
    if loot == URIDIUM {
        (have - i64::from(keep)).max(0)
    } else {
        have
    }
}

/// The items being upgraded or done, by id.
fn busy(world: &World) -> BTreeSet<i64> {
    (world.upgrades.iter())
        .filter(|(_, r)| matches!(r, Recipe::Building | Recipe::Ready))
        .map(|((_, id), _)| *id)
        .collect()
}

/// `n` more of `loot` in a parts list.
fn add(sum: &mut Vec<(String, i64)>, loot: &str, n: i64) {
    match sum.iter_mut().find(|(id, _)| id == loot) {
        Some((_, m)) => *m += n,
        None => sum.push((loot.to_owned(), n)),
    }
}

/// The share of uridium paid: as the server states the discounts, else premium and rebate.
fn rate(world: &World, rebate: bool) -> f64 {
    if let Some((premium, rebate, happy)) = world.discounts {
        return (1.0 - f64::from(premium + rebate + happy) / 100.0).max(0.0);
    }
    let premium = world.hero.as_ref().is_some_and(|h| h.premium);
    (1.0 - (0.25 * f64::from(u8::from(rebate)) + 0.05 * f64::from(u8::from(premium)))).max(0.0)
}

/// An upgrade asked for by hand (the In-Game Windows' Upgrade): `copies` of the item (0: all)
/// raised toward `level`, planned as a rule would be with no uridium kept back.
pub fn by_hand(
    world: &World,
    item: &str,
    level: i32,
    copies: i32,
    fill: UpgradeFill,
    skip_equipped: bool,
) -> Result<Vec<AssemblyOrder>, String> {
    let recipe = for_item(item).ok_or("No upgrade recipe for it")?;
    let busy = busy(world);
    let items: Vec<(i64, i32)> = (world.inventory.iter())
        .filter(|(id, i)| i.loot == item && !(skip_equipped && i.hangar != 0) && !busy.contains(id))
        .map(|(id, i)| (*id, display(i.level)))
        .collect();
    if items.is_empty() {
        return Err("No copies that can be upgraded".into());
    }
    let copies = if copies > 0 {
        copies
    } else {
        items.len() as i32
    };
    let plan = plan(
        recipe,
        &items,
        level,
        copies,
        fill,
        &|loot| budget(world, 0, loot),
        rate(world, false),
    );
    if plan.steps.is_empty() {
        return Err(match plan.short {
            None => format!("Already at level {}", level.min(recipe.max_level)),
            Some(loot) => format!("short of {}", short_loot(&loot)),
        });
    }
    Ok((plan.steps.iter())
        .map(|&(id, from, levels)| AssemblyOrder::Upgrade {
            recipe: recipe.recipe.clone(),
            item: id,
            to: from + levels,
        })
        .collect())
}

/// One copy (its item id) raised to `level` by hand: the orders, or why not.
pub fn copy_by_hand(world: &World, id: i64, level: i32) -> Result<Vec<AssemblyOrder>, String> {
    let item = world.inventory.get(&id).ok_or("No such copy")?;
    let recipe = for_item(&item.loot).ok_or("No upgrade recipe for it")?;
    if busy(world).contains(&id) {
        return Err("Already upgrading".into());
    }
    let now = display(item.level);
    let level = level.min(recipe.max_level);
    if level <= now {
        return Err(format!("Already at level {now}"));
    }
    let plan = plan(
        recipe,
        &[(id, now)],
        level,
        1,
        UpgradeFill::FinishFirst,
        &|loot| budget(world, 0, loot),
        rate(world, false),
    );
    match plan.steps.first() {
        Some(&(_, from, levels)) if from + levels >= level => Ok(vec![
            AssemblyOrder::Open,
            AssemblyOrder::Upgrade {
                recipe: recipe.recipe.clone(),
                item: id,
                to: from + levels,
            },
        ]),
        _ => Err(match plan.short {
            Some(loot) => format!("short of {}", short_loot(&loot)),
            None => format!("Can't reach level {level}"),
        }),
    }
}

/// Every item the catalogue upgrades, by loot id.
pub fn targets() -> Vec<UpgradeTarget> {
    let c = &*CATALOGUE;
    let mut targets: Vec<_> = (c.by_target.iter())
        .map(|(item, &i)| UpgradeTarget {
            item: item.clone(),
            max_level: c.recipes[i].max_level,
        })
        .collect();
    targets.sort_by(|a, b| a.item.cmp(&b.item));
    targets
}

pub fn upgradeable(world: &World) -> Vec<UpgradeableView> {
    let mut by_item: BTreeMap<&str, UpgradeableView> = BTreeMap::new();
    for (id, item) in &world.inventory {
        let Some(recipe) = for_item(&item.loot) else {
            continue;
        };
        let view = by_item
            .entry(&item.loot)
            .or_insert_with(|| UpgradeableView {
                item: item.loot.clone(),
                levels: Vec::new(),
                max_level: recipe.max_level,
                upgrading: 0,
            });
        view.levels.push(display(item.level));
        if (world.upgrades.iter())
            .any(|((_, t), r)| t == id && matches!(r, Recipe::Building | Recipe::Ready))
        {
            view.upgrading += 1;
        }
    }
    by_item.into_values().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn recipe() -> &'static Upgrade {
        for_item("equipment_weapon_laser_lf-1").expect("LF-1 in the catalogue")
    }

    #[test]
    fn the_catalogue_loads() {
        let r = for_item("equipment_weapon_laser_am-l").unwrap();
        assert_eq!(r.recipe, "upgrade_upgrade-class5");
        assert_eq!(r.max_level, 20);
        let cost = r.cost(1, 1, 1.0);
        assert!(cost.contains(&("currency_uridium".into(), 632)));
        assert!(cost.contains(&("resource_collectable_axion-beam-regulator".into(), 4)));
    }

    #[test]
    fn plans_even_out_finish_first_short_and_promotion() {
        let r = recipe();
        let items = [(1, 1), (2, 3), (3, 1)];
        let rich = |_: &str| i64::MAX / 4;
        // Even out: the two lowest to 3 first... with plenty, all to the target.
        let p = plan(r, &items, 5, 3, UpgradeFill::EvenOut, &rich, 1.0);
        assert_eq!(p.level, 5);
        assert_eq!(p.steps, vec![(1, 1, 4), (3, 1, 4), (2, 3, 2)]);
        // Finish first, one copy: the highest.
        let p = plan(r, &items, 5, 1, UpgradeFill::FinishFirst, &rich, 1.0);
        assert_eq!(p.steps, vec![(2, 3, 2)]);
        // Nothing to pay with: short of the first part.
        let p = plan(r, &items, 5, 3, UpgradeFill::EvenOut, &|_| 0, 1.0);
        assert!(p.steps.is_empty());
        assert!(p.short.is_some());
        // Exactly one level for both low copies, and one more for one of them.
        let one = r.cost(1, 1, 1.0);
        let two = r.cost(2, 1, 1.0);
        let pay = |loot: &str| {
            let of = |c: &[(String, i64)]| c.iter().find(|(l, _)| l == loot).map_or(0, |(_, n)| *n);
            2 * of(&one) + of(&two)
        };
        let p = plan(r, &[(1, 1), (3, 1)], 5, 2, UpgradeFill::EvenOut, &pay, 1.0);
        assert_eq!(p.level, 2);
        assert_eq!(p.steps, vec![(1, 1, 2), (3, 1, 1)]);
        // Copies already there count.
        let p = plan(r, &[(1, 5), (2, 1)], 5, 1, UpgradeFill::EvenOut, &rich, 1.0);
        assert_eq!(p, Plan::default());
    }

    const LF1: &str = "equipment_weapon_laser_lf-1";

    /// A hero with `n` LF-1s (ids 1..=n) and plenty of every part.
    fn world(n: i64) -> World {
        let mut world = crate::game::testing::with_hero(crate::game::testing::hero(1));
        for id in 1..=n {
            world.inventory.insert(
                id,
                crate::game::world::Item {
                    loot: LF1.into(),
                    amount: 1,
                    ..Default::default()
                },
            );
        }
        let mut parts: Vec<String> = vec![URIDIUM.into(), CREDITS.into()];
        for l in 1..20 {
            parts.extend(recipe().cost(l, 1, 1.0).into_iter().map(|(loot, _)| loot));
        }
        for (k, loot) in parts.into_iter().enumerate() {
            world.inventory.insert(
                1000 + k as i64,
                crate::game::world::Item {
                    loot,
                    amount: i64::MAX / 64,
                    ..Default::default()
                },
            );
        }
        world
    }

    /// Auto Upgrade on a new connection, the assembly opened and its list of upgrades come.
    fn listed(world: &mut World, profile: &Profile) -> AutoUpgrade {
        let mut up = AutoUpgrade::default();
        let mut orders = Orders::default();
        up.tick(world, profile, 0, &mut orders);
        assert_eq!(orders.assembly, [AssemblyOrder::Open]);
        world.upgrade_lists += 1;
        up
    }

    #[test]
    fn nothing_is_sent_after_a_login_before_the_list_of_upgrades() {
        let world = world(2);
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.upgrade;
        s.enabled = true;
        s.rules = vec![UpgradeRule {
            enabled: true,
            item: LF1.into(),
            target_level: 5,
            ..UpgradeRule::default()
        }];
        let mut up = AutoUpgrade::default();
        let mut orders = Orders::default();
        up.tick(&world, &profile, 0, &mut orders);
        assert_eq!(orders.assembly, [AssemblyOrder::Open]);
        for minute in 0..3 {
            let mut orders = Orders::default();
            up.tick(&world, &profile, minute * 60_000 + 30_000, &mut orders);
            assert!(orders.assembly.is_empty(), "minute {minute}");
            let mut orders = Orders::default();
            up.tick(&world, &profile, (minute + 1) * 60_000 + 1, &mut orders);
            // No list yet: the assembly opened again, nothing sent.
            assert_eq!(orders.assembly, [AssemblyOrder::Open], "minute {minute}");
        }
    }

    fn upgraded(orders: &Orders) -> Vec<i64> {
        (orders.assembly.iter())
            .filter_map(|o| match o {
                AssemblyOrder::Upgrade { item, .. } => Some(*item),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn only_equipped_copies_are_raised_when_asked() {
        let mut world = world(4);
        // Copies 1 and 3 fitted on a ship, 2 and 4 spare.
        for id in [1, 3] {
            world.inventory.get_mut(&id).unwrap().hangar = 77;
        }
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.upgrade;
        s.enabled = true;
        s.rules = vec![UpgradeRule {
            enabled: true,
            item: LF1.into(),
            target_level: 5,
            only_equipped: true,
            ..UpgradeRule::default()
        }];
        let mut up = listed(&mut world, &profile);
        let mut orders = Orders::default();
        up.tick(&world, &profile, 0, &mut orders);
        let mut sent = upgraded(&orders);
        sent.sort_unstable();
        assert_eq!(sent, [1, 3]);
    }

    #[test]
    fn a_server_running_one_at_a_time_isnt_sent_more_every_minute() {
        let mut world = world(6);
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.upgrade;
        s.enabled = true;
        s.check_every_s = 60;
        s.rules = vec![UpgradeRule {
            enabled: true,
            item: LF1.into(),
            target_level: 5,
            ..UpgradeRule::default()
        }];
        let mut up = listed(&mut world, &profile);
        let mut orders = Orders::default();
        up.tick(&world, &profile, 0, &mut orders);
        let sent = upgraded(&orders);
        assert_eq!(sent.len(), 6);
        // The server starts only the first.
        world
            .upgrades
            .insert(("r".into(), sent[0]), Recipe::Building);
        for minute in 1..=10 {
            let mut orders = Orders::default();
            up.tick(&world, &profile, minute * 60_000, &mut orders);
            assert!(
                upgraded(&orders).is_empty(),
                "sent again at minute {minute}"
            );
        }
        // It's done and collected: one more goes, the assembly opened anew just before (the
        // server refuses one sent long after the assembly was opened).
        world.upgrades.clear();
        let mut orders = Orders::default();
        up.tick(&world, &profile, 11 * 60_000, &mut orders);
        let next = upgraded(&orders);
        assert!(matches!(
            orders.assembly.as_slice(),
            [AssemblyOrder::Open, AssemblyOrder::Upgrade { .. }]
        ));
        assert_eq!(next.len(), 1);
        world
            .upgrades
            .insert(("r".into(), next[0]), Recipe::Building);
        let mut orders = Orders::default();
        up.tick(&world, &profile, 12 * 60_000, &mut orders);
        assert!(upgraded(&orders).is_empty());
        // A new connection: the limit is forgotten, the other five go once the list came.
        up.joined();
        let mut orders = Orders::default();
        up.tick(&world, &profile, 13 * 60_000, &mut orders);
        assert_eq!(orders.assembly, [AssemblyOrder::Open]);
        world.upgrade_lists += 1;
        let mut orders = Orders::default();
        up.tick(&world, &profile, 13 * 60_000, &mut orders);
        assert_eq!(upgraded(&orders).len(), 5);
    }
}
