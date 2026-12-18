//! Auto Assembly: every so often, finished recipes the rules name
//! are collected (one that stays finished after three tries rests half an hour), then each
//! enabled rule's recipe is built when all its conditions hold: fewer of an item than so many,
//! less Seprom, the hour, the day. A build the server doesn't start within 2 s, or a recipe it
//! can't build, waits the rule's retry time; a collected one its cooldown. Built ahead, a recipe
//! waits finished and is collected only when the conditions hold. Costs, products and build
//! times come from the catalogue (`recipe_costs.json`), booster categories from
//! `booster_categories.json`: as many as affordable, the stock goal and a shortfall checked
//! before building need them; a recipe not in it builds the amount.

use std::collections::{BTreeMap, BTreeSet, HashMap};
use std::sync::LazyLock;

use serde::Deserialize;

use crate::api::{AssemblyPlace, AssemblyRule, Profile};
use crate::game::atlas::GG_MAPS;
use crate::game::bot::Orders;
use crate::game::company::is_bl_map;
use crate::game::world::{Ms, Recipe, World, due, mins, secs, short_loot};

/// A build the server hasn't started this long after asking counts as refused.
const BUILD_WAIT: Ms = 2000;
/// A collected build's cooldown, without one set.
const COOLDOWN_DEFAULT: Ms = 3_600_000;
/// An unavailable recipe asked about again after this long.
const UNAVAILABLE_WAIT: Ms = 86_400_000;
/// Collects of one recipe before it rests, and for how long.
const COLLECT_TRIES: u32 = 3;
const COLLECT_PARK: Ms = 1_800_000;
/// A condition not met looked at again after this long.
const RECHECK: Ms = 120_000;
/// Seprom's `OreType`.
const SEPROM: i32 = 7;
/// A build-time cooldown is this long at least; a booster's minutes looked at again this late
/// at most.
const COOLDOWN_MIN: Ms = 60_000;
const RECHECK_MAX: Ms = 900_000;

/// A recipe's costs: its build time, parts (each build's, rising by the factor with each build
/// made), how often it can be built (none: always), and what it makes.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Costs {
    build_time_sec: i64,
    parts: Vec<(String, i64)>,
    max_uses: Option<i64>,
    cost_scaling_factor: Option<f64>,
    produces: Option<(String, i64)>,
}

#[derive(Deserialize)]
struct CostDoc {
    recipes: HashMap<String, Costs>,
}

static COSTS: LazyLock<HashMap<String, Costs>> = LazyLock::new(|| {
    let doc: CostDoc = serde_json::from_str(include_str!("../data/recipe_costs.json"))
        .expect("the bundled recipe catalogue");
    doc.recipes
});

/// Each booster's category (`DAMAGE`) and boost in percent.
#[derive(Deserialize)]
struct Boosters {
    categories: HashMap<String, String>,
    factors: HashMap<String, f64>,
}

static BOOSTERS: LazyLock<Boosters> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/booster_categories.json"))
        .expect("the bundled booster categories")
});

impl Costs {
    fn factor(&self) -> f64 {
        self.cost_scaling_factor.unwrap_or(1.0)
    }

    /// Each build costs the same.
    fn linear(&self) -> bool {
        let f = self.factor();
        f <= 0.0 || (f - 1.0).abs() < 1e-9
    }

    fn uses_left(&self, used: i32) -> i64 {
        self.max_uses
            .map_or(i64::MAX, |max| (max - i64::from(used.max(0))).max(0))
    }

    /// A part's cost over `n` builds, `used` made already.
    fn part(&self, base: i64, used: i32, n: i64) -> i64 {
        if n <= 0 || base <= 0 {
            return 0;
        }
        if self.linear() {
            return base.saturating_mul(n);
        }
        let f = self.factor();
        let k = used.max(0);
        let n = n.min(i64::from(i32::MAX)) as i32;
        (base as f64 * (f.powi(k) - f.powi(k + n)) / (1.0 - f)).round() as i64
    }

