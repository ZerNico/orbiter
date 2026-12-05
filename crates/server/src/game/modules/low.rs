//! The LoW Gate module on the gate engine (see [`super::gate`]): the LoW group gate.
//!
//! Outside, the ship goes to its company's X-3. With the LoW portal there and a group of at least
//! [`MIN_GROUP`], the leader opens the instance through it; a member jumps once the leader's
//! inside, and waits meanwhile. Inside, with "Wait for group members" and the map clear, the
//! group's waited for (everyone on the map, at most 5 min from coming in). Until the Century
//! Falcon comes, the relays are charged one at a time (the nearest not yet charged to the map's
//! middle; full hull is charged) with "Relay charging ammo", round it out to 450 off; with NPCs up,
//! the engine fights them first. Then the engine: the Falcon and its NPCs, the boxes and the way
//! out. "Just park inside (dead weight)": nothing fought inside, the hero roams the bottom-left
//! corner.
//!
//! The map is 200 ("LoW"), its portal design 34 on X-3; the boss is the Century Falcon (game.xml).
//! Guesses: the group needs [`MIN_GROUP`]; the relays are the `relay_station` assets, charged at
//! full hull; the anchor is the map's middle, where it also roams; the NPC rows are the NPC
//! table's. It has no day, no "no attempts" action and no Auto Rotation rule.

use super::gate::{Entry, Floor, Gate, GateKind, GateRun, Outside, Tuning, around};
use crate::api::{BoardGate, Profile};
use crate::game::behaviours::group::BoardHold;
use crate::game::bot::{Fire, Orders, Select};
use crate::game::company::company_map;
use crate::game::geometry::{Nearest, bearing, distance, point};
use crate::game::rng::Rng;
use crate::game::said::Shown;
use crate::game::world::{Ms, World, due, map_name};

/// The LoW Gate module.
pub type LowGate = GateRun<Low>;

impl LowGate {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Low::new(seed), seed)
    }
}

const MAP: u32 = 200;
/// The LoW: one map, by design 34 from the X-3 maps.
static LOW: Gate = Gate {
    key: "low",
    maps: &[MAP],
    entry: Entry::Portal(34),
};
/// The group it needs (a guess).
pub const MIN_GROUP: usize = 2;
/// The boss.
const BOSS: &str = "Century Falcon";
/// The relays: asset type `RELAY_STATION`; this many in all.
const RELAY: &str = "relay_station";
const RELAYS: usize = 4;
/// The group's waited for this long at most.
const GROUP_WAIT: Ms = 300_000;
/// Charging a relay: this far off it, closing at most half of it a step.
const RELAY_FAR: f64 = 450.0;
const RELAY_NEAR: f64 = 225.0;
/// The orbit's step round a relay (radians): the hero's speed × 0.625 over the radius, within
/// these; and the map's edge it turns back at.
const ORBIT_STEP: (f64, f64) = (0.05, 0.52);
const ORBIT_SPEED: f64 = 0.625;
const ORBIT_EDGE: i32 = 300;
/// Lock and fire again at most this often.
const ATTACK_GAP: Ms = 1000;
/// Dead weight: this far off the bottom-left corner, roaming 300 about it every 30 s.
const DEAD_MARGIN: i32 = 1500;
const DEAD_DRIFT: i32 = 300;
const DEAD_GAP: Ms = 30_000;

/// The Century Falcon: not seen yet, up, or down (`BossState`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum BossState {
    #[default]
    None,
    Arrived,
    Destroyed,
}

/// The LoW kind.
#[derive(Default)]
pub struct Low {
    rng: Rng,
    status: Shown,
    /// Inside since then; the group waited for.
    entered: Option<Ms>,
    group_wait_done: bool,
    boss: BossState,
    /// The relay charged, which way round it.
    relay: Option<i32>,
    backwards: bool,
    /// When the relay was last locked and fired at.
    attacked_at: Option<Ms>,
    asked_ammo: Option<Ms>,
    /// Dead weight: roaming about here since then.
    drift: Option<((i32, i32), Ms)>,
    /// Held at the portal for the group board's members.
    board_hold: BoardHold,
}

