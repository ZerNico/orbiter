//! PvP Helper: enemy players fought beside
//! whatever module runs, travelling too, by the PvP module's engagement: the profile's shared PvP
//! settings (targeting, misc, formation, engagement) with the helper's own radii.
//!
//! Zone-bound (its idle module, which holds the working map and nothing else, or the bot paused)
//! it takes the fight mode and orbits, and out of a fight lets go and idles as the PvP module.
//! Beside another module it only locks and fires (the module moves and picks the config), unless
//! Chase enemy is on. Smart shield repair refills the shield out of a fight either way. With
//! Attack while the bot is paused it fights only while the bot is paused, not
//! while it runs. It keeps the P.E.T. out.

use crate::api::Profile;
use crate::game::behaviours::pet::gear;
use crate::game::bot::{Module, Orders};
use crate::game::modules::npc_killer::Fight;
use crate::game::modules::pvp::{Ammo, Engagement};
use crate::game::world::{Ms, World};

pub struct PvpHelper {
    engagement: Engagement,
    /// It ran since asked last: the P.E.T. is kept out.
    engaged: bool,
}

impl PvpHelper {
    pub fn new(seed: u64) -> Self {
        Self {
            engagement: Engagement::new(seed),
            engaged: false,
        }
    }

    pub fn joined(&mut self) {
        self.engagement.joined();
    }

    /// The P.E.T. passive while a disruptor is on the hero.
    pub fn pet_gear(&self) -> Option<i16> {
        self.engagement.pet_passive.then_some(gear::PASSIVE)
    }

    /// Whether it ran since last asked: the P.E.T. is to be out.
    pub fn take_engaged(&mut self) -> bool {
        std::mem::take(&mut self.engaged)
    }

    /// What it's at (`describe`).
    pub fn describe(&self, world: &World) -> String {
        if self.engagement.repairing() {
            "repairing shield".into()
        } else if let Some(id) = self.engagement.target() {
            let name = world.ships.get(&id).map_or("", |s| s.name.as_str());
            format!("attacking {name}")
        } else if let Some(why) = self.engagement.drop_reason() {
            format!("watching, let the last target go: {why}")
        } else {
            "watching".into()
        }
    }

    /// Beside another module: what it's at while it fights or repairs.
    pub fn status(&self, world: &World) -> Option<String> {
        (self.engagement.repairing() || self.engagement.target().is_some())
            .then(|| format!("PvP Helper: {}", self.describe(world)))
    }

    /// Its idle module's status.
    pub fn module_status(&self, world: &World, profile: &Profile) -> String {
        if profile.behaviours.pvp_helper.enabled {
            format!("PvP Helper active, {}", self.describe(world))
        } else {
            "PvP Helper active, enable the PvP Helper behavior to fight".into()
        }
    }

    /// One tick; `zone_bound`: its idle module runs or the bot is paused; `paused`: the
    /// bot is paused. `true` while it fights a player.
    pub fn tick(
        &mut self,
        world: &World,
        profile: &Profile,
        zone_bound: bool,
        paused: bool,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let h = &profile.behaviours.pvp_helper;
        if !h.enabled || h.attack_with_bot_paused != paused || world.hero.is_none() {
            if self.engagement.target().is_some() {
                self.engagement.drop_target("off", world);
            }
            self.engagement.pet_passive = false;
            return false;
        }
        self.engaged = true;
        // The engagement reads the PvP settings off the profile: the shared ones, the radii its
        // own.
        let mut p = profile.clone();
        p.pvp.radius = h.radius;
        p.pvp.attack_radius = h.attack_radius;
        let e = &mut self.engagement;
        e.note_disruptor(world, &p);
        let moving = zone_bound || p.pvp.targeting.chase_enemy;
        if let Some(target) = e.find(world, &p, zone_bound, now) {
            if e.give_up(world, &p, now, orders) {
                return false;
            }
            let module_mode = orders.mode;
            let how = if moving { Fight::Orbit } else { Fight::Still };
            let ammo = Ammo {
                laser: &p.pvp.default_ammo,
                rsb: p.pvp.use_rsb,
            };
            e.fight_player(world, &p, target, ammo, h.radius, how, now, orders);
            if !moving {
                orders.mode = module_mode;
            }
            return true;
        }
        if zone_bound {
            e.idle(world, &p, now, orders);
        } else {
            e.repair_shield(world, &p, now, orders);
        }
        false
    }
}

/// The PvP Helper's idle module: the working map, held; the behaviour fights.
pub struct PvpHelperIdle;

impl Module for PvpHelperIdle {
    fn tick(&mut self, _world: &World, _profile: &Profile, _now: Ms, _orders: &mut Orders) {}
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ModuleKind;
    use crate::game::testing::world_with;

    fn profile() -> Profile {
        let mut profile = Profile::default();
        profile.behaviours.pvp_helper.enabled = true;
        profile.pvp.avoid_portals = false;
        profile
    }

    #[test]
    fn fires_beside_the_module_without_taking_its_moves_or_config() {
        let world = world_with(&[(2, 1300, "ship_goliath", 2)]);
        let profile = profile();
        let mut helper = PvpHelper::new(1);
        let mut orders = Orders {
            move_to: Some((5000, 5000)),
            mode: Some(profile.configs.roam),
            ..Orders::default()
        };
        assert!(helper.tick(&world, &profile, false, false, 100, &mut orders));
        assert!(orders.select.is_some() || orders.fire.is_some());
        assert_eq!(orders.move_to, Some((5000, 5000)));
        assert_eq!(orders.mode, Some(profile.configs.roam));
        assert_eq!(
            helper.status(&world).as_deref(),
            Some("PvP Helper: attacking p2")
        );
    }