    /// How many builds the stock pays for (none: no parts to judge by).
    fn affordable(&self, used: i32, stock: &dyn Fn(&str) -> i64) -> Option<i64> {
        if self.parts.is_empty() {
            return None;
        }
        let left = self.uses_left(used);
        if left == 0 {
            return Some(0);
        }
        if self.parts.iter().all(|(_, n)| *n <= 0) {
            return (left < i64::MAX).then_some(left);
        }
        if self.linear() {
            let most = (self.parts.iter())
                .filter(|(_, n)| *n > 0)
                .map(|(loot, n)| stock(loot) / n)
                .min()
                .unwrap_or(0);
            return Some(most.min(left));
        }
        let pays =
            |n| (self.parts.iter()).all(|(loot, base)| stock(loot) >= self.part(*base, used, n));
        Some(
            (1..=left.min(10_000))
                .take_while(|&n| pays(n))
                .last()
                .unwrap_or(0),
        )
    }

    /// What keeps `n` builds from being paid: used up, or the first part short.
    fn shortfall(&self, used: i32, n: i64, stock: &dyn Fn(&str) -> i64) -> Option<String> {
        let left = self.uses_left(used);
        if left < n {
            return Some(match (left, self.max_uses) {
                (0, Some(max)) => format!("used up ({used}/{max})"),
                _ => format!("only {left} use(s) left"),
            });
        }
        (self.parts.iter()).find_map(|(loot, base)| {
            let (have, need) = (stock(loot), self.part(*base, used, n));
            (have < need).then(|| format!("{loot} {have}/{need}"))
        })
    }

    /// After a build is collected, not again until it could be done.
    fn cooldown(&self) -> Ms {
        match self.build_time_sec {
            t if t <= 0 => COOLDOWN_DEFAULT,
            t => COOLDOWN_MIN.max(t as Ms * 1000),
        }
    }
}

/// Each part (loot, held, needed), and the builds affordable.
pub type Card = (Vec<(String, i64, i64)>, Option<i64>);

/// What a recipe (made `used` times already) asks for one build, each part with what the stock
/// holds and needs, and how many builds the stock pays for; none for a recipe not catalogued.
pub fn card(world: &World, recipe: &str) -> Option<Card> {
    let costs = COSTS.get(recipe)?;
    let used = used(world, recipe);
    let parts = (costs.parts.iter())
        .map(|(loot, base)| (loot.clone(), stock(world, loot), costs.part(*base, used, 1)))
        .collect();
    Some((parts, costs.affordable(used, &|loot| stock(world, loot))))
}

/// What a recipe makes, by loot id.
pub fn produces(recipe: &str) -> Option<String> {
    COSTS
        .get(recipe)?
        .produces
        .as_ref()
        .map(|(loot, _)| loot.clone())
}

/// A booster's category (`DAMAGE`) and its boost in percent.
pub fn booster_boost(loot: &str) -> Option<(&'static str, f64)> {
    let b = &*BOOSTERS;
    let category = b.categories.get(loot)?;
    Some((
        category.as_str(),
        b.factors.get(loot).copied().unwrap_or(0.0),
    ))
}

/// What there is of a part: the inventory's, not what's fitted.
fn stock(world: &World, loot: &str) -> i64 {
    (world.inventory.values())
        .filter(|i| i.loot == loot && i.hangar == 0)
        .map(|i| i.amount)
        .sum()
}

/// How often a recipe was built.
fn used(world: &World, recipe: &str) -> i32 {
    world.recipe_builds.get(recipe).map_or(0, |b| b.1)
}

/// A rule's recipe's costs, and how often it was built; none without the inventory to judge by.
fn costs<'a>(rule: &AssemblyRule, world: &World) -> Option<(&'a Costs, i32)> {
    let costs = COSTS.get(&rule.recipe)?;
    (!world.inventory.is_empty()).then_some((costs, used(world, &rule.recipe)))
}

