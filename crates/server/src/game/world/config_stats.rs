//! What each ship config is worth, learned while flying it: its maximum shield and speed once it
//! has settled after a switch, and its laser volley (one salvo's damage on a player or NPC, per
//! laser ammo multiplier, smoothed). Kept per ship type, for PvP Defense's neural defender.

use std::collections::BTreeMap;

use orbiter_protocol::Message;

use super::{Ms, World};

/// After a switch, the shield counts after this (3 s with no shield), the speed after 3 s.
const SHIELD_SETTLE: Ms = 2000;
const SETTLE: Ms = 3000;
/// The volley's smoothing.
const VOLLEY_ALPHA: f64 = 0.1;

/// Per ship type, per config (1 and 2): max shield, speed, volley; -1 until seen.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct ConfigStats {
    all: BTreeMap<String, [[f64; 3]; 2]>,
    /// The config last seen and since when.
    seen: Option<(u8, Ms)>,
}

const SHIELD: usize = 0;
const SPEED: usize = 1;
const VOLLEY: usize = 2;

impl ConfigStats {
    fn slot(&mut self, ship: &str, config: u8) -> Option<&mut [f64; 3]> {
        let i = usize::from(config).checked_sub(1).filter(|&i| i < 2)?;
        let all = self.all.entry(ship.to_owned()).or_insert([[-1.0; 3]; 2]);
        Some(&mut all[i])
    }

    fn get(&self, ship: &str, config: u8, what: usize) -> f64 {
        let i = usize::from(config).wrapping_sub(1);
        (self.all.get(ship))
            .and_then(|c| c.get(i))
            .map(|c| c[what])
            .filter(|&v| v >= 0.0)
            .unwrap_or(f64::NAN)
    }

    /// Config `config`'s maximum shield on `ship`, NaN before seen.
    pub fn max_shield(&self, ship: &str, config: u8) -> f64 {
        self.get(ship, config, SHIELD)
    }

    pub fn speed(&self, ship: &str, config: u8) -> f64 {
        self.get(ship, config, SPEED)
    }

    /// One salvo per ammo multiplier.
    pub fn volley(&self, ship: &str, config: u8) -> f64 {
        self.get(ship, config, VOLLEY)
    }

    /// The hero in `config` now: once settled, its maximum shield (and unslowed speed) count.
    pub fn see(&mut self, ship: &str, config: u8, shield_max: i32, speed: Option<i32>, now: Ms) {
        let since = match self.seen {
            Some((c, since)) if c == config => since,
            _ => {
                self.seen = Some((config, now));
                return;
            }
        };
        let settled = now.saturating_sub(since);
        if settled
            < if shield_max > 0 {
                SHIELD_SETTLE
            } else {
                SETTLE
            }
        {
            return;
        }
        let Some(slot) = self.slot(ship, config) else {
            return;
        };
        slot[SHIELD] = f64::from(shield_max.max(0));
        if let Some(speed) = speed.filter(|&s| s > 0 && settled >= SETTLE) {
            slot[SPEED] = f64::from(speed);
        }
    }

    /// A salvo of `damage` from the hero's lasers in `config`, with an ammo of `multiplier`.
    pub fn see_volley(&mut self, ship: &str, config: u8, damage: i32, multiplier: u32) {
        if damage <= 0 || multiplier == 0 {
            return;
        }
        let volley = f64::from(damage) / f64::from(multiplier);
        if let Some(slot) = self.slot(ship, config) {
            slot[VOLLEY] = if slot[VOLLEY] < 0.0 {
                volley
            } else {
                slot[VOLLEY] + VOLLEY_ALPHA * (volley - slot[VOLLEY])
            };
        }
    }
}

/// The damage multiplier of a laser ammo: LCB-10 1 to UCB-100 4; 0 for the others (their
/// damage doesn't tell the lasers').
pub fn laser_multiplier(ammo: &str) -> u32 {
    match ammo {
        "ammunition_laser_lcb-10" => 1,
        "ammunition_laser_mcb-25" => 2,
        "ammunition_laser_mcb-50" => 3,
        "ammunition_laser_ucb-100" => 4,
        _ => 0,
    }
}

impl World {
    /// Every message: the config's shield and speed once settled, and the hero's laser hits on
    /// anyone as its volley.
    pub(super) fn apply_config_stats(&mut self, message: &Message, now: Ms) {
        let (Some(hero), Some(config)) = (&self.hero, self.config) else {
            return;
        };
        let ship = hero.ship_type.clone();
        let (hero_id, shield_max, speed) = (hero.user_id, hero.shield_max, hero.speed);
        (self.config_stats).see(&ship, config, shield_max, Some(speed), now);
        let hit = match message {
            Message::AttackHitCommand(h) => Some((
                h.attackerId,
                h.damage,
                h.attackType.as_ref().map(|t| t.attackTypeValue),
            )),
            Message::AttackHitNoLockCommand(h) => Some((
                h.attackerId,
                h.damage,
                h.attackType.as_ref().map(|t| t.attackTypeValue),
            )),
            _ => None,
        };
        if let Some((attacker, damage, kind)) = hit
            && attacker == hero_id
            && kind == Some(orbiter_protocol::AttackTypeModuleAttackType::LASER)
        {
            let multiplier = (self.menu.iter())
                .find(|(id, item)| item.selected && id.starts_with("ammunition_laser_"))
                .map_or(0, |(id, _)| laser_multiplier(id));
            (self.config_stats).see_volley(&ship, config, damage, multiplier);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn learns_a_config_once_settled() {
        let mut s = ConfigStats::default();
        s.see("ship_x", 1, 100_000, Some(400), 0);
        s.see("ship_x", 1, 100_000, Some(400), 1999);
        assert!(s.max_shield("ship_x", 1).is_nan());
        s.see("ship_x", 1, 100_000, Some(400), 2000);
        assert_eq!(s.max_shield("ship_x", 1), 100_000.0);
        assert!(s.speed("ship_x", 1).is_nan(), "speed after 3 s");
        s.see("ship_x", 1, 100_000, Some(400), 3000);
        assert_eq!(s.speed("ship_x", 1), 400.0);
        // A switch starts the settling again; config 2 has no shield: 3 s.
        s.see("ship_x", 2, 0, Some(500), 4000);
        s.see("ship_x", 2, 0, Some(500), 6500);
        assert!(s.max_shield("ship_x", 2).is_nan());
        s.see("ship_x", 2, 0, None, 7000);
        assert_eq!(s.max_shield("ship_x", 2), 0.0);
        assert!(s.speed("ship_x", 2).is_nan(), "slowed: not counted");
        assert!(s.max_shield("ship_y", 1).is_nan());
        assert!(s.max_shield("ship_x", 3).is_nan());
    }

    #[test]
    fn volleys_are_smoothed_per_multiplier() {
        let mut s = ConfigStats::default();
        s.see_volley("ship_x", 1, 40_000, 4);
        assert_eq!(s.volley("ship_x", 1), 10_000.0);
        s.see_volley("ship_x", 1, 20_000, 1);
        assert_eq!(s.volley("ship_x", 1), 11_000.0);
        s.see_volley("ship_x", 1, 99_999, 0);
        s.see_volley("ship_x", 1, 0, 4);
        assert_eq!(s.volley("ship_x", 1), 11_000.0);
        assert!(s.volley("ship_x", 2).is_nan());
        assert_eq!(laser_multiplier("ammunition_laser_ucb-100"), 4);
        assert_eq!(laser_multiplier("ammunition_laser_rsb-75"), 0);
    }
}
