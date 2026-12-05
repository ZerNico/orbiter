//! The ship config and drone formation, switched: whatever
//! part of the bot has the ship says which [`ShipMode`] it wants each tick, and this asks the
//! server for it until it says so. Pure, like the module: the world and the time in, orders out.

use std::collections::BTreeMap;

use super::bot::Orders;
use super::world::{Ms, World, due};
use crate::api::{Formation, ShipMode};

/// A config asked for again at most this often.
const CONFIG_COOLDOWN: Ms = 5000;
/// A formation asked for at most this often…
const FORMATION_COOLDOWN: Ms = 2500;
/// …and, asked this many times without the server switching,
/// only this often.
const FORMATION_IGNORED: u32 = 4;
const FORMATION_IGNORED_RETRY: Ms = 5000;

#[derive(Default)]
pub struct Loadout {
    config_at: Option<Ms>,
    formation_at: Option<Ms>,
    /// Formations asked for that the server hasn't switched to yet, and how often.
    unanswered: BTreeMap<&'static str, u32>,
    /// A config and a formation held over whatever is asked for, until then (Custom Events).
    held_config: Option<(u8, Ms)>,
    held_formation: Option<(Formation, Ms)>,
}

impl Loadout {
    /// Holds `config` (1 or 2), or swaps to the other one (0), until `until`.
    pub fn hold_config(&mut self, world: &World, config: u8, until: Ms) {
        let config = match config {
            0 if world.config == Some(1) => 2,
            0 => 1,
            config => config,
        };
        self.held_config = Some((config, until));
    }

    /// Holds `formation` until `until`.
    pub fn hold_formation(&mut self, formation: Formation, until: Ms) {
        self.held_formation = Some((formation, until));
    }

    /// Asks for `mode` (or what's held over it) if the ship isn't in it.
    pub fn set(&mut self, world: &World, mut mode: ShipMode, now: Ms, orders: &mut Orders) {
        if let Some((config, _)) = self.held_config.filter(|&(_, until)| now < until) {
            mode.config = config;
        }
        if let Some((formation, _)) = self.held_formation.filter(|&(_, until)| now < until) {
            mode.formation = Some(formation);
        }
        if world.config != Some(mode.config) && due(self.config_at, CONFIG_COOLDOWN, now) {
            orders.config = Some(mode.config);
            self.config_at = Some(now);
        }
        let Some(formation) = mode.formation else {
            return;
        };
        let item = formation.item();
        if world.formation.as_deref() == Some(item) {
            self.unanswered.remove(item);
            return;
        }
        // Not owned: nothing to ask for.
        if world.menu.get(item).is_some_and(|i| !i.available) {
            return;
        }
        let asked = self.unanswered.get(item).copied().unwrap_or(0);
        let wait = if asked >= FORMATION_IGNORED {
            FORMATION_IGNORED_RETRY
        } else {
            FORMATION_COOLDOWN
        };
        if !due(self.formation_at, wait, now) {
            return;
        }
        orders.use_items.push(item.to_owned());
        self.formation_at = Some(now);
        *self.unanswered.entry(item).or_default() += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::Formation;
    use orbiter_protocol::*;

    #[test]
    fn it_asks_for_the_config_and_formation_until_the_server_switches() {
        let mut world = World::default();
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: "0|A|CC|1".into(),
            }),
            0,
        );
        let mode = ShipMode::new(2, Formation::Turtle);
        let mut loadout = Loadout::default();
        let ask = |loadout: &mut Loadout, world: &World, now| {
            let mut orders = Orders::default();
            loadout.set(world, mode, now, &mut orders);
            orders
        };
        let orders = ask(&mut loadout, &world, 0);
        assert_eq!(orders.config, Some(2));
        assert_eq!(orders.use_items, ["drone_formation_f-01-tu"]);
        // Not again too soon.
        assert_eq!(ask(&mut loadout, &world, 2000), Orders::default());
        assert_eq!(ask(&mut loadout, &world, 2500).use_items.len(), 1);
        assert_eq!(ask(&mut loadout, &world, 5000).config, Some(2));
        // Switched: nothing more.
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: "0|A|CC|2".into(),
            }),
            6000,
        );
        world.apply(
            &Message::MenuItemStatusCommand(MenuItemStatusCommand {
                menuItemId: "drone_formation_f-01-tu".into(),
                selected: true,
                available: true,
                ..Default::default()
            }),
            6000,
        );
        assert_eq!(ask(&mut loadout, &world, 20_000), Orders::default());
    }

    #[test]
    fn a_hold_wins_over_the_mode_asked_for_until_it_ends() {
        let mut world = World::default();
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: "0|A|CC|1".into(),
            }),
            0,
        );
        let mode = ShipMode {
            config: 1,
            formation: None,
        };
        let mut loadout = Loadout::default();
        // Swapped: config 2 while held.
        loadout.hold_config(&world, 0, 10_000);
        loadout.hold_formation(Formation::Diamond, 10_000);
        let mut orders = Orders::default();
        loadout.set(&world, mode, 0, &mut orders);
        assert_eq!(orders.config, Some(2));
        assert_eq!(orders.use_items, ["drone_formation_f-07-di"]);
        // Over: the mode's again.
        world.config = Some(2);
        let mut orders = Orders::default();
        loadout.set(&world, mode, 10_000, &mut orders);
        assert_eq!(orders.config, Some(1));
    }
}
