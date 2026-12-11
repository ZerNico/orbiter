//! The Auto CPU selector: keeps the repair-bot, auto-rocket, rocket-launcher, particle-cannon and
//! singularity-drive CPUs switched on, and without them (Fire manually without the CPU) fires
//! rockets, the launcher, the particle cannon and the singularity drive by hand while the lasers
//! are on a target, each only if its CPU is ticked. Pure, like the module: the world and the time in, orders out.

use std::collections::HashMap;

use super::repair::AUTO_REPAIR_CPU;
use crate::api::Profile;
use crate::game::bot::{Fire, Orders};
use crate::game::world::{Ms, World, due};

const ROCKET: &str = "equipment_extra_cpu_arol-x";
const LAUNCHER: &str = "equipment_extra_cpu_rllb-x";
const CANNON: &str = "equipment_extra_cpu_rg-sl";
const SINGULARITY: &str = "equipment_extra_cpu_ags-x";
/// A CPU is selected at most this often, this many times (`MAX_ATTEMPTS`)
/// until it's switched on or changes.
const RETRY: Ms = 5000;
const MAX_ATTEMPTS: u32 = 5;
/// By hand: rockets at most this often (1900 ms), the launcher, cannon and drive (4000 ms).
const ROCKET_GAP: Ms = 1900;
const ACTIVATE_GAP: Ms = 4000;

#[derive(Default)]
pub struct AutoCpu {
    /// Per CPU: tries to switch it on, the last one when, and whether it was usable then.
    tries: HashMap<&'static str, (u32, Ms, bool)>,
    /// When each thing was last fired by hand.
    fired: HashMap<&'static str, Ms>,
}