/// How many of what a recipe makes there are.
enum Have {
    /// Not known yet.
    Unknown,
    /// It makes nothing known.
    Nothing,
    /// The product, how many owned and in the making, and how many a build makes.
    Some(String, i64, i64),
}

/// How many of what the recipe makes there are, owned and in the making.
fn have(rule: &AssemblyRule, world: &World) -> Have {
    let Some((product, each)) = COSTS.get(&rule.recipe).and_then(|c| c.produces.clone()) else {
        return Have::Nothing;
    };
    let Some(held) = held(world, &product) else {
        return Have::Unknown;
    };
    let making = match world.recipes.get(&rule.recipe) {
        Some(Recipe::Building | Recipe::Ready) => {
            let amount = world.recipe_builds.get(&rule.recipe).map_or(0, |b| b.0);
            amount.max(0) * each.max(1)
        }
        _ => 0,
    };
    Have::Some(product, held + making, each)
}

/// How many to build: the amount, or as many as affordable up to it, and no more than the stock
/// goal has room for.
fn build_amount(rule: &AssemblyRule, world: &World) -> i64 {
    let mut n = i64::from(rule.amount.max(1));
    if rule.as_many_as_affordable
        && let Some((costs, used)) = costs(rule, world)
        && let Some(most) = costs.affordable(used, &|loot| stock(world, loot))
    {
        n = n.min(most);
    }
    if rule.stock_target == 0 {
        return n;
    }
    match have(rule, world) {
        Have::Unknown => 0,
        Have::Nothing => n,
        Have::Some(_, have, each) => {
            let room = i64::from(rule.stock_target) - have;
            if room <= 0 {
                0
            } else {
                n.min((room + each.max(1) - 1) / each.max(1))
            }
        }
    }
}

#[derive(Debug, PartialEq, Clone)]
pub enum AssemblyOrder {
    /// The client's assembly opened (`SynthesisInventoryRequest`), as before using it.
    Open,
    Build {
        recipe: String,
        amount: i64,
    },
    Collect(String),
    /// An item (its id) raised to a level (as the game shows it) by an upgrade recipe.
    Upgrade {
        recipe: String,
        item: i64,
        to: i32,
    },
    /// Finished upgrades collected: by recipe and item id.
    CollectUpgrades(Vec<(String, i64)>),
}

#[derive(Default)]
pub struct AutoAssembly {
    checked_at: Option<Ms>,
    opened: bool,
    /// Builds asked for, when; the recipes a rule built.
    started: BTreeMap<String, Ms>,
    built: BTreeSet<String>,
    /// Each rule (by its recipe: one acts per recipe) rests until then.
    ready_at: BTreeMap<String, Ms>,
    collects: BTreeMap<String, u32>,
    parked: BTreeMap<String, Ms>,
    /// What each rule last waited for, so it's said once.
    blocked: BTreeMap<String, String>,
}

impl AutoAssembly {
    /// A new connection: the assembly opened again and no build waited on; the rests stay.
    pub fn joined(&mut self) {
        self.opened = false;
        self.started.clear();
    }

    /// `local`: the hour and the day of the week (0 Monday) where the user is.
    pub fn tick(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        local: (u32, usize),
        orders: &mut Orders,
    ) {
        let s = &profile.behaviours.assembly;
        let interval = secs(s.check_every_s.max(5));
        if !s.enabled || world.hero.is_none() || !due(self.checked_at, interval, now) {
            return;
        }
        self.checked_at = Some(now);
        // Builds the server started (or finished) are no longer waited on.
        self.started.retain(|id, _| {
            !matches!(
                world.recipes.get(id),
                Some(Recipe::Building | Recipe::Ready)
            )
        });
        let mut wanted = Vec::new();
        if s.auto_collect {
            self.sweep(world, s, now, &mut wanted);
        }
        let mut done = BTreeSet::new();
        for rule in &s.rules {
            if !rule.enabled || rule.recipe.is_empty() || done.contains(&rule.recipe) {
                continue;
            }
            if self.rule(rule, world, now, local, &mut wanted) {
                done.insert(rule.recipe.clone());
            }
        }
        if !wanted.is_empty() && !self.opened {
            self.opened = true;
            orders.assembly.push(AssemblyOrder::Open);
        }
        orders.assembly.extend(wanted);
    }

