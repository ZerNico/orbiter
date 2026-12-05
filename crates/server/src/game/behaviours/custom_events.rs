//! Custom Events: rules, tried in order each tick, whose
//! condition holding (for the delay) fires their actions one a tick, then rests for the
//! cooldown. At most one action every 500 ms in all; nothing while the jump CPU counts down. A
//! formation or ship config is held over every module's choice for the rule's hold time. A rule
//! that buys from the shop buys at most its "Max purchases" in a bot run, and once it has bought,
//! its condition must go false before it buys again. A rule's condition written as text
//! ([`expression`]) stands in for the dialog's; one that doesn't parse never fires.

use super::pet::{PetOrder, gear};
use crate::api::{CustomEventRule, Formation, Profile};
use crate::game::bot::{FleetAsk, Orders};
use crate::game::condition;
use crate::game::expression::{self, Expression, SyntaxError};
use crate::game::loadout::Loadout;
use crate::game::shop::Shop;
use crate::game::stats::Gain;
use crate::game::world::{Ms, World, due, secs};

/// Between any two actions.
const GAP: Ms = 500;
/// A text condition's timers start over after a gap this long between evaluations (paused, dead).
const TEXT_GAP: Ms = 2000;

/// The shop's items an action buys (`shop:<name>`), by name.
pub const SHOP_ITEMS: [(&str, &str); 1] = [("cl04k-xs", "equipment_extra_cpu_cl04k-xs")];

/// A rule's progress: the next action, since when its condition holds, when it last finished;
/// its purchases this run, one made in this sequence, and waiting for its condition to go false
/// after one (the ledger's).
#[derive(Default, Clone, Copy)]
struct Progress {
    cursor: usize,
    true_since: Option<Ms>,
    fired_at: Option<Ms>,
    purchases: u32,
    bought_now: bool,
    awaiting_reset: bool,
    capped_said: bool,
}

/// A rule's condition as text: parsed (again when it changes), its timers, and its verdict this
/// tick.
#[derive(Default)]
struct Text {
    source: String,
    parsed: Option<Result<Expression, SyntaxError>>,
    state: expression::State,
    holds: bool,
}

#[derive(Default)]
pub struct CustomEvents {
    rules: Vec<Progress>,
    texts: Vec<Text>,
    fired_at: Option<Ms>,
    /// The session's [`expression::STATS`], for `stat-type`.
    pub gains: [Gain; 4],
}

/// What a tick may touch besides its orders.
pub struct Reach<'a> {
    pub loadout: &'a mut Loadout,
    pub ask: &'a mut Vec<FleetAsk>,
    pub jumping: bool,
    /// The profile it runs on.
    pub profile: &'a str,
    pub shop: &'a mut Shop,
}

impl CustomEvents {
    pub fn tick(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
        mut reach: Reach<'_>,
    ) {
        let s = &profile.behaviours.custom_events;
        if !s.enabled || s.rules.is_empty() || world.hero.is_none() || world.death.is_some() {
            return;
        }
        self.rules.resize(s.rules.len(), Progress::default());
        self.texts.resize_with(s.rules.len(), Text::default);
        let target = (world.attacking.or(world.selected)).and_then(|id| world.ships.get(&id));
        // Every tick, ahead of the gap: an `after` or `until` keeps its time.
        let ctx = expression::Context {
            world,
            target,
            gains: &self.gains,
            now,
        };
        for (i, (rule, text)) in s.rules.iter().zip(self.texts.iter_mut()).enumerate() {
            text.holds = false;
            if !rule.enabled || rule.expression.trim().is_empty() {
                continue;
            }
            if text.parsed.is_none() || text.source != rule.expression {
                text.source.clone_from(&rule.expression);
                let parsed = expression::parse(&rule.expression);
                if let Err(e) = &parsed {
                    tracing::warn!(
                        "custom event: rule {}'s condition does not parse, so it never fires \
                         until fixed in the editor: {} in \"{}\"",
                        i + 1,
                        e.describe(),
                        rule.expression
                    );
                }
                text.parsed = Some(parsed);
            }
            let Some(Ok(parsed)) = &text.parsed else {
                continue;
            };
            if text
                .state
                .evaluated_at
                .is_some_and(|at| now.saturating_sub(at) > TEXT_GAP)
            {
                text.state.reset();
            }
            text.holds = parsed.evaluate(&ctx, &mut text.state) == Some(true);
        }
        if !due(self.fired_at, GAP, now) || reach.jumping {
            return;
        }
        let rules = s.rules.iter().zip(self.rules.iter_mut()).zip(&self.texts);
        for ((rule, progress), text) in rules {
            let holds = || {
                if rule.expression.trim().is_empty() {
                    condition::holds(&rule.condition, world, target, now)
                } else {
                    text.holds
                }
            };
            if !rule.enabled || rule.actions.is_empty() {
                continue;
            }
            let shop = rule.actions.iter().any(|a| a.starts_with("shop:"));
            if progress.awaiting_reset {
                if shop && holds() {
                    continue;
                }
                progress.awaiting_reset = false;
            }
            let cooldown = secs(rule.cooldown_s);
            if !due(progress.fired_at, cooldown, now) {
                progress.true_since = None;
                continue;
            }
            if !holds() {
                (progress.cursor, progress.true_since) = (0, None);
                continue;
            }
            let since = *progress.true_since.get_or_insert(now);
            if now < since + secs(rule.delay_s) {
                continue;
            }
            // The sequence from where it was: one action this tick; one that can't go, the next.
            let n = rule.actions.len();
            if progress.cursor >= n {
                progress.cursor = 0;
            }
            for _ in 0..n {
                let index = progress.cursor;
                let last = index == n - 1;
                progress.cursor = if last { 0 } else { index + 1 };
                let id = &rule.actions[index];
                let fired = fire(id, rule, progress, world, now, orders, &mut reach);
                if last {
                    (progress.fired_at, progress.true_since) = (Some(now), None);
                    progress.awaiting_reset |= std::mem::take(&mut progress.bought_now) && shop;
                }
                if fired {
                    tracing::info!("custom event: {id}");
                    self.fired_at = Some(now);
                    return;
                }
                if last {
                    break;
                }
            }
        }
    }
}