impl AutoCpu {
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let cpu = &profile.auto_cpu;
        if !cpu.enabled {
            return;
        }
        for (id, wanted) in [
            (AUTO_REPAIR_CPU, cpu.repair_bot),
            (ROCKET, cpu.rocket),
            (LAUNCHER, cpu.rocket_launcher),
            (CANNON, cpu.particle_cannon),
            (SINGULARITY, cpu.singularity_drive),
        ] {
            self.keep_on(world, id, wanted, now, orders);
        }
        if !cpu.manual_fallback {
            return;
        }
        // By hand, only while the lasers are on a target that's there.
        let Some(target) = world.attacking.and_then(|id| world.ships.get(&id)) else {
            return;
        };
        let on = |id: &str| world.menu.get(id).is_some_and(|i| i.selected);
        let rested = |fired: &HashMap<&str, Ms>, what: &str, gap: Ms| {
            due(fired.get(what).copied(), gap, now)
        };
        // Each only when its CPU is wanted: one switched off isn't fired by hand either.
        if cpu.rocket && !on(ROCKET) && rested(&self.fired, "rocket", ROCKET_GAP) {
            let (x, y) = target.motion.at(now);
            orders.rocket = Some(Fire {
                target: target.user_id,
                x,
                y,
            });
            self.fired.insert("rocket", now);
        }
        // The launcher itself, then the selected slug and spool ammo.
        if cpu.rocket_launcher
            && !on(LAUNCHER)
            && rested(&self.fired, "launcher", ACTIVATE_GAP)
            && let Some((id, _)) = (world.menu.iter())
                .find(|(id, i)| id.starts_with("equipment_weapon_rocketlauncher_") && i.usable())
        {
            orders.activate_items.push(id.clone());
            self.fired.insert("launcher", now);
        }
        for (cpu_id, wanted, prefix, what) in [
            (CANNON, cpu.particle_cannon, "ammunition_slug_", "cannon"),
            (
                SINGULARITY,
                cpu.singularity_drive,
                "ammunition_spool_",
                "singularity",
            ),
        ] {
            if !wanted || on(cpu_id) || !rested(&self.fired, what, ACTIVATE_GAP) {
                continue;
            }
            let ready = (world.menu.iter())
                .find(|(id, i)| id.starts_with(prefix) && i.selected && i.usable() && i.count > 0);
            if let Some((id, _)) = ready {
                orders.activate_items.push(id.clone());
                self.fired.insert(what, now);
            }
        }
    }

    /// Keeps a CPU selected: never switches one off.
    fn keep_on(
        &mut self,
        world: &World,
        id: &'static str,
        wanted: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(item) = world.menu.get(id) else {
            self.tries.remove(id);
            return;
        };
        let usable = item.available && !item.blocked;
        let entry = self.tries.entry(id).or_insert((0, 0, usable));
        if entry.2 != usable {
            *entry = (0, 0, usable);
        }
        if !usable {
            return;
        }
        if item.selected {
            entry.0 = 0;
            return;
        }
        if !wanted || entry.0 >= MAX_ATTEMPTS || (entry.0 > 0 && now < entry.1 + RETRY) {
            return;
        }
        entry.0 += 1;
        entry.1 = now;
        orders.use_items.push(id.to_owned());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::*;

    #[test]
    fn switches_cpus_on_and_fires_rockets_by_hand_without_one() {
        let mut profile = Profile::default();
        profile.auto_cpu.enabled = true;
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            ..Default::default()
        });
        world.apply(
            &Message::MenuItemStatusCommand(MenuItemStatusCommand {
                menuItemId: LAUNCHER.into(),
                available: true,
                ..Default::default()
            }),
            0,
        );
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                npc: true,
                x: 1000,
                y: 2000,
                ..Default::default()
            },
        );
        let mut cpu = AutoCpu::default();
        let tick = |cpu: &mut AutoCpu, world: &World, now| {
            let mut orders = Orders::default();
            cpu.tick(world, &profile, now, &mut orders);
            orders
        };
        // The launcher CPU on, again after 5 s, five times at most.
        assert_eq!(tick(&mut cpu, &world, 0).use_items, [LAUNCHER]);
        assert!(tick(&mut cpu, &world, 4999).use_items.is_empty());
        for at in 1..5 {
            assert_eq!(tick(&mut cpu, &world, at * 5000).use_items, [LAUNCHER]);
        }
        assert!(tick(&mut cpu, &world, 30_000).use_items.is_empty());
        // Firing at an NPC without the rocket CPU: rockets by hand.
        world.apply(
            &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                attackerId: 7,
                targetId: 9,
                ..Default::default()
            }),
            31_000,
        );
        let orders = tick(&mut cpu, &world, 31_000);
        assert_eq!(
            orders.rocket.map(|f| (f.target, f.x, f.y)),
            Some((9, 1000, 2000))
        );
        assert!(tick(&mut cpu, &world, 32_000).rocket.is_none());
        assert!(tick(&mut cpu, &world, 32_900).rocket.is_some());
    }

    #[test]
    fn a_cpu_switched_off_in_the_settings_isnt_fired_by_hand_either() {
        let mut profile = Profile::default();
        profile.auto_cpu.enabled = true;
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            ..Default::default()
        });
        for id in ["equipment_weapon_rocketlauncher_hst-2", "ammunition_slug_x"] {
            world.apply(
                &Message::MenuItemStatusCommand(MenuItemStatusCommand {
                    menuItemId: id.into(),
                    available: true,
                    selected: true,
                    activatable: true,
                    counterValue: 10,
                    ..Default::default()
                }),
                0,
            );
        }
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                npc: true,
                ..Default::default()
            },
        );
        world.apply(
            &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                attackerId: 7,
                targetId: 9,
                ..Default::default()
            }),
            0,
        );
        let tick = |profile: &Profile| {
            let mut orders = Orders::default();
            AutoCpu::default().tick(&world, profile, 0, &mut orders);
            orders
        };
        let on = tick(&profile);
        assert!(on.rocket.is_some());
        assert_eq!(
            on.activate_items,
            ["equipment_weapon_rocketlauncher_hst-2", "ammunition_slug_x"]
        );
        profile.auto_cpu.rocket = false;
        profile.auto_cpu.rocket_launcher = false;
        profile.auto_cpu.particle_cannon = false;
        let off = tick(&profile);
        assert!(off.rocket.is_none());
        assert!(off.activate_items.is_empty());
    }
}