    /// Finished recipes of the rules collected (not those built ahead: their rules do that).
    fn sweep(
        &mut self,
        world: &World,
        s: &crate::api::AssemblySettings,
        now: Ms,
        out: &mut Vec<AssemblyOrder>,
    ) {
        let ours = |ahead: bool| -> BTreeSet<&str> {
            (s.rules.iter())
                .filter(|r| r.enabled && (!ahead || r.build_ahead))
                .map(|r| r.recipe.as_str())
                .collect()
        };
        let (rules, ahead) = (ours(false), ours(true));
        for (id, state) in &world.recipes {
            if *state != Recipe::Ready {
                if self.collects.remove(id).is_some() {
                    self.collected(id, s, now);
                }
                self.parked.remove(id);
                continue;
            }
            if !rules.contains(id.as_str()) || ahead.contains(id.as_str()) {
                continue;
            }
            if let Some(&until) = self.parked.get(id) {
                if now < until {
                    continue;
                }
                self.parked.remove(id);
                self.collects.remove(id);
            }
            let tries = self.collects.get(id).copied().unwrap_or(0) + 1;
            out.push(AssemblyOrder::Collect(id.clone()));
            self.collects.insert(id.clone(), tries);
            if tries >= COLLECT_TRIES {
                tracing::info!(
                    "assembly: {id} still finished after {tries} collects, resting it {} min",
                    COLLECT_PARK / 60_000
                );
                self.parked.insert(id.clone(), now + COLLECT_PARK);
            }
        }
    }

    /// A recipe collected: its rule's cooldown starts.
    fn collected(&mut self, id: &str, s: &crate::api::AssemblySettings, now: Ms) {
        if !self.built.remove(id) {
            return;
        }
        let rule = s.rules.iter().find(|r| r.enabled && r.recipe == id);
        let cooldown = match rule {
            Some(rule) => cooldown(rule),
            None => COSTS.get(id).map_or(COOLDOWN_DEFAULT, Costs::cooldown),
        };
        tracing::info!("assembly: collected {id} (cooldown {}m)", cooldown / 60_000);
        self.ready_at.insert(id.to_owned(), now + cooldown);
    }

