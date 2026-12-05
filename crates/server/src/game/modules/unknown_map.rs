//! The ???-Traveller: from a map the Jump CPU (JP-01/02) jumps from, its own x-2 by default, it
//! uses the CPU until it lands on the ??? map (42), counting the jumps; there it waits at the
//! nearest border, runs corner to corner while NPCs are on the map, or kills and collects as Kill &
//! Collect. Destroyed there, it goes back, or with "Keep travelling after death" off waits where it
//! comes back. Out of jumps, with "Buy Jump CPUs" on and no Jump CPU in the inventory, it buys a
//! JP-01 from the shop, once until one jumps again, and waits for it on the item bar, saying so.
//! Pure, like every module.

use super::KillCollect;
use crate::api::{OnArrival, Profile};
use crate::game::atlas::Atlas;
use crate::game::bot::{Module, Orders};
use crate::game::company::{company_map, home_map};
use crate::game::geometry::{Nearest, distance};
use crate::game::world::{Ms, World, due, map_name};

/// The ??? map.
pub const MAP: u32 = 42;
/// The Jump CPUs, the better first: the JP-02 jumps from more maps.
const JUMP_CPUS: [&str; 3] = [
    "equipment_extra_cpu_jp-02",
    "equipment_extra_cpu_jp-01",
    "equipment_extra_cpu_jp",
];
/// The border and the corners are this far inside the map (`BORDER`)…
const BORDER: i32 = 250;
/// …and reached within this.
const NEAR: f64 = 100.0;
/// After arriving on a map, no jump before this.
pub const JUMP_LOCK: Ms = 10_500;
/// The least time between two uses of the CPU.
const ATTEMPT_GAP: Ms = 2000;
/// No jumps left this long before it's believed.
const EMPTY_CONFIRM: Ms = 3000;
/// The Jump CPU bought (`JP_SHOP_ID`, the JP-01's).
const JP_SHOP_ID: &str = JUMP_CPUS[1];

pub struct UnknownMap {
    kill: KillCollect,
    /// The map it was on, and the one it last used the CPU on: arriving elsewhere is a jump.
    last_map: Option<u32>,
    fired_on: Option<u32>,
    jumps: u32,
    /// It has been on the ??? map.
    arrived: bool,
    /// It reached the border once (corner to corner from there on).
    on_border: bool,
    empty_since: Option<Ms>,
    attempt_at: Option<Ms>,
    /// A Jump CPU bought since one last jumped.
    bought: bool,
    status: String,
}

impl UnknownMap {
    pub fn new(seed: u64) -> Self {
        Self {
            kill: KillCollect::new(seed),
            last_map: None,
            fired_on: None,
            jumps: 0,
            arrived: false,
            on_border: false,
            empty_since: None,
            attempt_at: None,
            bought: false,
            status: String::new(),
        }
    }

    /// Out of jumps since `since`: a JP-01 bought with "Buy Jump CPUs" on and none in the
    /// inventory, once.
    fn restock(&mut self, world: &World, profile: &Profile, since: Ms, orders: &mut Orders) {
        let stocked = (world.inventory.values())
            .any(|i| i.hangar == 0 && i.amount > 0 && JUMP_CPUS.contains(&i.loot.as_str()));
        let answer = world.shop.answer(JP_SHOP_ID, since);
        self.bought |= answer.is_some_and(|a| a.ok);
        self.status = if !profile.unknown_map.auto_buy {
            "No Jump CPU jumps left".into()
        } else if self.bought || stocked {
            "No Jump CPU jumps left: fit one in the hangar".into()
        } else {
            orders.buy = Some(JP_SHOP_ID.into());
            match answer {
                Some(a) => format!("Buying a Jump CPU: refused {}", a.why),
                None => "Buying a Jump CPU".into(),
            }
        };
    }

    /// On the ??? map.
    fn arrived_tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        self.arrived = true;
        let on_arrival = profile.unknown_map.on_arrival;
        if on_arrival == OnArrival::Kill {
            self.kill.tick(world, profile, now, orders);
            self.status = "Killing NPCs on ???".into();
            return;
        }
        let Some(hero) = &world.hero else { return };
        orders.mode = Some(profile.configs.run);
        let here = hero.motion.at(now);
        let size = world.size();
        let border = nearest_border(here, size);
        let at_border = distance(here, border) < NEAR;
        if !at_border && (!self.on_border || on_arrival == OnArrival::Border) {
            orders.move_to = Some(border);
            self.status = "Going to the border".into();
            return;
        }
        self.on_border = true;
        if on_arrival == OnArrival::Border || !world.ships.values().any(|s| s.npc) {
            self.status = "Waiting at the border".into();
            return;
        }
        let corner = next_corner(here, size);
        if !(hero.motion.moving(now) && distance(here, corner) < NEAR) {
            orders.move_to = Some(corner);
        }
        self.status = "Running corner to corner".into();
    }
}

