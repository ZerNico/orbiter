//! The repair bot, switched on every tick apart from the module and the safety: when the hull isn't
//! full and nothing repairs it, the auto-repair CPU is switched on, or without one the repair
//! bot's own button pressed.
//! Pure, like the module: the world and the time in, orders out.

use crate::game::bot::Orders;
use crate::game::world::{Ms, World, due};

/// The auto-repair CPU's item.
pub const AUTO_REPAIR_CPU: &str = "equipment_extra_cpu_nc-rrb-x";
/// The repair bot's button on the action bar, available with one fitted.
pub const REPAIR_BOT: &str = "equipment_extra_repbot_rep";
/// At most this often…
const REPAIR_COOLDOWN: Ms = 3000;
/// …and not while under fire with the hull changed this recently.
const HP_CHANGE_COOLDOWN: Ms = 3000;

#[derive(Default)]
pub struct AutoRepair {
    used_at: Option<Ms>,
    /// The hull a tick ago, and when it last changed.
    hp: Option<i64>,
    hp_changed_at: Option<Ms>,
}

impl AutoRepair {
    /// One tick: switch the CPU, else the repair bot, on, if there and needed.
    pub fn tick(&mut self, world: &World, now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        if self.hp.is_some_and(|hp| hp != hero.hitpoints) {
            self.hp_changed_at = Some(now);
        }
        self.hp = Some(hero.hitpoints);
        let usable = |item| (world.menu.get(item)).filter(|i| i.available && !i.blocked);
        let Some((item, cpu)) = [AUTO_REPAIR_CPU, REPAIR_BOT]
            .into_iter()
            .find_map(|item| Some((item, usable(item)?)))
        else {
            return;
        };
        let on = cpu.selected;
        let changing = !due(self.hp_changed_at, HP_CHANGE_COOLDOWN, now);
        let attacked = world.under_fire();
        if hero.hitpoints >= hero.hitpoints_max
            || on
            || hero.repair_bot
            || (changing && attacked)
            || !due(self.used_at, REPAIR_COOLDOWN, now)
        {
            return;
        }
        orders.use_items.push(item.to_owned());
        self.used_at = Some(now);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;
    use orbiter_protocol::*;

    fn world(hp: i64) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            hitPoints: hp,
            hitMax: 1000,
            ..Default::default()
        });
        world.apply(
            &Message::MenuItemStatusCommand(MenuItemStatusCommand {
                menuItemId: AUTO_REPAIR_CPU.into(),
                available: true,
                ..Default::default()
            }),
            0,
        );
        world
    }

    fn uses(repair: &mut AutoRepair, world: &World, now: Ms) -> bool {
        let mut orders = Orders::default();
        repair.tick(world, now, &mut orders);
        !orders.use_items.is_empty()
    }

    #[test]
    fn a_damaged_hull_switches_the_cpu_on_unless_something_repairs() {
        let mut repair = AutoRepair::default();
        assert!(!uses(&mut repair, &world(1000), 0));
        let mut world = world(500);
        assert!(uses(&mut repair, &world, 0));
        // Not again within 3 s.
        assert!(!uses(&mut repair, &world, 2999));
        assert!(uses(&mut repair, &world, 3000));
        // On already, or the repair robot at it: nothing to do.
        world.menu.get_mut(AUTO_REPAIR_CPU).unwrap().selected = true;
        assert!(!uses(&mut repair, &world, 6000));
        world.menu.get_mut(AUTO_REPAIR_CPU).unwrap().selected = false;
        world.hero.as_mut().unwrap().repair_bot = true;
        assert!(!uses(&mut repair, &world, 9000));
    }

    #[test]
    fn without_the_cpu_the_repair_bots_button_is_pressed() {
        let mut repair = AutoRepair::default();
        let mut world = world(500);
        world.menu.remove(AUTO_REPAIR_CPU);
        assert!(!uses(&mut repair, &world, 0));
        world.apply(
            &Message::MenuItemStatusCommand(MenuItemStatusCommand {
                menuItemId: REPAIR_BOT.into(),
                available: true,
                ..Default::default()
            }),
            0,
        );
        let mut orders = Orders::default();
        repair.tick(&world, 0, &mut orders);
        assert_eq!(orders.use_items, [REPAIR_BOT]);
        // Repairing already: nothing to do.
        world.menu.get_mut(REPAIR_BOT).unwrap().selected = true;
        assert!(!uses(&mut repair, &world, 6000));
    }
}
