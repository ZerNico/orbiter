//! The Vortex of Terrors module on the gate engine (see [`super::gate`]). Outside, the ship goes to
//! its company's X-4 and jumps the portal into the vortex; inside, room by room, the engine fights
//! every NPC (no portal taken while any is left) and takes the portal on along the room chain, the
//! classic one or the alternate one, whichever it's in ([`along_chain`]); the exit only from the
//! last room. Boxes are collected as the box table says ("Collect gate reward boxes"); with "Pet
//! loots odd-priority boxes" the hero leaves the boxes of an odd priority to the P.E.T. on its
//! looter gear, waiting by them before the next room, at most 170 s a room. A room's portal waits 5
//! s after coming in and 8 s after the last NPC.
//!
//! The gate's out for 12 h once the log says a run's over (`log_msg_gg_completed_tunnel_of_terror`,
//! on one of its rooms), for what the server says when it answers the entry with a cooldown,
//! and for the recheck when its portal's missing for 30 s; then its "no attempts" action
//! ("Action when gate unavailable"). Its day is done while it's out.
//!
//! The rooms are classic 227, 230–236 and alternate 330–336; the entry map is the company's X-4.
//! The portal's design isn't known: once a jump from X-4 led into a first room, that portal's
//! design; else the one the atlas knows leads into a first room (learned on the first jump through
//! it), else the only portal the atlas doesn't know that isn't a regular gate's (a guess; X-4 has
//! GG Cold Wave's too, so with two unknown, none). Boxes are the box table's.

use super::gate::{
    Day, EXIT_DESIGNS, Entry, Floor, Gate, GateKind, GateRun, Outside, Tuning, WayOn, along_chain,
    on_or_out,
};
use crate::api::Profile;
use crate::game::behaviours::pet::gear;
use crate::game::bot::Orders;
use crate::game::company::company_map;
use crate::game::geometry::Nearest;
use crate::game::world::{Entity, Ms, Portal, World, due};
use std::collections::BTreeMap;

/// The Vortex of Terrors module.
pub type VortexOfTerror = GateRun<Vortex>;

impl VortexOfTerror {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Vortex::default(), seed)
    }
}

const KEY: &str = "vortex_of_terror";

/// The room chains ("GG VoT 1–8", "GG VoT I–VII").
static CLASSIC: Gate = Gate {
    key: KEY,
    maps: &[227, 230, 231, 232, 233, 234, 235, 236],
    entry: Entry::Picked,
};
static ALTERNATE: Gate = Gate {
    key: KEY,
    maps: &[330, 331, 332, 333, 334, 335, 336],
    entry: Entry::Picked,
};

/// A room's portal waits this long after coming in, and after the last NPC.
const ROOM_GRACE: Ms = 5000;
const NPC_GRACE: Ms = 8000;
/// The P.E.T. loots a room this long at most, from the last NPC (or coming in).
const PET_TIME: Ms = 170_000;

/// The Vortex of Terrors kind: the room it's in and what it reads of it.
#[derive(Default)]
pub struct Vortex {
    /// The room's map, and since when the ship's in it; when an NPC was last seen there.
    room: Option<(u32, Ms)>,
    npc_seen: Option<Ms>,
    npcs: usize,
    /// The P.E.T. loots the odd-priority boxes (by hash, where), the hero leaves them.
    pet_loots: bool,
    odd: Vec<(String, (i32, i32))>,
    /// Where the hero is, for the nearest odd box.
    here: Option<(i32, i32)>,
    status: Option<String>,
    /// The design of the X-4 portal last gone for, the map it was on, and that of the one that
    /// led into a first room.
    tried: Option<i32>,
    last_map: Option<u32>,
    design: Option<i32>,
}

/// The company's X-4; none for no known company.
fn x4(world: &World) -> Option<u32> {
    company_map(4, world.hero.as_ref()?.faction)
}

/// A box the hero would take with an odd priority in the box table.
fn odd(e: &Entity, profile: &Profile, now: Ms) -> bool {
    let row = profile.collect.boxes.get(&e.detail);
    e.kind == "box"
        && now >= e.collected_until
        && row.is_some_and(|b| b.collect && b.priority % 2 != 0)
}

