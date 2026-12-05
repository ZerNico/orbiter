//! Travelling by the advanced jump CPU: when the way by portals is long enough, the hero goes to a
//! jump spot (the nearest gate, or its own base), stops, opens the star map and asks the CPU for
//! the map; the server counts down and puts it there.
//! Pure, like the module: the world and the time in, orders out.

use super::bot::Orders;
use super::world::{Ms, World};
use crate::game::company::is_bl_map;
use crate::game::geometry::{Nearest, distance};

/// The advanced jump CPU's item.
pub const JUMP_CPU: &str = "equipment_extra_cpu_ajp-01";
/// Asking for a map at most this often…
const SELECT_GAP: Ms = 2000;
/// …giving up on an answer after this (5000 ms)…
const ANSWER_TIMEOUT: Ms = 5000;
/// …and on the jump this long after its countdown (8000 ms).
const JUMP_TIMEOUT: Ms = 8000;
/// The countdown when the server doesn't say (10 s).
const COUNTDOWN: Ms = 10_000;
/// After a jump the CPU cools down this long (`CPU_SPECIALJUMP`, 120 s)…
const COOLDOWN: Ms = 120_000;
/// …refused for its cooldown, it tries again after this (30 s).
const BLOCKED_RETRY: Ms = 30_000;
/// Stopped at the spot this long before asking.
const SETTLE: Ms = 1000;
/// Broken off by a move, a wait before trying again (2 s).
const MOVED_RETRY: Ms = 2000;
/// A spot where an attack broke the jump off isn't used again for this long (10 min).
const SPOT_BAN: Ms = 600_000;
/// How near a gate (250) or the own base (800) the hero must be to jump from there.
const GATE_SPOT: f64 = 250.0;
/// Maps whose gates are hunting grounds: no jump spot there unless cloaked: 4-5.
const HUNTED_PORTAL_MAPS: [u32; 1] = [29];
const BASE_SPOT: f64 = 800.0;

#[derive(Debug, Clone, Copy, PartialEq, Default)]
enum State {
    #[default]
    Idle,
    /// Asked for a map, since then.
    Selecting { since: Ms },
    /// The server picked it; asked to jump, since then.
    Committing { since: Ms },
    /// Counting down: until then.
    Jumping { until: Ms },
}

#[derive(Default)]
pub struct JumpCpu {
    state: State,
    /// Not before then (cooldown, a refusal, a move breaking it off).
    blocked_until: Ms,
    /// Stopped at the spot since then.
    settled_since: Option<Ms>,
    /// Spots an attack broke a jump off at, until when.
    banned: Vec<((i32, i32), Ms)>,
    /// The server news last read (its time in the world).
    read: Option<Ms>,
}

/// The map to ask the CPU for to reach `target`: 5-x is reached from 4-5, a
/// faction's BL from its x-8.
pub fn approach(target: u32) -> u32 {
    match target {
        91..=94 => 29,
        306 => 20,
        307 => 24,
        308 => 28,
        other => other,
    }
}

impl JumpCpu {
    /// Whether the CPU is busy with a jump: travel leaves the ship to it.
    pub fn busy(&self) -> bool {
        self.state != State::Idle
    }

    /// One tick towards `to` (already checked worth it, see `Travel`): `true` while it has the
    /// ship, `false` when it can't jump now and the portals should do.
    pub fn tick(&mut self, world: &World, to: u32, now: Ms, orders: &mut Orders) -> bool {
        self.read_news(world, now, orders);
        let Some(hero) = &world.hero else {
            return false;
        };
        let here = hero.motion.at(now);
        match self.state {
            State::Jumping { until } => {
                if now >= until {
                    self.state = State::Idle;
                }
                return true;
            }
            State::Selecting { since, .. } | State::Committing { since } => {
                if now >= since + ANSWER_TIMEOUT {
                    self.state = State::Idle;
                    self.blocked_until = now + SELECT_GAP;
                }
                return true;
            }
            State::Idle => {}
        }
        let equipped = world
            .menu
            .get(JUMP_CPU)
            .is_some_and(|i| i.available && !i.blocked);
        let current = world.map_id.unwrap_or(0);
        // Out of a BL or 5-x by portal first; and never into another company's x-1.
        let other_x1 = matches!(to, 1 | 5 | 9) && (to - 1) / 4 + 1 != hero.faction as u32;
        if !equipped || now < self.blocked_until || is_special(current) || other_x1 || to == current
        {
            return false;
        }
        self.banned.retain(|&(_, until)| now < until);
        let Some(spot) = self.spot(world, here) else {
            return false;
        };
        if distance(here, spot.0) > spot.1 {
            self.settled_since = None;
            if distance(hero.motion.to, spot.0) > spot.1 {
                orders.move_to = Some(spot.0);
            }
            return true;
        }
        if hero.motion.moving(now) {
            orders.stop = true;
            self.settled_since = None;
            return true;
        }
        let settled = *self.settled_since.get_or_insert(now);
        if now < settled + SETTLE {
            return true;
        }
        // The star map, then the map asked for.
        orders.use_buttons.push("spacemap".into());
        orders.legacy.push(format!("JCPU|S|{to}"));
        self.state = State::Selecting { since: now };
        true
    }