/// Fires one action, if it can go now.
fn fire(
    id: &str,
    rule: &CustomEventRule,
    progress: &mut Progress,
    world: &World,
    now: Ms,
    orders: &mut Orders,
    reach: &mut Reach<'_>,
) -> bool {
    let until = now + secs(rule.hold_s.max(1));
    if let Some(gear) = id.strip_prefix("pet-gear:") {
        let Some(gear) = gear::named(gear) else {
            return false;
        };
        if !world.pet.gears.get(&gear).copied().unwrap_or(false) {
            return false;
        }
        orders.pet.push(PetOrder::Gear(gear));
        return true;
    }
    if let Some(name) = id.strip_prefix("formation:") {
        let Some(formation) = Formation::ALL.into_iter().find(|f| snake(*f) == name) else {
            return false;
        };
        reach.loadout.hold_formation(formation, until);
        return true;
    }
    if let Some(config) = id.strip_prefix("ship-config:") {
        let config = match config {
            "1" => 1,
            "2" => 2,
            _ => 0,
        };
        reach.loadout.hold_config(world, config, until);
        return true;
    }
    if let Some(name) = id.strip_prefix("shop:") {
        let Some(&(_, loot)) = SHOP_ITEMS.iter().find(|(n, _)| *n == name) else {
            return false;
        };
        if progress.purchases >= rule.max_purchases.max(1) {
            if !std::mem::replace(&mut progress.capped_said, true) {
                tracing::info!(
                    "custom event: a rule has made {} purchase(s) this session, its cap. No more \
                     until the bot restarts",
                    progress.purchases
                );
            }
            return false;
        }
        if reach.shop.buy(loot, &world.shop, now, orders).is_err() {
            return false;
        }
        // Counted when sent, the answer never seen: a refused buy spends one too.
        progress.purchases += 1;
        progress.bought_now = true;
        return true;
    }
    if let Some(name) = id.strip_prefix("config-profile:") {
        // Not one it's on already.
        if name.trim().is_empty() || name == reach.profile {
            return false;
        }
        reach.ask.push(FleetAsk::Profile(name.to_owned()));
        return true;
    }
    // An item from the item bar: there, not on, ready, and some left of one that's spent.
    let Some(item) = world.menu.get(id) else {
        return false;
    };
    if !item.ready(id) || item.selected {
        return false;
    }
    orders.use_items.push(id.to_owned());
    true
}