/// On the chain's last room: the only one with the exit taken.
fn last_room(world: &World, gate: &Gate) -> bool {
    world.map_id.is_some() && world.map_id == gate.maps.last().copied()
}

impl Vortex {
    /// On along the chain: never with NPCs up, so one unknown is fine.
    fn next_portal<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
    ) -> Option<&'w Portal> {
        along_chain(world, gate, leads, |_| true)
    }

    /// "Room N: what (n NPCs, m boxes)", logged by the engine with "Log gate status".
    fn room_status(&mut self, world: &World, profile: &Profile, map: u32) {
        let boxes = (world.entities.values())
            .filter(|e| e.kind == "box")
            .count();
        let what = if self.npcs > 0 {
            "COMBAT"
        } else if !world.portals.is_empty() {
            "JUMPING_NEXT_WAVE"
        } else if boxes > 0 && profile.vortex_of_terror.collect_boxes {
            "SWEEPING_BOXES"
        } else {
            "IDLE"
        };
        self.status = Some(format!(
            "Room {map}: {what} ({} NPCs, {boxes} boxes)",
            self.npcs
        ));
    }
}

impl GateKind for Vortex {
    const NAME: &'static str = "vortex of terror";
    const KEY: Option<&'static str> = Some(KEY);
    const COMPLETION: Option<(&'static str, i64)> =
        Some(("log_msg_gg_completed_tunnel_of_terror", 12 * 3600 * 1000));
    const SERVER_COOLDOWN: bool = true;

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        let map = world.map_id?;
        [&CLASSIC, &ALTERNATE]
            .into_iter()
            .find(|g| g.maps.contains(&map))
    }

    fn gate_map(&self, map: u32) -> bool {
        CLASSIC.maps.contains(&map) || ALTERNATE.maps.contains(&map)
    }

    /// The room: since when it's in it, its NPCs, the P.E.T.'s looting.
    fn pre_tick(&mut self, world: &World, profile: &Profile, now: Ms, _o: &mut Orders) -> bool {
        // From X-4 into a first room: the portal gone for is the vortex's.
        if world.map_id != self.last_map {
            let firsts = [CLASSIC.maps[0], ALTERNATE.maps[0]];
            if (world.map_id).is_some_and(|m| firsts.contains(&m))
                && self.last_map.is_some()
                && self.last_map == x4(world)
                && let Some(design) = self.tried
            {
                self.design = Some(design);
            }
            self.last_map = world.map_id;
        }
        self.status = None;
        self.here = world.hero_at(now);
        let (Some(map), Some(_)) = (world.map_id, self.inside(world)) else {
            (self.room, self.npc_seen, self.npcs) = (None, None, 0);
            (self.pet_loots, self.odd) = (false, Vec::new());
            return false;
        };
        if self.room.is_none_or(|(m, _)| m != map) {
            (self.room, self.npc_seen) = (Some((map, now)), None);
        }
        self.npcs = world.ships.values().filter(|n| n.npc).count();
        if self.npcs > 0 {
            self.npc_seen = Some(now);
        }
        let s = &profile.vortex_of_terror;
        let since = self.npc_seen.or(self.room.map(|(_, at)| at)).unwrap_or(now);
        let looted = self.npcs == 0 && now >= since + PET_TIME;
        let pet = &world.pet;
        self.pet_loots = s.collect_boxes
            && s.pet_loots_odd_priority
            && pet.active
            && pet.gears.contains_key(&gear::LOOTER)
            && !looted;
        self.odd = if self.pet_loots {
            (world.entities.values())
                .filter(|e| odd(e, profile, now))
                .map(|e| (e.hash.clone(), (e.x, e.y)))
                .collect()
        } else {
            Vec::new()
        };
        self.room_status(world, profile, map);
        false
    }

    fn outside(
        &mut self,
        world: &World,
        _profile: &Profile,
        _now: Ms,
        _f: &Floor,
        _orders: &mut Orders,
    ) -> Outside {
        let Some(entry) = x4(world) else {
            return Outside::Wait("Unknown faction; cannot choose X-4".into());
        };
        if world.map_id != Some(entry) {
            self.status = Some("Traveling to X-4".into());
        }
        Outside::Go(&CLASSIC)
    }