/// The Jump CPU on the item bar, and whether it's the JP-02.
pub(super) fn jump_cpu(world: &World) -> Option<(&'static str, &crate::game::world::MenuItem)> {
    JUMP_CPUS
        .into_iter()
        .find_map(|id| Some((id, world.menu.get(id).filter(|i| i.available)?)))
}

/// The CPU `cpu` doesn't jump from `map` (nor from the home map): off to the x-2 first.
fn needs_x2(map: u32, faction: i32, cpu: &str) -> bool {
    home_map(faction) == Some(map) || !jumps_from(map, cpu.ends_with("jp-02"))
}

/// Whether the CPU jumps from `map`: never from an x-1 nor 5-x; the JP-01 from 1-2 to 3-4 only, the
/// JP-02 from any other `a-b` map.
pub(super) fn jumps_from(map: u32, jp02: bool) -> bool {
    let name = map_name(map);
    let Some((a, b)) = name.split_once('-') else {
        return false;
    };
    let (Ok(a), Ok(b)) = (a.parse::<u32>(), b.parse::<u32>()) else {
        return false;
    };
    if b == 1 || a == 5 {
        return false;
    }
    jp02 || (a <= 3 && b <= 4)
}

/// The nearest point of the border, `BORDER` inside the map.
fn nearest_border((x, y): (i32, i32), (w, h): (i32, i32)) -> (i32, i32) {
    [(BORDER, y), (w - BORDER, y), (x, BORDER), (x, h - BORDER)]
        .into_iter()
        .nearest((x, y), |&p| p)
        .unwrap_or((x, y))
}

/// The nearest corner, or once there the next one clockwise.
fn next_corner(here: (i32, i32), (w, h): (i32, i32)) -> (i32, i32) {
    let corners = [
        (BORDER, BORDER),
        (w - BORDER, BORDER),
        (w - BORDER, h - BORDER),
        (BORDER, h - BORDER),
    ];
    let nearest = (0..4).nearest(here, |&a| corners[a]).unwrap_or(0);
    if distance(here, corners[nearest]) < NEAR {
        corners[(nearest + 1) % 4]
    } else {
        corners[nearest]
    }
}