    #[test]
    fn the_idle_module_orbits_and_chase_moves_too() {
        let world = world_with(&[(2, 1300, "ship_goliath", 2)]);
        let mut profile = profile();
        let mut helper = PvpHelper::new(1);
        let mut orders = Orders::default();
        assert!(helper.tick(&world, &profile, true, false, 100, &mut orders));
        assert!(orders.move_to.is_some() && orders.mode.is_some());
        // Chase enemy is the shared targeting's.
        profile.pvp.targeting.chase_enemy = true;
        let mut helper = PvpHelper::new(1);
        let mut orders = Orders::default();
        assert!(helper.tick(&world, &profile, false, false, 100, &mut orders));
        assert!(orders.move_to.is_some());
        assert_eq!(ModuleKind::PvpHelper.name(), "PvP Helper (idle module)");
    }

    #[test]
    fn its_own_radii_and_the_shared_targeting() {
        let world = world_with(&[(2, 1300, "ship_goliath", 2)]);
        let mut profile = profile();
        // The PvP module's attack radius isn't the helper's.
        profile.pvp.attack_radius = 100;
        let mut helper = PvpHelper::new(1);
        assert!(helper.tick(&world, &profile, false, false, 100, &mut Orders::default()));
        profile.behaviours.pvp_helper.attack_radius = 200;
        let mut helper = PvpHelper::new(1);
        assert!(!helper.tick(&world, &profile, false, false, 100, &mut Orders::default()));
        // Only respond to attacks, shared: p2 doesn't shoot.
        profile.behaviours.pvp_helper.attack_radius = 1250;
        profile.pvp.targeting.only_respond = true;
        let mut helper = PvpHelper::new(1);
        assert!(!helper.tick(&world, &profile, false, false, 100, &mut Orders::default()));
    }

    #[test]
    fn it_takes_over_a_player_the_module_fires_at() {
        // p3 is nearer, but the module fires at p2.
        let mut world = world_with(&[(2, 1300, "ship_goliath", 2), (3, 1100, "ship_goliath", 2)]);
        world.attacking = Some(2);
        let profile = profile();
        let mut helper = PvpHelper::new(1);
        assert!(helper.tick(&world, &profile, false, false, 100, &mut Orders::default()));
        assert_eq!(helper.engagement.target(), Some(2));
        // An NPC the module fights isn't taken over.
        let mut world = world_with(&[(3, 1100, "ship_goliath", 2)]);
        world.ships.get_mut(&3).unwrap().npc = true;
        world.attacking = Some(3);
        let mut helper = PvpHelper::new(1);
        assert!(!helper.tick(&world, &profile, false, false, 100, &mut Orders::default()));
    }

    #[test]
    fn off_or_in_the_wrong_run_state_does_nothing() {
        let world = world_with(&[(2, 1300, "ship_goliath", 2)]);
        let mut profile = profile();
        let mut helper = PvpHelper::new(1);
        // Running, but it attacks only while paused.
        profile.behaviours.pvp_helper.attack_with_bot_paused = true;
        assert!(!helper.tick(&world, &profile, false, false, 100, &mut Orders::default()));
        assert!(!helper.take_engaged());
        assert!(helper.tick(&world, &profile, false, true, 100, &mut Orders::default()));
        // It ran: the P.E.T. out.
        assert!(helper.take_engaged() && !helper.take_engaged());
        profile.behaviours.pvp_helper.enabled = false;
        assert!(!helper.tick(&world, &profile, false, true, 200, &mut Orders::default()));
        assert_eq!(helper.engagement.target(), None);
    }

    #[test]
    fn nobody_around_beside_a_module_only_refills_the_shield() {
        let mut world = world_with(&[]);
        world.hero.as_mut().unwrap().shield = 500;
        let profile = profile();
        let mut helper = PvpHelper::new(1);
        let mut orders = Orders::default();
        assert!(!helper.tick(&world, &profile, false, false, 100, &mut orders));
        // The offensive mode, its formation too.
        assert_eq!(orders.mode, Some(profile.configs.offensive));
        assert!(!orders.stop_firing);
    }

    #[test]
    fn what_it_says() {
        let mut world = world_with(&[(2, 1300, "ship_goliath", 2)]);
        let mut profile = profile();
        let mut helper = PvpHelper::new(1);
        assert_eq!(helper.describe(&world), "watching");
        assert_eq!(helper.status(&world), None);
        assert_eq!(
            helper.module_status(&world, &profile),
            "PvP Helper active, watching"
        );
        helper.tick(&world, &profile, true, false, 100, &mut Orders::default());
        assert_eq!(helper.describe(&world), "attacking p2");
        // Repairing goes first.
        world.hero.as_mut().unwrap().shield = 500;
        world.ships.remove(&2);
        helper.tick(&world, &profile, true, false, 200, &mut Orders::default());
        assert_eq!(helper.describe(&world), "repairing shield");
        world.hero.as_mut().unwrap().shield = 1000;
        helper.tick(&world, &profile, true, false, 300, &mut Orders::default());
        assert_eq!(
            helper.describe(&world),
            "watching, let the last target go: gone"
        );
        profile.behaviours.pvp_helper.enabled = false;
        assert_eq!(
            helper.module_status(&world, &profile),
            "PvP Helper active, enable the PvP Helper behavior to fight"
        );
    }
}
