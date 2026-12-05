//! The BL PvP helper: an enemy player fought before, after or between the NPCs, by the BL PvP
//! settings.

use super::Blacklight;
use crate::api::Profile;
use crate::game::bot::Orders;
use crate::game::geometry::distance;
use crate::game::modules::npc_killer::Fight;
use crate::game::modules::pvp::{Ammo, clan_listed};
use crate::game::world::{Ms, Ship, World};

impl Blacklight {
    /// An enemy player to fight now, by the BL PvP settings and PvP helper.
    pub(super) fn enemy(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
    ) -> Option<(i32, Profile)> {
        let s = &profile.blacklight;
        let h = &s.pvp_helper;
        let mut p = profile.clone();
        p.pvp.targeting = s.pvp.clone();
        p.pvp.targeting.chase_enemy |= h.aggressive_chase_priority_targets;
        p.pvp.attack_radius = h.attack_radius;
        p.pvp.radius = h.enemy_radius;
        p.pvp.formation = s.pvp_formation.clone();
        let listed = |ship: &Ship| !ship.npc && clan_listed(&h.clan_whitelist, ship);
        // The whitelisted clans in sight, out of it for the pick.
        let id = self.pvp.find_but(world, &p, false, now, &listed)?;
        Some((id, p))
    }

    /// Fights the enemy player `id`, orbiting at the enemy radius; in the PvP smart formation's
    /// ladder, or with it off by the distance: the run config off a nearly dead enemy past twice
    /// the enemy radius, roam past three times it, else the attack config.
    pub(super) fn fight_enemy(
        &mut self,
        world: &World,
        (id, p): (i32, Profile),
        now: Ms,
        orders: &mut Orders,
    ) {
        let laser = p.npc_killer.default_laser.clone();
        let radius = p.blacklight.pvp_helper.enemy_radius;
        let how = Fight::Orbit;
        let ammo = Ammo {
            laser: &laser,
            rsb: false,
        };
        (self.pvp).fight_player(world, &p, id, ammo, radius, how, now, orders);
        if !p.pvp.formation.smart_formation {
            self.pvp.smart.forget();
            let enemy = world.ships.get(&id);
            let away = match (&world.hero, enemy) {
                (Some(h), Some(e)) => distance(h.motion.at(now), e.motion.at(now)),
                _ => 0.0,
            };
            let low = enemy
                .and_then(|e| e.hull)
                .is_some_and(|(hp, max)| max > 0 && (hp as f64) < 0.25 * max as f64);
            let r = f64::from(radius);
            orders.mode = Some(if low && away > 2.0 * r {
                p.configs.run
            } else if away > 3.0 * r {
                p.configs.roam
            } else {
                p.configs.offensive
            });
        }
        let name = world.ships.get(&id).map_or("", |s| s.name.as_str());
        self.status = format!("Attacking {name}");
        self.fought_at = now;
        self.roam = None;
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::super::*;
    use super::*;
    use crate::api::ShipMode;
    use crate::game::testing::orders_of;
    use orbiter_protocol::ShipCreateCommand;

    #[test]
    fn the_pvp_helper_fights_an_enemy_before_or_after_the_npcs() {
        let mut profile = Profile::default();
        profile.blacklight.pvp_helper.focus_enemy_first = true;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let mut w = world(306, 1, 9000, 6000);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(&mut w, 50, "-=[ Mindfire Behemoth ]=-", true, 9500, 6200);
        w.apply(
            &orbiter_protocol::Message::ShipCreateCommand(ShipCreateCommand {
                userId: 60,
                userName: "enemy".into(),
                typeId: "ship_goliath".into(),
                factionId: 2,
                x: 9300,
                y: 6000,
                ..Default::default()
            }),
            0,
        );
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(aimed(&o), Some(60));
        assert_eq!(module.status, "Attacking enemy");
        // After the big NPCs only: the boss first.
        profile.blacklight.pvp_helper.focus_enemy_first = false;
        profile.blacklight.pvp_helper.focus_enemy_after_big_npcs = true;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(aimed(&o), Some(50));
        // A whitelisted clan: never.
        profile.blacklight.pvp_helper.focus_enemy_first = true;
        profile.blacklight.pvp_helper.clan_whitelist = "[ABC]".into();
        w.ships.get_mut(&60).unwrap().clan_tag = "ABC".into();
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(aimed(&o), Some(50));
    }

    #[test]
    fn the_pvp_helper_fights_in_the_smart_formation_or_by_distance() {
        let mut profile = Profile::default();
        profile.blacklight.pvp_helper.focus_enemy_first = true;
        profile.configs.offensive = ShipMode::new(1, crate::api::Formation::Drill);
        let mut w = world(306, 1, 9000, 6000);
        let hero = w.hero.as_mut().unwrap();
        (hero.shield, hero.shield_max) = (100, 100);
        w.apply(
            &orbiter_protocol::Message::ShipCreateCommand(ShipCreateCommand {
                userId: 60,
                userName: "enemy".into(),
                typeId: "ship_goliath".into(),
                factionId: 2,
                x: 9300,
                y: 6000,
                ..Default::default()
            }),
            0,
        );
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(aimed(&o), Some(60));
        assert_eq!(o.mode, Some(profile.configs.offensive));
        profile.blacklight.pvp_formation.smart_formation = true;
        let o = orders_of(&mut module, &w, &profile, 2000);
        assert_eq!(
            o.mode.and_then(|m| m.formation),
            Some(crate::api::Formation::Ring)
        );
    }
}