impl Module for UnknownMap {
    /// Its x-2 when the CPU doesn't jump from here; nowhere when there's no CPU, or after a death
    /// on ??? with "Keep travelling after death" off.
    fn travel(&mut self, world: &World, profile: &Profile, _: &Atlas, _: Ms) -> Option<u32> {
        let (map, hero) = (world.map_id?, world.hero.as_ref()?);
        if map == MAP || (self.arrived && !profile.unknown_map.keep_travelling) {
            return None;
        }
        let (id, _) = jump_cpu(world)?;
        let x2 = company_map(2, hero.faction)?;
        needs_x2(map, hero.faction, id).then_some(x2)
    }

    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let (Some(map), Some(hero)) = (world.map_id, &world.hero) else {
            self.status = "Waiting for the map".into();
            return;
        };
        if self.last_map != Some(map) {
            if self.last_map.is_some() && self.fired_on == self.last_map {
                self.jumps += 1;
            }
            self.last_map = Some(map);
            self.fired_on = None;
        }
        if map == MAP {
            self.arrived_tick(world, profile, now, orders);
            return;
        }
        self.on_border = false;
        if self.arrived && !profile.unknown_map.keep_travelling {
            self.status = "Destroyed on ???: waiting".into();
            return;
        }
        let cpu = jump_cpu(world).filter(|(_, i)| i.count > 0);
        let Some((id, item)) = cpu else {
            let since = *self.empty_since.get_or_insert(now);
            if now >= since + EMPTY_CONFIRM {
                self.restock(world, profile, since, orders);
            } else {
                self.status = "Checking the Jump CPU".into();
            }
            return;
        };
        self.empty_since = None;
        self.bought = false;
        orders.mode = Some(profile.configs.run);
        let name = map_name(map);
        if needs_x2(map, hero.faction, id) {
            let x2 = company_map(2, hero.faction).map_or("?".into(), map_name);
            self.status = format!("Travelling to {x2}");
            return;
        }
        if now < world.map_since + JUMP_LOCK {
            self.status = format!("Settling on {name}");
            return;
        }
        if item.blocked {
            self.status = "Jump CPU cooling down".into();
            return;
        }
        if due(self.attempt_at, ATTEMPT_GAP, now) {
            self.attempt_at = Some(now);
            self.fired_on = Some(map);
            orders.use_items.push(id.to_owned());
        }
        self.status = format!("Jumping from {name} · {} jumps left", item.count);
    }

    fn status(&self, _: &Profile) -> Option<String> {
        let jumps = match self.jumps {
            0 => String::new(),
            1 => " · 1 jump".into(),
            n => format!(" · {n} jumps"),
        };
        Some(format!("{}{jumps}", self.status))
    }

    fn joined(&mut self) {
        self.last_map = None;
        self.fired_on = None;
        self.attempt_at = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{orders_of, spawn, with_hero};
    use orbiter_protocol::{
        MenuItemStatusCommand, Message, ShipCreateCommand, ShipInitializationCommand,
    };

    fn world(map: i32, x: i32, y: i32) -> World {
        with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map,
            factionId: 1,
            x,
            y,
            speed: 500,
            ..Default::default()
        })
    }

    fn cpu(world: &mut World, id: &str, count: i64) {
        world.apply(
            &Message::MenuItemStatusCommand(MenuItemStatusCommand {
                menuItemId: id.into(),
                available: true,
                counterValue: count,
                ..Default::default()
            }),
            0,
        );
    }

    #[test]
    fn out_of_jumps_it_buys_a_jp_01_once_until_one_jumps_again() {
        use orbiter_protocol::ShopItemBuyCommand;
        let profile = Profile::default();
        let mut module = UnknownMap::new(1);
        let mut w = world(2, 5000, 5000);
        cpu(&mut w, JP_SHOP_ID, 0);
        assert_eq!(orders_of(&mut module, &w, &profile, 0).buy, None);
        let orders = orders_of(&mut module, &w, &profile, EMPTY_CONFIRM);
        assert_eq!(orders.buy.as_deref(), Some(JP_SHOP_ID));
        assert_eq!(module.status.as_str(), "Buying a Jump CPU");
        // Refused: asked again (the shop backs off).
        let mut answer = ShopItemBuyCommand {
            lootId: JP_SHOP_ID.into(),
            resultId: 2,
            ..Default::default()
        };
        w.apply(&Message::ShopItemBuyCommand(answer.clone()), 4000);
        assert!(orders_of(&mut module, &w, &profile, 5000).buy.is_some());
        // Bought: not again, while it isn't fitted.
        answer.resultId = 1;
        w.apply(&Message::ShopItemBuyCommand(answer), 6000);
        assert_eq!(orders_of(&mut module, &w, &profile, 7000).buy, None);
        assert_eq!(
            module.status.as_str(),
            "No Jump CPU jumps left: fit one in the hangar"
        );
        // Fitted, used up again: bought again.
        cpu(&mut w, JP_SHOP_ID, 3);
        orders_of(&mut module, &w, &profile, 8000);
        cpu(&mut w, JP_SHOP_ID, 0);
        orders_of(&mut module, &w, &profile, 9000);
        let orders = orders_of(&mut module, &w, &profile, 9000 + EMPTY_CONFIRM);
        assert_eq!(orders.buy.as_deref(), Some(JP_SHOP_ID));
    }

    #[test]
    fn the_jp_01_jumps_from_x_2_to_x_4_the_jp_02_from_more() {
        // 1-1, 1-2, 1-4, 2-3, 1-5, 4-2, 5-1, ???.
        let maps = [1, 2, 4, 7, 17, 14, 91, MAP];
        let jp01: Vec<bool> = maps.iter().map(|&m| jumps_from(m, false)).collect();
        let jp02: Vec<bool> = maps.iter().map(|&m| jumps_from(m, true)).collect();
        assert_eq!(jp01, [false, true, true, true, false, false, false, false]);
        assert_eq!(jp02, [false, true, true, true, true, true, false, false]);
    }

    #[test]
    fn travels_to_x_2_settles_then_jumps_until_it_lands_on_the_unknown_map() {
        let mut profile = Profile::default();
        profile.unknown_map.auto_buy = false;
        let mut module = UnknownMap::new(1);
        let mut w = world(1, 5000, 5000);
        // No CPU: nowhere to go, and after a while it says so.
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), None);
        orders_of(&mut module, &w, &profile, 0);
        orders_of(&mut module, &w, &profile, EMPTY_CONFIRM);
        assert_eq!(module.status.as_str(), "No Jump CPU jumps left");
        // On 1-1 with a JP-01: to 1-2 first.
        cpu(&mut w, "equipment_extra_cpu_jp-01", 5);
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), Some(2));
        // On 1-2: settles, then uses the CPU, not again before the gap.
        let mut w = world(2, 5000, 5000);
        cpu(&mut w, "equipment_extra_cpu_jp-01", 5);
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), None);
        assert!(
            orders_of(&mut module, &w, &profile, 1000)
                .use_items
                .is_empty()
        );
        assert_eq!(module.status.as_str(), "Settling on 1-2");
        let orders = orders_of(&mut module, &w, &profile, JUMP_LOCK);
        assert_eq!(orders.use_items, ["equipment_extra_cpu_jp-01"]);
        assert!(
            orders_of(&mut module, &w, &profile, JUMP_LOCK + 1000)
                .use_items
                .is_empty()
        );
        // Landed on 1-1 instead: one jump, and back to 1-2.
        let w = world(1, 5000, 5000);
        orders_of(&mut module, &w, &profile, JUMP_LOCK + 3000);
        assert_eq!(module.jumps, 1);
        // Back on 1-2 it jumps again, and lands on ???: a second jump, and to the nearest border.
        let mut w = world(2, 5000, 5000);
        cpu(&mut w, "equipment_extra_cpu_jp-01", 4);
        assert_eq!(
            orders_of(&mut module, &w, &profile, 20_000).use_items.len(),
            1
        );
        let w = world(MAP as i32, 5000, 1000);
        let orders = orders_of(&mut module, &w, &profile, 30_000);
        assert_eq!(module.jumps, 2);
        assert_eq!(orders.move_to, Some((5000, BORDER)));
        assert_eq!(
            module.status(&profile).as_deref(),
            Some("Going to the border · 2 jumps")
        );
        // Destroyed there and back home: again, unless told not to.
        let mut w = world(1, 5000, 5000);
        cpu(&mut w, "equipment_extra_cpu_jp-01", 4);
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), Some(2));
        profile.unknown_map.keep_travelling = false;
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), None);
        assert_eq!(
            orders_of(&mut module, &w, &profile, 40_000),
            Orders::default()
        );
    }

    #[test]
    fn at_the_border_waits_or_runs_corner_to_corner_while_npcs_are_there() {
        let mut profile = Profile::default();
        let mut module = UnknownMap::new(1);
        let (w_, h) = World::default().size();
        let mut w = world(MAP as i32, 5000, BORDER);
        // At the border, no NPCs: it waits.
        let orders = orders_of(&mut module, &w, &profile, 0);
        assert_eq!(orders.move_to, None);
        assert_eq!(module.status.as_str(), "Waiting at the border");
        // An NPC: to the nearest corner, and from there the next one clockwise.
        spawn(
            &mut w,
            ShipCreateCommand {
                userId: 9,
                npc: true,
                x: 9000,
                y: 9000,
                ..Default::default()
            },
        );
        assert_eq!(
            orders_of(&mut module, &w, &profile, 0).move_to,
            Some((BORDER, BORDER))
        );
        let mut w2 = world(MAP as i32, BORDER, BORDER);
        w2.ships = w.ships.clone();
        assert_eq!(
            orders_of(&mut module, &w2, &profile, 0).move_to,
            Some((w_ - BORDER, BORDER))
        );
        // Off the border while running: no going back to it, unless waiting there.
        let mut w3 = world(MAP as i32, 5000, h / 2);
        w3.ships = w.ships.clone();
        assert_eq!(
            orders_of(&mut module, &w3, &profile, 0).move_to,
            Some((BORDER, BORDER))
        );
        profile.unknown_map.on_arrival = OnArrival::Border;
        assert_eq!(
            orders_of(&mut module, &w3, &profile, 0).move_to,
            Some((BORDER, h / 2))
        );
        // Kill NPCs: Kill & Collect has the ship.
        profile.unknown_map.on_arrival = OnArrival::Kill;
        orders_of(&mut module, &w3, &profile, 0);
        assert_eq!(module.status.as_str(), "Killing NPCs on ???");
    }
}