    /// One rule: `true` if it acted on (or waits for) its recipe.
    fn rule(
        &mut self,
        rule: &AssemblyRule,
        world: &World,
        now: Ms,
        local: (u32, usize),
        out: &mut Vec<AssemblyOrder>,
    ) -> bool {
        let id = &rule.recipe;
        if self.ready_at.get(id).is_some_and(|&at| now < at) {
            return false;
        }
        let mut refused = false;
        if let Some(&at) = self.started.get(id) {
            if now < at + BUILD_WAIT {
                return true;
            }
            self.started.remove(id);
            refused = true;
        }
        let Some(state) = world.recipes.get(id).copied() else {
            return false;
        };
        let retry = mins(rule.retry_min.max(1));
        match state {
            // Collected by the sweep already: its cooldown starts once it's gone.
            Recipe::Ready if out.contains(&AssemblyOrder::Collect(id.clone())) => true,
            Recipe::Ready => {
                if rule.build_ahead && self.wait(rule, world, now, local, false) {
                    return true;
                }
                out.push(AssemblyOrder::Collect(id.clone()));
                self.built.remove(id);
                let rest = if rule.build_ahead { 0 } else { cooldown(rule) };
                self.ready_at.insert(id.clone(), now + rest);
                tracing::info!("assembly: collecting {id}");
                true
            }
            Recipe::Building => true,
            Recipe::Available if refused => {
                self.built.remove(id);
                tracing::info!(
                    "assembly: {id}: the server didn't start the build (not enough resources?); again in {}m",
                    rule.retry_min
                );
                self.ready_at.insert(id.clone(), now + retry);
                false
            }
            Recipe::Unavailable => {
                tracing::info!("assembly: {id} is unavailable, resting it a day");
                self.ready_at.insert(id.clone(), now + UNAVAILABLE_WAIT);
                false
            }
            Recipe::Available => {
                // Built ahead, only the stock goal holds the build: the rest the collect.
                if self.wait(rule, world, now, local, rule.build_ahead) {
                    return false;
                }
                let amount = build_amount(rule, world);
                let short = costs(rule, world).and_then(|(costs, used)| {
                    costs.shortfall(used, amount.max(1), &|loot| stock(world, loot))
                });
                if amount <= 0 || short.is_some() {
                    let short = short.unwrap_or_else(|| "nothing affordable".into());
                    tracing::info!(
                        "assembly: {id}: missing resources ({short}); again in {}m",
                        rule.retry_min
                    );
                    self.ready_at.insert(id.clone(), now + retry);
                    return false;
                }
                out.push(AssemblyOrder::Build {
                    recipe: id.clone(),
                    amount,
                });
                self.started.insert(id.clone(), now);
                self.built.insert(id.clone());
                let most = if rule.as_many_as_affordable {
                    format!(" (as many as affordable, {} at most)", rule.amount)
                } else {
                    String::new()
                };
                tracing::info!("assembly: building {amount}x {id}{most}");
                true
            }
        }
    }

    /// Whether a condition of the rule isn't met, or only its stock goal (said once, and looked
    /// at again later).
    fn wait(
        &mut self,
        rule: &AssemblyRule,
        world: &World,
        now: Ms,
        local: (u32, usize),
        stock_only: bool,
    ) -> bool {
        let id = &rule.recipe;
        let why = if stock_only {
            stock_goal(rule, world)
        } else {
            blocked(rule, world, now, local)
        };
        let Some((why, recheck)) = why else {
            self.blocked.remove(id);
            return false;
        };
        if self.blocked.get(id) != Some(&why) {
            tracing::info!("assembly: {id} waits: {why}");
            self.blocked.insert(id.clone(), why);
        }
        self.ready_at.insert(id.clone(), now + recheck);
        true
    }
}

fn cooldown(rule: &AssemblyRule) -> Ms {
    match rule.cooldown_min {
        Some(m) => mins(m),
        None => COSTS
            .get(&rule.recipe)
            .map_or(COOLDOWN_DEFAULT, Costs::cooldown),
    }
}

/// The stock goal reached, or what there is not known.
fn stock_goal(rule: &AssemblyRule, world: &World) -> Option<(String, Ms)> {
    let target = i64::from(rule.stock_target);
    if target == 0 {
        return None;
    }
    match have(rule, world) {
        Have::Unknown => Some((
            format!("how many it makes isn't known, goal {target}"),
            RECHECK,
        )),
        Have::Some(product, have, _) if have >= target => {
            let name = short_loot(&product).to_owned();
            Some((format!("have {have} of {name}, goal {target}"), RECHECK))
        }
        Have::Some(..) | Have::Nothing => None,
    }
}

/// A map the rule may build on.
fn place(place: AssemblyPlace, map: u32) -> bool {
    match place {
        AssemblyPlace::AnyGate => GG_MAPS.contains(&map),
        AssemblyPlace::Escort => matches!(map, 430..=438 | 1439..=1459),
        AssemblyPlace::Hades => map == 203,
        AssemblyPlace::Blacklight => is_bl_map(map),
    }
}