/// The group's ready inside: at least [`MIN_GROUP`], all of it on the map.
pub fn group_ready(size: usize, on_map: usize) -> bool {
    size >= MIN_GROUP && on_map >= size
}

/// Charged: its hull full.
fn charged(world: &World, id: i32) -> bool {
    world
        .asset_hulls
        .get(&id)
        .is_some_and(|&(hp, max)| max > 0 && hp >= max)
}

impl Low {
    fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            ..Self::default()
        }
    }

    /// The status, logged when it changes.
    fn show(&mut self, what: String) {
        self.status.show(Self::NAME, what);
    }

    /// The members on the LoW map, the hero too.
    fn on_map(world: &World) -> usize {
        let me = world.hero_id().unwrap_or(0);
        let here = usize::from(world.map_id == Some(MAP));
        here + (world.group.iter())
            .flat_map(|g| g.members.iter())
            .filter(|&(&id, m)| id != me && !m.logged_out && m.map == MAP)
            .count()
    }

    /// The members down.
    fn dead(world: &World) -> usize {
        (world.group.iter())
            .flat_map(|g| g.members.values())
            .filter(|m| !m.logged_out && !m.active)
            .count()
    }

    /// The relay to charge: the nearest not charged to the anchor (the map's middle).
    fn next_relay(world: &World) -> Option<(i32, (i32, i32))> {
        let anchor = world.middle();
        (world.stations.iter())
            .filter(|(id, s)| s.kind == RELAY && !charged(world, **id))
            .map(|(&id, s)| (id, (s.x, s.y)))
            .nearest(anchor, |a| a.1)
    }

    /// The relays charged, and on the map.
    fn relays(world: &World) -> (usize, usize) {
        let all: Vec<_> = (world.stations.iter())
            .filter(|(_, s)| s.kind == RELAY)
            .collect();
        let done = all.iter().filter(|(id, _)| charged(world, **id)).count();
        (done, all.len())
    }

    /// The Falcon seen, then gone.
    fn boss(&mut self, world: &World) {
        let present = (world.ships.values()).any(|s| s.npc && s.name.contains(BOSS));
        if present {
            self.boss = BossState::Arrived;
        } else if self.boss == BossState::Arrived {
            self.boss = BossState::Destroyed;
            tracing::info!("{}: Gate complete - Century Falcon destroyed", Self::NAME);
        }
    }

    /// Dead weight: no fight, roaming the bottom-left corner.
    fn dead_weight(&mut self, world: &World, now: Ms, o: &mut Orders) {
        if self.drift.is_none_or(|(_, at)| now >= at + DEAD_GAP) {
            let (_, h) = world.size();
            let at = around(&mut self.rng, (DEAD_MARGIN, h - DEAD_MARGIN), DEAD_DRIFT);
            self.drift = Some((at, now));
            o.move_to = Some(at);
        }
        o.stop_firing = world.attacking.is_some();
        self.show("Dead weight - holding bottom-left corner".into());
    }

    /// Charging the relay: its ammo, locked and fired at, gone round it, out to 450 at most 225 a
    /// step, the step by the speed.
    fn charge(
        &mut self,
        world: &World,
        profile: &Profile,
        (id, at): (i32, (i32, i32)),
        now: Ms,
        o: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        if self.relay != Some(id) {
            self.relay = Some(id);
            self.attacked_at = None;
        }
        let ammo = &profile.low_gate.relay_ammo;
        if (world.menu.get(ammo)).is_some_and(|m| m.available && !m.selected)
            && due(self.asked_ammo, ATTACK_GAP, now)
        {
            self.asked_ammo = Some(now);
            o.use_items.push(ammo.clone());
        }
        let here = hero.motion.at(now);
        if due(self.attacked_at, ATTACK_GAP, now) {
            if world.selected != Some(id) {
                o.select = Some(Select {
                    target: id,
                    target_x: at.0,
                    target_y: at.1,
                    pos_x: here.0,
                    pos_y: here.1,
                    click_x: at.0,
                    click_y: at.1,
                });
            } else if world.attacking != Some(id) {
                o.fire = Some(Fire {
                    target: id,
                    x: at.0,
                    y: at.1,
                });
            }
            self.attacked_at = Some(now);
        }
        // Round it, turning back at the map's edge.
        let (w, h) = world.size();
        let away = orbit_radius(distance(here, at));
        let step = orbit_step(f64::from(hero.speed), away);
        let angle = bearing(at, here);
        let round = |backwards: bool| point(at, angle + if backwards { -step } else { step }, away);
        let inside = |(x, y): (i32, i32)| {
            (ORBIT_EDGE..=w - ORBIT_EDGE).contains(&x) && (ORBIT_EDGE..=h - ORBIT_EDGE).contains(&y)
        };
        if !inside(round(self.backwards)) {
            self.backwards = !self.backwards;
        }
        o.move_to = Some(round(self.backwards));
        let name = world.stations.get(&id).map_or("", |s| s.name.as_str());
        let name = if name.is_empty() {
            "RelayStation"
        } else {
            name
        };
        let (hp, max) = world.asset_hulls.get(&id).copied().unwrap_or((0, 0));
        let (done, _) = Self::relays(world);
        self.status.now = Some(format!(
            "Charging {name} {hp}/{} ({done} of {RELAYS} done)",
            max.max(1)
        ));
    }
}