    /// On X-4: the portal of the design that led in before; else the one the atlas knows leads into
    /// either chain's first room, else the only one it doesn't know that isn't a regular gate's (a
    /// guess).
    fn entry_portal<'w>(
        &mut self,
        world: &'w World,
        _gate: &Gate,
        floor: &Floor,
    ) -> Option<&'w Portal> {
        let leads = &floor.leads;
        if world.map_id.is_none() || world.map_id != x4(world) {
            return None;
        }
        let portal = if let Some(design) = self.design {
            world.portals.values().find(|p| p.design == design)
        } else {
            let firsts = [CLASSIC.maps[0], ALTERNATE.maps[0]];
            let known = (world.portals.iter())
                .find(|(id, _)| leads.get(id).is_some_and(|to| firsts.contains(to)));
            let mut unknown = (world.portals.iter())
                .filter(|(id, p)| !leads.contains_key(id) && !EXIT_DESIGNS.contains(&p.design));
            let only = match (unknown.next(), unknown.next()) {
                (Some(one), None) => Some(one),
                _ => None,
            };
            known.or(only).map(|(_, p)| p)
        }?;
        self.tried = Some(portal.design);
        self.status = Some("Entering gate".into());
        Some(portal)
    }

    fn entry_map(&self, world: &World, _profile: &Profile) -> Option<u32> {
        x4(world)
    }

    fn tuning(&self, _world: &World, profile: &Profile, _gate: &Gate) -> Tuning {
        let collect = profile.vortex_of_terror.collect_boxes;
        Tuning {
            collect_boxes: collect,
            collect_before_jump: collect,
            ..Tuning::default()
        }
    }

    /// Not before 5 s in the room, 8 s after its last NPC, nor while the P.E.T. has boxes to
    /// loot; then on along the chain, and the exit only from the chain's last room.
    fn way_on<'w>(
        &self,
        world: &'w World,
        gate: &Gate,
        leads: &BTreeMap<i32, u32>,
        npcs: bool,
        now: Ms,
    ) -> WayOn<'w> {
        if self.room.is_some_and(|(_, at)| now < at + ROOM_GRACE)
            || !due(self.npc_seen, NPC_GRACE, now)
            || (self.pet_loots && !self.odd.is_empty())
        {
            return WayOn::Roam;
        }
        let next = self.next_portal(world, gate, leads);
        on_or_out(next, npcs || !last_room(world, gate), || {
            self.exit_portal(world, gate, leads)
        })
    }

    /// By the nearest box the P.E.T. loots, else the middle of the map.
    fn idle_point(&self, world: &World) -> (i32, i32) {
        let here = self.here.unwrap_or_default();
        let nearest = (self.odd.iter())
            .filter(|_| self.npcs == 0)
            .map(|(_, at)| *at)
            .nearest(here, |&p| p);
        nearest.unwrap_or_else(|| world.middle())
    }

    fn jump_with_npcs(&self) -> bool {
        false
    }

    fn skip_boxes(&self, _world: &World, _profile: &Profile, _now: Ms) -> Vec<String> {
        self.odd.iter().map(|(hash, _)| hash.clone()).collect()
    }

    /// The looter, with the room clear and odd boxes left.
    fn pet_gear(&self) -> Option<i16> {
        (self.pet_loots && self.npcs == 0 && !self.odd.is_empty()).then_some(gear::LOOTER)
    }

    fn no_attempts(&self, profile: &Profile) -> crate::api::NoAttempts {
        profile.vortex_of_terror.no_attempts.clone()
    }

    fn day(&self, _world: &World, floor: &Floor) -> Option<Day> {
        Some(Day {
            name: "Vortex of Terrors",
            complete: floor.known_out(),
            resets_daily: true,
            ..Day::default()
        })
    }

    fn log_status(&self, profile: &Profile) -> bool {
        profile.vortex_of_terror.log_status
    }

    fn status(&self) -> Option<String> {
        self.status.clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::GateSource;
    use crate::api::{BoxSettings, ModuleKind, RotationPlan};
    use crate::game::atlas::{self, Atlas};
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::Module;
    use crate::game::testing::{hero, marks, spawn, with_hero};
    use orbiter_protocol::{LegacyModule, Message, ShipCreateCommand, ShipInitializationCommand};

    const H: i64 = 3600 * 1000;

    fn world(map: i32, faction: i32) -> World {
        with_hero(ShipInitializationCommand {
            factionId: faction,
            ..hero(map)
        })
    }

    fn portal(world: &mut World, id: i32, x: i32, design: i32) {
        world.portals.insert(id, Portal { x, y: 1000, design });
    }

    fn npc(world: &mut World, id: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: "-=[ Ravager ]=-".into(),
                npc: true,
                x: 5000,
                y: 5000,
                ..Default::default()
            },
        );
    }

    fn legacy(world: &mut World, text: &str, now: Ms) {
        world.apply(
            &Message::LegacyModule(LegacyModule {
                message: text.into(),
            }),
            now,
        );
    }

    fn profile() -> Profile {
        Profile {
            module: ModuleKind::VortexOfTerror,
            ..Profile::default()
        }
    }

    fn setup() -> Setup {
        Setup {
            wall: 10 * H,
            next_reset: 24 * H,
            ..Setup::default()
        }
    }

    fn tick(
        gate: &mut VortexOfTerror,
        world: &World,
        profile: &Profile,
        (setup, atlas): (&Setup, &Atlas),
        now: Ms,
    ) -> Orders {
        let mut orders = Orders::default();
        gate.gate_floor(setup);
        gate.travel(world, profile, atlas, now);
        gate.tick(world, profile, now, &mut orders);
        orders
    }

    #[test]
    fn outside_it_goes_to_the_companys_x4() {
        let profile = profile();
        let (setup, atlas) = (setup(), Atlas::known());
        let mut gate = VortexOfTerror::new(1);
        for (faction, x4) in [(1, 4), (2, 8), (3, 12)] {
            assert_eq!(
                gate.travel(&world(1, faction), &profile, &atlas, 0),
                Some(x4)
            );
        }
        tick(&mut gate, &world(1, 1), &profile, (&setup, &atlas), 0);
        assert_eq!(gate.status(&profile).as_deref(), Some("Traveling to X-4"));
        tick(&mut gate, &world(1, 0), &profile, (&setup, &atlas), 0);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Unknown faction; cannot choose X-4")
        );
        // Inside: nowhere.
        assert_eq!(gate.travel(&world(231, 1), &profile, &atlas, 0), None);
    }

    #[test]
    fn on_x4_the_portal_known_to_lead_in_else_one_the_atlas_doesnt_know() {
        let profile = profile();
        let setup = setup();
        let mut atlas = Atlas::known();
        // 1-4's regular gate to 1-2 (at 2000, 2000), and an event portal the atlas doesn't know.
        let mut x4 = world(4, 1);
        x4.portals.insert(
            1,
            Portal {
                x: 2000,
                y: 2000,
                design: 1,
            },
        );
        portal(&mut x4, 2, 9000, 41);
        let mut gate = VortexOfTerror::new(1);
        let orders = tick(&mut gate, &x4, &profile, (&setup, &atlas), 0);
        assert_eq!(orders.move_to, Some((9000, 1000)));
        assert_eq!(gate.status(&profile).as_deref(), Some("Entering gate"));
        // Learned: the one leading to the first room, though another's unknown too.
        atlas.learn(atlas::Gate {
            map: 4,
            x: 12_000,
            y: 1000,
            to: 227,
        });
        portal(&mut x4, 3, 12_000, 42);
        let orders = tick(&mut gate, &x4, &profile, (&setup, &atlas), 5000);
        assert_eq!(orders.move_to, Some((12_000, 1000)));
        // Not on X-4 (on the way): an unknown portal isn't jumped.
        let mut way = world(2, 1);
        portal(&mut way, 2, 1100, 41);
        let orders = tick(&mut gate, &way, &profile, (&setup, &atlas), 10_000);
        assert!(!orders.jump);
        assert_eq!(orders.move_to, None);
    }

    #[test]
    fn inside_the_portal_on_along_its_chain_and_none_with_npcs() {
        let profile = profile();
        let (setup, atlas) = (setup(), Atlas::default());
        let mut room = world(231, 1);
        assert!(Vortex::default().inside(&room).is_some());
        // The engine's portals: to the next room, home (known, as the atlas would know them).
        portal(&mut room, 1, 1050, 6);
        portal(&mut room, 2, 8000, 6);
        let leads: BTreeMap<i32, u32> = [(1, 4), (2, 232)].into();
        let kind = Vortex::default();
        assert_eq!(
            kind.next_portal(&room, &CLASSIC, &leads).map(|p| p.x),
            Some(8000)
        );
        // The alternate chain is its own: 232 isn't on from 331.
        let alt = world(331, 1);
        assert_eq!(kind.inside(&alt), Some(&ALTERNATE));
        // The exit only from the last room.
        assert!(!last_room(&room, &CLASSIC));
        assert!(last_room(&world(236, 1), &CLASSIC));
        assert!(last_room(&world(336, 1), &ALTERNATE));
        // An NPC left: fought, no portal; the room's 5 s and the NPC's 8 s after, then on.
        let mut gate = VortexOfTerror::new(1);
        npc(&mut room, 10);
        assert!(!tick(&mut gate, &room, &profile, (&setup, &atlas), 0).jump);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("Room 231: COMBAT (1 NPCs, 0 boxes)")
        );
        room.ships.remove(&10);
        portal(&mut room, 1, 1050, 6);
        room.portals.remove(&2);
        assert!(!tick(&mut gate, &room, &profile, (&setup, &atlas), 7000).jump);
        assert!(tick(&mut gate, &room, &profile, (&setup, &atlas), 8000).jump);
    }

    #[test]
    fn the_pet_loots_odd_priority_boxes_for_170_s_a_room() {
        let mut profile = profile();
        profile.vortex_of_terror.pet_loots_odd_priority = true;
        for (name, priority) in [("ODD", 1), ("EVEN", 2)] {
            let row = BoxSettings {
                collect: true,
                priority,
                wait_ms: 0,
            };
            profile.collect.boxes.insert(name.into(), row);
        }
        let mut room = world(232, 1);
        room.pet.active = true;
        room.pet.gears.insert(gear::LOOTER, true);
        for (hash, detail, x) in [("a", "ODD", 3000), ("b", "EVEN", 6000)] {
            room.entities.insert(
                hash.into(),
                Entity {
                    kind: "box",
                    detail: detail.into(),
                    hash: hash.into(),
                    x,
                    y: 1000,
                    in_sight: true,
                    unseen_since: None,
                    near_since: None,
                    retries: 0,
                    collected_until: 0,
                    refused_at_cargo: 0,
                },
            );
        }
        portal(&mut room, 1, 1050, 6);
        let (setup, atlas) = (setup(), Atlas::default());
        let mut gate = VortexOfTerror::new(1);
        tick(&mut gate, &room, &profile, (&setup, &atlas), 0);
        // The odd box left to the P.E.T. on its looter, the hero holding the portal.
        assert_eq!(gate.pet_gear(), Some(gear::LOOTER));
        assert_eq!(gate.kind().skip_boxes(&room, &profile, 0), ["a"]);
        assert_eq!(gate.kind().idle_point(&room), (3000, 1000));
        assert!(!tick(&mut gate, &room, &profile, (&setup, &atlas), 60_000).jump);
        // 170 s on: the hero takes it, and the room's portal after.
        tick(&mut gate, &room, &profile, (&setup, &atlas), 170_000);
        assert_eq!(gate.pet_gear(), None);
        assert!(gate.kind().skip_boxes(&room, &profile, 0).is_empty());
        // Off: nothing left to the P.E.T.
        profile.vortex_of_terror.pet_loots_odd_priority = false;
        let mut gate = VortexOfTerror::new(1);
        tick(&mut gate, &room, &profile, (&setup, &atlas), 0);
        assert_eq!(gate.pet_gear(), None);
    }

    #[test]
    fn a_run_over_on_its_rooms_puts_it_out_12_h_and_its_day_done() {
        let profile = profile();
        let (mut setup, atlas) = (setup(), Atlas::default());
        let mut room = world(236, 1);
        let mut gate = VortexOfTerror::new(1);
        tick(&mut gate, &room, &profile, (&setup, &atlas), 0);
        assert!(!gate.daily(&room).unwrap().complete);
        legacy(
            &mut room,
            "0|A|STD|log_msg_gg_completed_tunnel_of_terror",
            1000,
        );
        let orders = tick(&mut gate, &room, &profile, (&setup, &atlas), 1000);
        let mark = marks(&orders)[0].clone();
        assert_eq!(
            mark.out.map(|o| (o.until, o.source)),
            Some((22 * H, GateSource::Completed))
        );
        assert!(gate.daily(&room).unwrap().complete);
        // Once only.
        assert!(marks(&tick(&mut gate, &room, &profile, (&setup, &atlas), 2000)).is_empty());
        // Out, home: its "no attempts" action (a pause), unless Auto Rotation owns it.
        setup.gates.apply(&mark, setup.wall);
        tick(&mut gate, &world(4, 1), &profile, (&setup, &atlas), 3000);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("vortex_of_terror: unavailable; paused")
        );
        let mut plan = RotationPlan::default();
        let mut rule = crate::api::RotationRule::new(crate::api::RuleKind::VortexOfTerror);
        rule.enabled = true;
        plan.rules.push(rule);
        setup.plan = Some(plan);
        tick(&mut gate, &world(4, 1), &profile, (&setup, &atlas), 4000);
        assert_eq!(
            gate.status(&profile).as_deref(),
            Some("vortex_of_terror: unavailable; Auto Rotation picks what is next")
        );
        // Another gate's line, or off its rooms: nothing.
        let mut gate = VortexOfTerror::new(1);
        let mut home = world(4, 1);
        legacy(
            &mut home,
            "0|A|STD|log_msg_gg_completed_tunnel_of_terror",
            1000,
        );
        legacy(
            &mut room,
            "0|A|STD|log_msg_gg_completed_trinitytrials",
            5000,
        );
        assert!(
            marks(&tick(
                &mut gate,
                &home,
                &profile,
                (&super::tests::setup(), &atlas),
                1000
            ))
            .is_empty()
        );
        assert!(
            marks(&tick(
                &mut gate,
                &room,
                &profile,
                (&super::tests::setup(), &atlas),
                5000
            ))
            .is_empty()
        );
    }

    #[test]
    fn the_servers_cooldown_just_after_the_entry_puts_it_out_that_long() {
        let profile = profile();
        let (setup, atlas) = (setup(), Atlas::known());
        let cooldown =
            "0|n|s|0|0|msg_galaxy_gate_cooldown_active|{k:%HOURS%,v:2}{k:%MINUTES%,v:30}";
        // Said with no entry tried: nothing.
        let mut x4 = world(4, 1);
        legacy(&mut x4, cooldown, 0);
        let mut gate = VortexOfTerror::new(1);
        assert!(marks(&tick(&mut gate, &x4, &profile, (&setup, &atlas), 0)).is_empty());
        // At the portal, jumping: the server's answer puts it out 2 h 30 m.
        portal(&mut x4, 2, 1100, 41);
        assert!(tick(&mut gate, &x4, &profile, (&setup, &atlas), 1000).jump);
        legacy(&mut x4, cooldown, 2000);
        let orders = tick(&mut gate, &x4, &profile, (&setup, &atlas), 2000);
        assert_eq!(
            marks(&orders)[0].out.map(|o| (o.until, o.source)),
            Some((10 * H + 150 * 60_000, GateSource::ServerCooldown))
        );
        // A minute on: not the entry's answer any more.
        legacy(&mut x4, cooldown, 70_000);
        let mut gate = VortexOfTerror::new(1);
        tick(&mut gate, &x4, &profile, (&setup, &atlas), 3000);
        legacy(&mut x4, cooldown, 64_000);
        assert!(marks(&tick(&mut gate, &x4, &profile, (&setup, &atlas), 64_000)).is_empty());
    }

    #[test]
    fn a_completion_line_from_before_the_module_started_is_another_runs() {
        let profile = profile();
        let (setup, atlas) = (setup(), Atlas::default());
        // Said at 10:00 on its rooms; the module started (switched to) later.
        let mut room = world(236, 1);
        legacy(
            &mut room,
            "0|A|STD|log_msg_gg_completed_tunnel_of_terror",
            1000,
        );
        let mut gate = VortexOfTerror::new(1);
        assert!(marks(&tick(&mut gate, &room, &profile, (&setup, &atlas), 5000)).is_empty());
        // A new one, said since: counted.
        legacy(
            &mut room,
            "0|A|STD|log_msg_gg_completed_tunnel_of_terror",
            6000,
        );
        assert_eq!(
            marks(&tick(&mut gate, &room, &profile, (&setup, &atlas), 6000)).len(),
            1
        );
    }

    #[test]
    fn on_x4_with_two_unknown_portals_no_guess_and_the_design_that_led_in_is_kept() {
        let profile = profile();
        let setup = setup();
        let mut atlas = Atlas::known();
        // The vortex's and GG Cold Wave's portals, both unknown: neither.
        let mut x4 = world(4, 1);
        portal(&mut x4, 2, 9000, 41);
        portal(&mut x4, 3, 12_000, 42);
        let mut gate = VortexOfTerror::new(1);
        let orders = tick(&mut gate, &x4, &profile, (&setup, &atlas), 0);
        assert_eq!(orders.move_to, None);
        assert!(!orders.jump);
        // Cold Wave's learned (jumped once): the other's the only unknown, and it leads in.
        atlas.learn(atlas::Gate {
            map: 4,
            x: 12_000,
            y: 1000,
            to: 77,
        });
        let orders = tick(&mut gate, &x4, &profile, (&setup, &atlas), 1000);
        assert_eq!(orders.move_to, Some((9000, 1000)));
        tick(&mut gate, &world(227, 1), &profile, (&setup, &atlas), 2000);
        // Back on X-4, its design's the vortex's: taken though another is unknown and the
        // atlas has a portal there leading elsewhere.
        let mut x4 = world(4, 1);
        portal(&mut x4, 4, 5000, 43);
        portal(&mut x4, 3, 12_000, 41);
        let orders = tick(&mut gate, &x4, &profile, (&setup, &atlas), 3000);
        assert_eq!(orders.move_to, Some((12_000, 1000)));
    }

    #[test]
    fn a_cooldown_counts_only_from_the_jump_and_not_after_a_wrong_portal() {
        let profile = profile();
        let (setup, atlas) = (setup(), Atlas::known());
        let cooldown =
            "0|n|s|0|0|msg_galaxy_gate_cooldown_active|{k:%HOURS%,v:2}{k:%MINUTES%,v:30}";
        // Flying to the portal: no entry yet.
        let mut x4 = world(4, 1);
        portal(&mut x4, 2, 9000, 41);
        let mut gate = VortexOfTerror::new(1);
        assert!(!tick(&mut gate, &x4, &profile, (&setup, &atlas), 0).jump);
        legacy(&mut x4, cooldown, 1000);
        assert!(marks(&tick(&mut gate, &x4, &profile, (&setup, &atlas), 1000)).is_empty());
        // Jumped, but into another gate (Cold Wave): its cooldown isn't the vortex's.
        portal(&mut x4, 2, 1100, 41);
        assert!(tick(&mut gate, &x4, &profile, (&setup, &atlas), 2000).jump);
        let mut cold = world(77, 1);
        tick(&mut gate, &cold, &profile, (&setup, &atlas), 3000);
        legacy(&mut cold, cooldown, 4000);
        assert!(marks(&tick(&mut gate, &cold, &profile, (&setup, &atlas), 4000)).is_empty());
    }

    #[test]
    fn destroyed_inside_it_revives_as_configured() {
        assert!(!VortexOfTerror::new(1).revive_in_gate(&world(231, 1)));
    }
}