/// A booster trigger not met: the category (or booster) still at so many percent, or with so
/// many minutes left.
fn booster(rule: &AssemblyRule, world: &World, now: Ms) -> Option<(String, Ms)> {
    let id = rule.booster.as_deref().filter(|b| !b.is_empty())?;
    let b = &*BOOSTERS;
    let running: Vec<(&str, i64)> = if id.starts_with("booster_") {
        world
            .booster_left(id, now)
            .map(|s| (id, s))
            .into_iter()
            .collect()
    } else {
        (world.boosters.keys())
            .filter(|loot| b.categories.get(*loot).is_some_and(|c| c == id))
            .filter_map(|loot| Some((loot.as_str(), world.booster_left(loot, now)?)))
            .collect()
    };
    if let Some(below) = rule.booster_below_percent {
        let pct: f64 = (running.iter())
            .map(|(loot, _)| b.factors.get(*loot).copied().unwrap_or(0.0))
            .sum();
        if pct >= f64::from(below) {
            return Some((format!("{id} at {pct:.0}%, needs < {below}%"), RECHECK));
        }
    }
    if let Some(below) = rule.booster_below_min {
        let mins = running.iter().map(|(_, s)| *s).max().unwrap_or(0) / 60;
        let below = i64::from(below);
        if mins >= below {
            let recheck = RECHECK.max(((mins - below) as Ms * 60_000).min(RECHECK_MAX));
            return Some((format!("{id} has {mins}m left, needs < {below}m"), recheck));
        }
    }
    None
}

/// The first of the rule's conditions not met, and when to look again.
fn blocked(
    rule: &AssemblyRule,
    world: &World,
    now: Ms,
    (hour, day): (u32, usize),
) -> Option<(String, Ms)> {
    if let Some(goal) = stock_goal(rule, world) {
        return Some(goal);
    }
    if !rule.only_on.is_empty()
        && !(rule.only_on.iter()).any(|&p| world.map_id.is_some_and(|m| place(p, m)))
    {
        return Some(("not on one of its maps".into(), RECHECK));
    }
    if !rule.days.get(day).copied().unwrap_or(true) {
        return Some(("not today".into(), RECHECK));
    }
    if let Some(want) = rule.hour
        && want != hour
    {
        return Some((format!("hour is {hour}, wants {want}"), RECHECK));
    }
    if let Some(boost) = booster(rule, world, now) {
        return Some(boost);
    }
    if let (Some(item), Some(below)) = (&rule.item, rule.item_below) {
        match held(world, item) {
            None => return Some((format!("how many {item} isn't known"), RECHECK)),
            Some(n) if n >= i64::from(below) => {
                return Some((format!("{n} {item}, needs fewer than {below}"), RECHECK));
            }
            Some(_) => {}
        }
    }
    if let Some(below) = rule.seprom_below {
        let n = world.ores.get(&SEPROM).copied().unwrap_or(0);
        if n >= i64::from(below) {
            return Some((format!("{n} Seprom, needs fewer than {below}"), RECHECK));
        }
    }
    None
}