/// The orbit's radius round a relay `d` away: at most 225 nearer 450 each step.
pub fn orbit_radius(d: f64) -> f64 {
    let most = RELAY_FAR - RELAY_NEAR;
    d + (RELAY_FAR - d).clamp(-most, most)
}

/// The orbit's step (radians) at `speed` on radius `r`.
pub fn orbit_step(speed: f64, r: f64) -> f64 {
    (speed * ORBIT_SPEED / r).clamp(ORBIT_STEP.0, ORBIT_STEP.1)
}

impl GateKind for Low {
    const NAME: &'static str = "low gate";

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        (world.map_id == Some(MAP)).then_some(&LOW)
    }

    fn pre_tick(&mut self, world: &World, _profile: &Profile, _now: Ms, _o: &mut Orders) -> bool {
        if self.inside(world).is_none() {
            // Out: the run's state starts again.
            (self.entered, self.group_wait_done, self.boss) = (None, false, BossState::None);
            (self.relay, self.backwards, self.drift) = (None, false, None);
        }
        false
    }

    /// On the group board as the LoW gate: stage 1 inside, 0 outside.
    fn board(&self, world: &World) -> Option<(BoardGate, i32)> {
        Some((BoardGate::Low, i32::from(self.inside(world).is_some())))
    }

    fn outside(
        &mut self,
        world: &World,
        _profile: &Profile,
        now: Ms,
        _f: &Floor,
        _orders: &mut Orders,
    ) -> Outside {
        let Some(hero) = &world.hero else {
            return Outside::Took;
        };
        let Some(entry) = company_map(3, hero.faction) else {
            return Outside::Wait("waiting for the hero's faction".into());
        };
        if world.map_id != Some(entry) {
            self.status.now = Some(format!("Traveling to {}", map_name(entry)));
            return Outside::Go(&LOW);
        }
        let leader = world
            .group
            .as_ref()
            .is_some_and(|g| g.leader == hero.user_id);
        let portal = (world.portals.values()).any(|p| Entry::Portal(p.design) == LOW.entry);
        if !portal {
            return Outside::Wait(if leader {
                format!(
                    "Waiting for LoW portal to spawn (leader on {})",
                    map_name(entry)
                )
            } else {
                "Waiting for leader to open LoW instance".into()
            });
        }
        let size = world.group_size();
        if world.group.is_none() || size < MIN_GROUP {
            return Outside::Wait(format!(
                "Need a group of {MIN_GROUP}+ to enter LoW (have {size})"
            ));
        }
        if let Some(wait) = self.board_hold.wait(world, now) {
            return Outside::Wait(wait);
        }
        if leader {
            self.status.now = Some("Opening LoW instance (leader)".into());
            return Outside::Go(&LOW);
        }
        let leader_in = (world.group.as_ref())
            .and_then(|g| g.members.get(&g.leader))
            .is_some_and(|m| m.map == MAP);
        if leader_in {
            self.status.now = Some("Jumping into LoW (leader is inside)".into());
            Outside::Go(&LOW)
        } else {
            Outside::Wait("Waiting for leader to enter LoW first".into())
        }
    }

    fn entry_map(&self, world: &World, _profile: &Profile) -> Option<u32> {
        world.hero.as_ref().and_then(|h| company_map(3, h.faction))
    }

    fn tuning(&self, _world: &World, _profile: &Profile, _gate: &Gate) -> Tuning {
        Tuning {
            collect_boxes: true,
            collect_before_jump: true,
            ..Tuning::default()
        }
    }

    fn before_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        now: Ms,
        o: &mut Orders,
    ) -> bool {
        self.status.now = None;
        let entered = *self.entered.get_or_insert(now);
        self.boss(world);
        let s = &profile.low_gate;
        if s.dead_weight_mode {
            self.dead_weight(world, now, o);
            return true;
        }
        let npcs = (world.ships.values()).filter(|n| n.npc).count();
        if !self.group_wait_done && npcs == 0 && s.wait_for_members {
            let (size, on_map) = (world.group_size(), Self::on_map(world));
            if group_ready(size, on_map) {
                self.group_wait_done = true;
            } else if now >= entered + GROUP_WAIT {
                self.group_wait_done = true;
                self.show(format!(
                    "Group wait timeout - proceeding with {on_map} members"
                ));
            } else {
                let dead = Self::dead(world);
                let dead = if dead > 0 {
                    format!(", {dead} dead")
                } else {
                    String::new()
                };
                let left = (entered + GROUP_WAIT).saturating_sub(now) / 1000;
                self.status.now = Some(format!(
                    "Waiting for group ({on_map}/{size} on map{dead}, {left}s remaining)"
                ));
                if (world.hero.as_ref())
                    .is_some_and(|h0| distance(h0.motion.to, world.middle()) > 300.0)
                {
                    o.move_to = Some(world.middle());
                }
                return true;
            }
        }
        self.group_wait_done = true;
        // The relays only before the Falcon; NPCs cleared first, the Falcon's too.
        let relay = (self.boss == BossState::None)
            .then(|| Self::next_relay(world))
            .flatten();
        if npcs > 0 || relay.is_none() {
            self.relay = None;
            if npcs > 0 {
                let up = if self.boss == BossState::Arrived {
                    " (Falcon up)"
                } else {
                    ""
                };
                let waiting =
                    relay
                        .and_then(|(id, _)| world.stations.get(&id))
                        .map_or(String::new(), |s| {
                            let name = if s.name.is_empty() {
                                "RelayStation"
                            } else {
                                &s.name
                            };
                            format!(", {name} waiting")
                        });
                self.status.now = Some(format!("Clearing {npcs} NPCs{up}{waiting}"));
            }
            return false;
        }
        if let Some(relay) = relay {
            self.charge(world, profile, relay, now, o);
        }
        true
    }

    fn after_inside(
        &mut self,
        world: &World,
        _profile: &Profile,
        _gate: &Gate,
        repairing: bool,
        _now: Ms,
        _o: &mut Orders,
    ) {
        if self.status.now.is_some() {
            return;
        }
        let npcs = (world.ships.values()).any(|n| n.npc);
        self.status.now = Some(if repairing {
            "Repairing before portal".into()
        } else if npcs {
            return;
        } else if !world.portals.is_empty() && self.boss != BossState::Destroyed {
            "Advancing through LoW portal".into()
        } else {
            match self.boss {
                BossState::Destroyed => "Gate complete - Century Falcon destroyed".into(),
                BossState::Arrived => "Waiting on Century Falcon".into(),
                BossState::None => {
                    let (done, on_map) = Self::relays(world);
                    format!(
                        "Waiting for next phase ({done} of {RELAYS} relays done, {on_map} on map)"
                    )
                }
            }
        });
    }

    fn status(&self) -> Option<String> {
        self.status.now.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::ModuleKind;
    use crate::game::atlas::Atlas;
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::Module;
    use crate::game::testing::{ME, gate_tick, hero, spawn, with_hero};
    use crate::game::world::{Group, Member, MenuItem, Portal, Station};
    use orbiter_protocol::{ShipCreateCommand, ShipInitializationCommand};
    use std::collections::BTreeMap;

    fn world(map: i32) -> World {
        with_hero(ShipInitializationCommand {
            x: 10_000,
            y: 6000,
            factionId: 2,
            ..hero(map)
        })
    }

    /// A group led by `leader`: the hero and the others, on these maps.
    fn group(world: &mut World, leader: i32, others: &[(i32, u32)]) {
        let member = |map| Member {
            map,
            active: true,
            ..Member::default()
        };
        let mut all: BTreeMap<i32, Member> = [(ME, member(0))].into();
        all.extend(others.iter().map(|&(id, map)| (id, member(map))));
        world.group = Some(Group {
            leader,
            max_size: 8,
            open: false,
            members: all,
        });
    }

    fn relay(world: &mut World, id: i32, x: i32, hull: (i64, i64)) {
        world.stations.insert(
            id,
            Station {
                kind: RELAY.into(),
                available: false,
                instant_repairs: None,
                name: format!("Relay {id}"),
                faction: 0,
                clan_id: 0,
                clan_friend: None,
                x,
                y: 6000,
            },
        );
        world.asset_hulls.insert(id, hull);
    }

    fn profile() -> Profile {
        Profile {
            module: ModuleKind::LowGate,
            ..Profile::default()
        }
    }

    fn tick(gate: &mut LowGate, world: &World, profile: &Profile, now: Ms) -> Orders {
        gate_tick(gate, world, profile, &Setup::default(), now)
    }

    fn status(gate: &LowGate) -> String {
        gate.status(&profile()).unwrap_or_default()
    }

    #[test]
    fn outside_to_x3_and_in_with_a_group_the_leader_first() {
        let profile = profile();
        let mut gate = LowGate::new(1);
        // To the company's X-3.
        let away = world(5);
        assert_eq!(gate.travel(&away, &profile, &Atlas::default(), 0), Some(7));
        tick(&mut gate, &away, &profile, 0);
        assert_eq!(status(&gate), "Traveling to 2-3");
        // On X-3, no portal: waiting.
        let mut x3 = world(7);
        tick(&mut gate, &x3, &profile, 0);
        assert_eq!(status(&gate), "Waiting for leader to open LoW instance");
        // The portal, no group: a group's needed.
        x3.portals.insert(
            9,
            Portal {
                x: 10_050,
                y: 6000,
                design: 34,
            },
        );
        tick(&mut gate, &x3, &profile, 0);
        assert_eq!(status(&gate), "Need a group of 2+ to enter LoW (have 1)");
        // A member, the leader outside: waits; inside: jumps.
        group(&mut x3, 2, &[(2, 7)]);
        assert!(!tick(&mut gate, &x3, &profile, 0).jump);
        assert_eq!(status(&gate), "Waiting for leader to enter LoW first");
        group(&mut x3, 2, &[(2, MAP)]);
        assert!(tick(&mut gate, &x3, &profile, 0).jump);
        assert_eq!(status(&gate), "Jumping into LoW (leader is inside)");
        // The leader opens it.
        let mut gate = LowGate::new(1);
        group(&mut x3, ME, &[(2, 7)]);
        assert!(tick(&mut gate, &x3, &profile, 0).jump);
        assert_eq!(status(&gate), "Opening LoW instance (leader)");
    }

    #[test]
    fn inside_the_group_is_waited_for_at_most_5_min() {
        assert!(group_ready(2, 2));
        assert!(!group_ready(2, 1));
        assert!(!group_ready(1, 1));
        let profile = profile();
        let mut gate = LowGate::new(1);
        let mut w = world(MAP as i32);
        group(&mut w, ME, &[(2, 7), (3, MAP)]);
        tick(&mut gate, &w, &profile, 0);
        assert_eq!(
            status(&gate),
            "Waiting for group (2/3 on map, 300s remaining)"
        );
        // Everyone in: on.
        group(&mut w, ME, &[(2, MAP), (3, MAP)]);
        tick(&mut gate, &w, &profile, 1000);
        assert!(!status(&gate).starts_with("Waiting for group"));
        // Or 5 min on.
        let mut gate = LowGate::new(1);
        group(&mut w, ME, &[(2, 7)]);
        tick(&mut gate, &w, &profile, 0);
        tick(&mut gate, &w, &profile, 300_000);
        assert!(!status(&gate).starts_with("Waiting for group"));
    }

    #[test]
    fn the_relays_charged_one_at_a_time_npcs_first() {
        let mut profile = profile();
        profile.low_gate.wait_for_members = false;
        let mut w = world(MAP as i32);
        let ammo = profile.low_gate.relay_ammo.clone();
        w.menu.insert(
            ammo.clone(),
            MenuItem {
                available: true,
                selected: false,
                blocked: false,
                count: 1000,
                activatable: true,
                ..Default::default()
            },
        );
        // A charged one in the middle, one further: the one not charged; its ammo, a lock.
        relay(&mut w, 40, 10_500, (100, 100));
        relay(&mut w, 41, 14_000, (10, 100));
        let mut gate = LowGate::new(1);
        let orders = tick(&mut gate, &w, &profile, 0);
        assert_eq!(orders.use_items, [ammo]);
        assert_eq!(orders.select.map(|s| s.target), Some(41));
        assert_eq!(status(&gate), "Charging Relay 41 10/100 (1 of 4 done)");
        // Locked: fired at.
        w.selected = Some(41);
        let orders = tick(&mut gate, &w, &profile, 2000);
        assert_eq!(orders.fire.map(|f| f.target), Some(41));
        // NPCs up: they first.
        spawn(
            &mut w,
            ShipCreateCommand {
                userId: 60,
                userName: "-=[ Saboteur ]=-".into(),
                npc: true,
                x: 11_000,
                y: 6000,
                ..Default::default()
            },
        );
        tick(&mut gate, &w, &profile, 4000);
        assert_eq!(status(&gate), "Clearing 1 NPCs, Relay 41 waiting");
    }

    #[test]
    fn round_a_relay_out_to_450_by_the_speed() {
        // At most 225 nearer 450 each step.
        assert_eq!(orbit_radius(0.0), 225.0);
        assert_eq!(orbit_radius(300.0), 450.0);
        assert_eq!(orbit_radius(1000.0), 775.0);
        // The speed × 0.625 over the radius, within 0.05 and 0.52.
        assert!((orbit_step(360.0, 450.0) - 0.5).abs() < 1e-9);
        assert_eq!(orbit_step(1000.0, 450.0), 0.52);
        assert_eq!(orbit_step(10.0, 450.0), 0.05);
    }

    #[test]
    fn the_falcon_seen_then_gone_is_the_gate_done() {
        let mut profile = profile();
        profile.low_gate.wait_for_members = false;
        let mut w = world(MAP as i32);
        let mut gate = LowGate::new(1);
        spawn(
            &mut w,
            ShipCreateCommand {
                userId: 90,
                userName: "-=[ Century Falcon ]=-".into(),
                npc: true,
                x: 11_000,
                y: 6000,
                ..Default::default()
            },
        );
        tick(&mut gate, &w, &profile, 0);
        assert_eq!(gate.kind().boss, BossState::Arrived);
        // Its NPCs cleared first, said so.
        assert_eq!(status(&gate), "Clearing 1 NPCs (Falcon up)");
        w.ships.clear();
        tick(&mut gate, &w, &profile, 1000);
        assert_eq!(gate.kind().boss, BossState::Destroyed);
        assert_eq!(status(&gate), "Gate complete - Century Falcon destroyed");
    }

    #[test]
    fn dead_weight_just_parks_in_the_bottom_left_corner() {
        let mut profile = profile();
        profile.low_gate.dead_weight_mode = true;
        let mut gate = LowGate::new(1);
        let w = world(MAP as i32);
        let orders = tick(&mut gate, &w, &profile, 0);
        let (x, y) = orders.move_to.unwrap();
        let (_, h) = w.size();
        assert!((1200..=1800).contains(&x) && (h - 1800..=h - 1200).contains(&y));
        assert_eq!(status(&gate), "Dead weight - holding bottom-left corner");
        // Not again before 30 s.
        assert_eq!(tick(&mut gate, &w, &profile, 10_000).move_to, None);
    }
}
