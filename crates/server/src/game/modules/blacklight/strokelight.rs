//! Strokelight's own rules: bosses another player owns skipped, and the collect config as its hull
//! runs low.

use std::collections::BTreeMap;

use super::{Blacklight, Boss};
use crate::api::BlSettings;
use crate::game::world::{Ms, World, secs};

/// Skip Strokelights we don't own: ours not confirmed this long after our first shot, it's
/// another's; left alone this long.
const OWNED_WITHIN: Ms = 500;
const SKIP_HOLD: Ms = 1_800_000;
/// Strokelight's collect config held at least this long.
const COLLECT_HOLD_MIN: Ms = 5000;

/// Strokelight: bosses another player holds, since; our first shot at the boss; a spawn locked on,
/// ticks left; the collect config until.
#[derive(Debug, Default)]
pub(super) struct Strokelight {
    pub(super) skipped: BTreeMap<i32, Ms>,
    first_shot: Option<(i32, Ms)>,
    pub(super) lock: Option<(i32, u8)>,
    pub(super) collect_until: Ms,
}

impl Blacklight {
    /// Skip Strokelights we don't own: the server says another holds it, or never said we do 500 ms
    /// after our first shot; then it's left for 30 min and the map left as after a kill.
    pub(super) fn ownership(&mut self, world: &World, s: &BlSettings, now: Ms) {
        let (Some(id), Some(hero)) = (self.boss_id, &world.hero) else {
            self.strokelight.first_shot = None;
            return;
        };
        if self
            .strokelight
            .first_shot
            .is_some_and(|(shot, _)| shot != id)
        {
            self.strokelight.first_shot = None;
        }
        if world.attacking == Some(id) && self.strokelight.first_shot.is_none() {
            self.strokelight.first_shot = Some((id, now));
        }
        if self.boss != Boss::Strokelight || !s.map.skip_unowned_boss {
            return;
        }
        let Some(boss) = world.ships.get(&id) else {
            return;
        };
        let not_ours = match boss.lsh_owner {
            Some(owner) => owner != hero.user_id,
            None => self
                .strokelight
                .first_shot
                .is_some_and(|(_, at)| now.saturating_sub(at) >= OWNED_WITHIN),
        };
        if !not_ours {
            return;
        }
        tracing::info!(
            "black light: {} ({id}): skipping it (Skip bosses we don't own), moving on as after a kill",
            boss.name
        );
        self.strokelight
            .skipped
            .retain(|_, at| now < *at + SKIP_HOLD);
        self.strokelight.skipped.insert(id, now);
        (
            self.boss_id,
            self.strokelight.first_shot,
            self.strokelight.lock,
        ) = (None, None, None);
        self.killed_at = Some(now);
    }

    /// Strokelight's collect config: armed as its hull goes under Use collect config below NPC HP,
    /// held Keep collect config for seconds (5 at least).
    pub(super) fn collect_hold(
        &mut self,
        world: &World,
        s: &BlSettings,
        target: Option<i32>,
        now: Ms,
    ) {
        if self.boss != Boss::Strokelight
            || s.collect.collect_npc_percent == 0
            || target != self.boss_id
        {
            return;
        }
        let Some((hp, max)) = target
            .and_then(|id| world.ships.get(&id))
            .and_then(|n| n.hull)
        else {
            return;
        };
        if max > 0 && (hp as f64) < f64::from(s.collect.collect_npc_percent) / 100.0 * max as f64 {
            let hold = (secs(s.collect.collect_hold_s)).max(COLLECT_HOLD_MIN);
            if self.strokelight.collect_until <= now {
                tracing::info!(
                    "strokelight: under {}% hp - collect config for {} s",
                    s.collect.collect_npc_percent,
                    hold / 1000
                );
            }
            self.strokelight.collect_until = self.strokelight.collect_until.max(now + hold);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::super::*;
    use crate::api::ShipMode;
    use crate::game::testing::orders_of;

    #[test]
    fn a_strokelight_another_player_holds_is_skipped_and_left_as_after_a_kill() {
        let mut profile = Profile::default();
        profile.blacklight.map.skip_unowned_boss = true;
        let mut module = Blacklight::new(Boss::Strokelight, 1);
        let mut w = world(306, 1, 9000, 6000);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(&mut w, 50, "-=[ Strokelight Barrage ]=-", true, 9300, 6000);
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(aimed(&o), Some(50));
        // Shot at, never said to be ours: another's after 500 ms.
        w.attacking = Some(50);
        orders_of(&mut module, &w, &profile, 1100);
        let o = orders_of(&mut module, &w, &profile, 1500);
        assert_eq!(aimed(&o), Some(50));
        let o = orders_of(&mut module, &w, &profile, 1700);
        assert_ne!(aimed(&o), Some(50));
        assert!(module.strokelight.skipped.contains_key(&50) && module.killed_at == Some(1700));
        // Said to be ours: kept.
        let mut module = Blacklight::new(Boss::Strokelight, 1);
        w.ships.get_mut(&50).unwrap().lsh_owner = Some(1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        orders_of(&mut module, &w, &profile, 1000);
        let o = orders_of(&mut module, &w, &profile, 5000);
        assert_eq!(aimed(&o), Some(50));
        // Another's by the server: left at once.
        w.ships.get_mut(&50).unwrap().lsh_owner = Some(7);
        orders_of(&mut module, &w, &profile, 5100);
        assert!(module.strokelight.skipped.contains_key(&50));
    }

    #[test]
    fn a_strokelight_spawn_is_locked_and_attacked_at_once_twice() {
        let mut profile = Profile::default();
        profile.blacklight.ammo.double_lock_on_spawn = true;
        let mut module = Blacklight::new(Boss::Strokelight, 1);
        let mut w = world(306, 1, 9000, 6000);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(&mut w, 50, "-=[ Strokelight Barrage ]=-", true, 9300, 6000);
        let o = orders_of(&mut module, &w, &profile, 1000);
        // Direct attack off, yet fired with the lock.
        assert_eq!(o.fire.map(|f| f.target), Some(50));
        assert!(o.select.is_some());
        assert!(module.strokelight.lock.is_some());
        orders_of(&mut module, &w, &profile, 1100);
        assert!(module.strokelight.lock.is_none());
    }

    #[test]
    fn strokelight_low_puts_the_collect_config_on_for_a_while() {
        let mut profile = Profile::default();
        profile.configs.collect = ShipMode {
            config: 2,
            formation: None,
        };
        let mut module = Blacklight::new(Boss::Strokelight, 1);
        let mut w = world(306, 1, CENTRE.0, CENTRE.1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(
            &mut w,
            50,
            "-=[ Strokelight Barrage ]=-",
            true,
            CENTRE.0 + 200,
            CENTRE.1,
        );
        w.ships.get_mut(&50).unwrap().hull = Some((50, 100));
        let o = orders_of(&mut module, &w, &profile, 0);
        assert_ne!(o.mode, Some(profile.configs.collect));
        w.ships.get_mut(&50).unwrap().hull = Some((10, 100));
        let o = orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(o.mode, Some(profile.configs.collect));
        // Kept 13 s on, the boss gone.
        destroy(&mut w, 50);
        let o = orders_of(&mut module, &w, &profile, 13_500);
        assert_eq!(o.mode, Some(profile.configs.collect));
        let o = orders_of(&mut module, &w, &profile, 14_500);
        assert_ne!(o.mode, Some(profile.configs.collect));
    }
}