/// How many of an item there are: in the inventory, else on the item bar; none if the inventory
/// is known and it isn't an item bar item.
fn held(world: &World, item: &str) -> Option<i64> {
    if world.inventory.values().any(|i| i.loot == item) {
        return Some(world.amount(item));
    }
    if let Some(on_bar) = world.menu.get(item) {
        return Some(on_bar.count);
    }
    let bar_item = ["tech_", "ammunition_", "equipment_extra_cpu_"]
        .iter()
        .any(|p| item.starts_with(p));
    (!world.inventory.is_empty() && !bar_item).then_some(0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;
    use orbiter_protocol::ShipInitializationCommand;

    #[test]
    fn builds_when_its_conditions_hold_then_collects_and_rests() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            ..Default::default()
        });
        world
            .recipes
            .insert("recipe_seprom".into(), Recipe::Available);
        world.ores.insert(SEPROM, 500);
        let mut profile = Profile::default();
        let a = &mut profile.behaviours.assembly;
        a.enabled = true;
        a.rules.push(AssemblyRule {
            enabled: true,
            recipe: "recipe_seprom".into(),
            seprom_below: Some(100),
            cooldown_min: Some(60),
            ..AssemblyRule::default()
        });
        let mut auto = AutoAssembly::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            auto.tick(world, &profile, now, (12, 0), &mut orders);
            orders.assembly
        };
        // Enough Seprom: waits.
        assert!(tick(&world, 0).is_empty());
        // Low: opened and built.
        world.ores.insert(SEPROM, 50);
        let build = AssemblyOrder::Build {
            recipe: "recipe_seprom".into(),
            amount: 1,
        };
        assert_eq!(tick(&world, 130_000), vec![AssemblyOrder::Open, build]);
        // Built, then finished: collected; once gone, an hour's rest.
        world.recipes.insert("recipe_seprom".into(), Recipe::Ready);
        assert_eq!(
            tick(&world, 160_000),
            vec![AssemblyOrder::Collect("recipe_seprom".into())]
        );
        world
            .recipes
            .insert("recipe_seprom".into(), Recipe::Available);
        assert!(tick(&world, 190_000).is_empty());
        assert!(tick(&world, 220_000).is_empty());
    }

    #[test]
    fn as_many_as_affordable_up_to_the_stock_goal_and_scaling_costs() {
        use crate::game::world::Item;
        let mut world = World::default();
        let item = |loot: &str, amount| Item {
            loot: loot.into(),
            amount,
            ..Item::default()
        };
        world
            .inventory
            .insert(1, item("resource_collectable_schism", 35));
        world
            .inventory
            .insert(2, item("resource_collectable_scrapium", 1000));
        world
            .inventory
            .insert(3, item("resource_collectable_agate-splinter", 11_000));
        let mut rule = AssemblyRule {
            recipe: "recipe_blueprint-seprom".into(),
            amount: 10,
            ..AssemblyRule::default()
        };
        assert_eq!(build_amount(&rule, &world), 10);
        rule.as_many_as_affordable = true;
        assert_eq!(build_amount(&rule, &world), 3);
        // 5000 Seprom a build: room for 7000 is two builds.
        rule.stock_target = 7000;
        assert_eq!(build_amount(&rule, &world), 2);
        world.inventory.insert(4, item("resource_ore_seprom", 7000));
        assert_eq!(build_amount(&rule, &world), 0);
        assert!(stock_goal(&rule, &world).is_some());
        // Costs rising by 1.1 a build: 5000, then 5500 after one built.
        let abr = &COSTS["recipe_blueprint-agate-abr-limited"];
        let stock = |_: &str| 11_000;
        assert_eq!(abr.affordable(0, &stock), Some(2));
        assert_eq!(abr.affordable(1, &stock), Some(1));
        assert_eq!(abr.affordable(3, &stock), Some(0));
        assert_eq!(
            abr.shortfall(1, 2, &stock).as_deref(),
            Some("resource_collectable_agate-splinter 11000/11550")
        );
    }

    #[test]
    fn a_booster_trigger_waits_for_its_category_to_run_low() {
        let mut world = World::default();
        let rule = AssemblyRule {
            booster: Some("DAMAGE".into()),
            booster_below_percent: Some(10),
            ..AssemblyRule::default()
        };
        assert!(booster(&rule, &world, 0).is_none());
        world.boosters.insert("booster_dmg-b01".into(), (3600, 0));
        assert!(booster(&rule, &world, 0).is_some());
        // Run out an hour later.
        assert!(booster(&rule, &world, 3_600_000).is_none());
        let rule = AssemblyRule {
            booster: Some("booster_dmg-b01".into()),
            booster_below_min: Some(30),
            ..AssemblyRule::default()
        };
        assert!(booster(&rule, &world, 0).is_some());
        assert!(booster(&rule, &world, 1_900_000).is_none());
    }
}