/// A formation as an action names it, like `double_arrow`.
pub fn snake(formation: Formation) -> String {
    let camel = serde_json::to_value(formation)
        .ok()
        .and_then(|v| v.as_str().map(str::to_owned))
        .unwrap_or_default();
    let mut out = String::new();
    for c in camel.chars() {
        if c.is_ascii_uppercase() {
            out.push('_');
            out.push(c.to_ascii_lowercase());
        } else {
            out.push(c);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{Clause, Comparator, Subject};
    use crate::game::testing::with_hero;
    use crate::game::world::MenuItem;
    use orbiter_protocol::{Message, ShipInitializationCommand};

    #[test]
    fn action_names_resolve() {
        assert_eq!(snake(Formation::DoubleArrow), "double_arrow");
        assert_eq!(gear::named("combo_repair"), Some(11));
        assert_eq!(gear::named("heat_release"), Some(20));
    }

    #[test]
    fn fires_a_rules_actions_in_turn_while_it_holds_then_rests() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            ..Default::default()
        });
        let ready = MenuItem {
            available: true,
            activatable: true,
            count: 3,
            ..MenuItem::default()
        };
        world.menu.insert("tech_energy-leech".into(), ready.clone());
        world.menu.insert("ability_venom".into(), ready);
        let mut profile = Profile::default();
        let c = &mut profile.behaviours.custom_events;
        c.enabled = true;
        let mut rule = CustomEventRule {
            enabled: true,
            actions: vec!["tech_energy-leech".into(), "ability_venom".into()],
            cooldown_s: 10,
            ..CustomEventRule::default()
        };
        rule.condition.first = Clause {
            subject: Subject::HeroHpPercent,
            comparator: Comparator::AtMost,
            value: 50.0,
            ..Clause::default()
        };
        c.rules.push(rule);
        let (mut events, mut loadout) = (CustomEvents::default(), Loadout::default());
        let mut shop = Shop::default();
        let mut tick = |world: &World, now| {
            let (mut orders, mut ask) = (Orders::default(), Vec::new());
            let reach = Reach {
                loadout: &mut loadout,
                ask: &mut ask,
                jumping: false,
                profile: "default",
                shop: &mut shop,
            };
            events.tick(world, &profile, now, &mut orders, reach);
            orders.use_items
        };
        // Hull full: nothing.
        world.hero.as_mut().unwrap().hitpoints_max = 100;
        world.hero.as_mut().unwrap().hitpoints = 100;
        assert!(tick(&world, 0).is_empty());
        // Down to 40 %: the leech, then (500 ms on) Venom, then the cooldown.
        world.hero.as_mut().unwrap().hitpoints = 40;
        assert_eq!(tick(&world, 1000), vec!["tech_energy-leech".to_owned()]);
        assert!(tick(&world, 1200).is_empty());
        assert_eq!(tick(&world, 1600), vec!["ability_venom".to_owned()]);
        assert!(tick(&world, 5000).is_empty());
        assert_eq!(tick(&world, 11_700), vec!["tech_energy-leech".to_owned()]);
    }

    #[test]
    fn a_condition_as_text_stands_in_for_the_dialogs_and_one_that_does_not_parse_never_fires() {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            hitPoints: 100,
            hitMax: 100,
            ..Default::default()
        });
        let ready = MenuItem {
            available: true,
            activatable: true,
            count: 3,
            ..MenuItem::default()
        };
        world.menu.insert("tech_energy-leech".into(), ready);
        let mut profile = Profile::default();
        let c = &mut profile.behaviours.custom_events;
        c.enabled = true;
        // The dialog's condition (always) is set aside by the text: hull under half for 1 s.
        c.rules.push(CustomEventRule {
            enabled: true,
            actions: vec!["tech_energy-leech".into()],
            expression: "after(1, if(hp-type(hp-percent, health(hero())) < percent(50)))".into(),
            cooldown_s: 0,
            ..CustomEventRule::default()
        });
        let mut events = CustomEvents::default();
        let (mut loadout, mut shop) = (Loadout::default(), Shop::default());
        let mut tick = |profile: &Profile, world: &World, now| {
            let (mut orders, mut ask) = (Orders::default(), Vec::new());
            let reach = Reach {
                loadout: &mut loadout,
                ask: &mut ask,
                jumping: false,
                profile: "default",
                shop: &mut shop,
            };
            events.tick(world, profile, now, &mut orders, reach);
            orders.use_items
        };
        assert!(tick(&profile, &world, 0).is_empty());
        world.hero.as_mut().unwrap().hitpoints = 40;
        assert!(tick(&profile, &world, 100).is_empty());
        // Counted through the 500 ms gap; after a pause of over 2 s it starts over.
        assert_eq!(
            tick(&profile, &world, 1100),
            vec!["tech_energy-leech".to_owned()]
        );
        assert!(tick(&profile, &world, 4000).is_empty());
        assert_eq!(
            tick(&profile, &world, 5000),
            vec!["tech_energy-leech".to_owned()]
        );
        // Text that doesn't parse: never, whatever the dialog says.
        profile.behaviours.custom_events.rules[0].expression = "after(1, hero())".into();
        assert!(tick(&profile, &world, 9000).is_empty());
        // Blank again: the dialog's condition.
        profile.behaviours.custom_events.rules[0].expression = " ".into();
        assert_eq!(
            tick(&profile, &world, 9500),
            vec!["tech_energy-leech".to_owned()]
        );
    }

    #[test]
    fn paused_its_rules_alone_are_applied() {
        use crate::game::bot::{Crew, paused_tick};
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            hitPoints: 40,
            hitMax: 100,
            ..Default::default()
        });
        let ready = MenuItem {
            available: true,
            activatable: true,
            count: 3,
            ..MenuItem::default()
        };
        world.menu.insert("ability_venom".into(), ready);
        let mut profile = Profile::default();
        let c = &mut profile.behaviours.custom_events;
        (c.enabled, c.run_while_paused) = (true, true);
        let mut rule = CustomEventRule {
            enabled: true,
            actions: vec!["ability_venom".into()],
            ..CustomEventRule::default()
        };
        rule.condition.first = Clause {
            subject: Subject::HeroHpPercent,
            comparator: Comparator::AtMost,
            value: 50.0,
            ..Clause::default()
        };
        c.rules.push(rule);
        let mut crew = Crew::new(1);
        let sent = paused_tick(&mut crew, &mut world, (&profile, "default"), 1000);
        assert_eq!(sent.len(), 1, "{sent:?}");
        assert!(!matches!(sent[0], Message::MoveRequest(_)));
    }

    #[test]
    fn a_shop_rule_buys_up_to_its_cap_its_condition_going_false_between_buys() {
        use orbiter_protocol::{ShopItemBuyCommand, ShopItemCommand, ShopItemListCommand};
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            ..Default::default()
        });
        let cloak = "equipment_extra_cpu_cl04k-xs";
        world.apply(
            &Message::ShopItemListCommand(ShopItemListCommand {
                category: "extras".into(),
                itemList: vec![Some(Box::new(ShopItemCommand {
                    lootId: cloak.into(),
                    ..Default::default()
                }))],
                ..Default::default()
            }),
            0,
        );
        let mut profile = Profile::default();
        let c = &mut profile.behaviours.custom_events;
        c.enabled = true;
        let mut rule = CustomEventRule {
            enabled: true,
            actions: vec!["shop:cl04k-xs".into()],
            cooldown_s: 0,
            max_purchases: 2,
            ..CustomEventRule::default()
        };
        rule.condition.first = Clause {
            subject: Subject::HeroHpPercent,
            comparator: Comparator::AtMost,
            value: 50.0,
            ..Clause::default()
        };
        c.rules.push(rule);
        let (mut events, mut loadout, mut shop) =
            (CustomEvents::default(), Loadout::default(), Shop::default());
        let mut tick = |world: &World, now| {
            let (mut orders, mut ask) = (Orders::default(), Vec::new());
            let reach = Reach {
                loadout: &mut loadout,
                ask: &mut ask,
                jumping: false,
                profile: "default",
                shop: &mut shop,
            };
            events.tick(world, &profile, now, &mut orders, reach);
            orders.shop.len()
        };
        let answer = |world: &mut World, now| {
            let buy = ShopItemBuyCommand {
                lootId: cloak.into(),
                resultId: 1,
                ..Default::default()
            };
            world.apply(&Message::ShopItemBuyCommand(buy), now);
        };
        let hull = |world: &mut World, hp| world.hero.as_mut().unwrap().hitpoints = hp;
        world.hero.as_mut().unwrap().hitpoints_max = 100;
        hull(&mut world, 40);
        assert_eq!(tick(&world, 1000), 1);
        answer(&mut world, 1200);
        // Still low: no second buy until the hull has been up again.
        assert_eq!(tick(&world, 2000), 0);
        hull(&mut world, 90);
        assert_eq!(tick(&world, 3000), 0);
        hull(&mut world, 40);
        assert_eq!(tick(&world, 4000), 1);
        answer(&mut world, 4200);
        hull(&mut world, 90);
        tick(&world, 5000);
        hull(&mut world, 40);
        // Its cap of 2 is spent.
        assert_eq!(tick(&world, 6000), 0);
    }
}