    /// What the server said about the jump (legacy `0|A|JCPU|…` and `0|A|STM|…`).
    fn read_news(&mut self, world: &World, now: Ms, orders: &mut Orders) {
        let Some((at, news)) = &world.jump_cpu else {
            return;
        };
        if self.read == Some(*at) {
            return;
        }
        self.read = Some(*at);
        let news: Vec<&str> = news.iter().map(String::as_str).collect();
        let here = world.hero_at(now);
        match news.as_slice() {
            // Picked: jump.
            ["S", ..] if matches!(self.state, State::Selecting { .. }) => {
                orders.legacy.push("JCPU|J".into());
                self.state = State::Committing { since: now };
            }
            ["C", seconds, ..] => match seconds.parse::<i64>() {
                Ok(seconds) if seconds > 0 => {
                    let countdown = u64::try_from(seconds).map_or(COUNTDOWN, |s| s * 1000);
                    self.state = State::Jumping {
                        until: now + countdown + JUMP_TIMEOUT,
                    };
                }
                _ => self.state = State::Idle,
            },
            ["msg_cpu_jump_sequence_complete"] => {
                self.state = State::Idle;
                self.blocked_until = now + COOLDOWN;
            }
            ["error_cpu_jump_cancelled_through_move"] => {
                self.state = State::Idle;
                self.blocked_until = now + MOVED_RETRY;
            }
            ["error_cpu_jump_cancelled_through_attack"] => {
                self.state = State::Idle;
                if let Some(here) = here {
                    self.banned.push((here, now + SPOT_BAN));
                }
            }
            ["ttip_block_cooldown"] => {
                self.state = State::Idle;
                self.blocked_until = now + BLOCKED_RETRY;
            }
            _ => {}
        }
    }

    /// The nearest place to jump from, and how near counts: a gate, or the own base; not where
    /// an attack broke a jump off, nor a gate of a map whose gates are hunting grounds while
    /// the ship isn't cloaked. Not stations and asteroids, which the world doesn't tell
    /// apart yet.
    fn spot(&self, world: &World, here: (i32, i32)) -> Option<((i32, i32), f64)> {
        let banned = |at: (i32, i32)| self.banned.iter().any(|&(b, _)| distance(b, at) < 300.0);
        let faction = world.faction();
        let hunted = world
            .map_id
            .is_some_and(|m| HUNTED_PORTAL_MAPS.contains(&m))
            && !world.hero.as_ref().is_some_and(|h| h.cloaked);
        (world.portals.values())
            .filter(|_| !hunted)
            .map(|p| ((p.x, p.y), GATE_SPOT))
            .chain(
                (world.stations.values())
                    .filter(|s| s.hq() && s.faction == faction)
                    .map(|s| ((s.x, s.y), BASE_SPOT)),
            )
            .filter(|&(at, _)| !banned(at))
            .nearest(here, |a| a.0)
    }
}

/// A BL map or a 5-x map: the jump CPU doesn't start from there.
fn is_special(map: u32) -> bool {
    matches!(map, 91..=94) || is_bl_map(map)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{gate, with_hero};
    use orbiter_protocol::*;

    #[test]
    fn to_a_gate_stopped_then_the_star_map_the_map_and_the_jump() {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 5,
            factionId: 2,
            x: 5000,
            y: 5000,
            speed: 500,
            ..Default::default()
        });
        gate(&mut world, 1, (6000, 5000), 0);
        let mut cpu = JumpCpu::default();
        let tick = |cpu: &mut JumpCpu, world: &World, now| {
            let mut orders = Orders::default();
            let busy = cpu.tick(world, 13, now, &mut orders);
            (busy, orders)
        };
        // No CPU: the portals do.
        assert!(!tick(&mut cpu, &world, 0).0);
        world.apply(
            &Message::MenuItemStatusCommand(MenuItemStatusCommand {
                menuItemId: JUMP_CPU.into(),
                available: true,
                ..Default::default()
            }),
            0,
        );
        // To the gate first.
        let (busy, orders) = tick(&mut cpu, &world, 0);
        assert!(busy);
        assert_eq!(orders.move_to, Some((6000, 5000)));
        // There and settled: the star map, then the map.
        world.hero.as_mut().unwrap().motion = crate::game::world::Motion::still(6000, 5000);
        assert!(tick(&mut cpu, &world, 1000).1.legacy.is_empty());
        let (_, orders) = tick(&mut cpu, &world, 2000);
        assert_eq!(orders.use_buttons, ["spacemap"]);
        assert_eq!(orders.legacy, ["JCPU|S|13"]);
        // Picked: the jump.
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: "0|A|JCPU|S|13|0|0".into(),
            }),
            2500,
        );
        assert_eq!(tick(&mut cpu, &world, 2500).1.legacy, ["JCPU|J"]);
        // Done: cooling down, the portals do meanwhile.
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: "0|A|STM|msg_cpu_jump_sequence_complete".into(),
            }),
            14_000,
        );
        assert!(!tick(&mut cpu, &world, 14_000).0);
        assert!(!cpu.busy());
    }

    /// On 4-5 the gates are hunting grounds: no countdown at one unless cloaked.
    #[test]
    fn no_jump_spot_at_a_gate_of_4_5_unless_cloaked() {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 29,
            factionId: 1,
            x: 12000,
            y: 13000,
            speed: 500,
            ..Default::default()
        });
        gate(&mut world, 1, (12200, 13300), 0);
        world.apply(
            &Message::MenuItemStatusCommand(MenuItemStatusCommand {
                menuItemId: JUMP_CPU.into(),
                available: true,
                ..Default::default()
            }),
            0,
        );
        let mut cpu = JumpCpu::default();
        assert!(!cpu.tick(&world, 13, 0, &mut Orders::default()));
        world.hero.as_mut().unwrap().cloaked = true;
        let mut orders = Orders::default();
        assert!(cpu.tick(&world, 13, 0, &mut orders));
        assert_eq!(orders.move_to, Some((12200, 13300)));
    }
}
