//! Fleeing and repairing. It runs before the module every tick and takes the ship when the hull is
//! low or an enemy player is after us: it flies to the best safe place, waits there until repaired
//! and no enemy is around, then hands the ship back. Pure, like the module: the world, the profile
//! and the time in, orders out.
//!
//! Safe places are the map's portals and the battle stations on our side, each a circle. Still
//! losing hull while repairing at a portal, it jumps through
//! to repair on the other side, the module's travel bringing it back; only NPCs firing, it lets
//! the module have the ship until they stop; repaired, it settles a moment before handing back;
//! a repair whose hull and shield don't rise for 5 minutes, nothing about, lets go (no repair
//! gear, say), and isn't started again on that hull for half an hour.
//! Not yet: jumping away from enemies, the base, repair configs, the defensive ship ability,
//! and per-place run and jump modes (every place keeps its default).

use std::collections::HashMap;

use crate::api::{
    DragSpot, JumpMode, MapPlace, PlaceKind, Profile, RunMode, SafetyPlace, ShipKind, ShipMode,
    fraction,
};
use crate::game::atlas;
use crate::game::bot::Orders;
use crate::game::geometry::{Nearest, along, distance};
use crate::game::modules::labyrinth;
use crate::game::rng::Rng;
use crate::game::world::{Ms, World, due, map_name, secs};

/// Waiting this long at a safe place, the safety lets go for a while…
const ESCAPE_TIMEOUT: Ms = 120_000;
/// …until this.
const ESCAPE_TIMEOUT_RESET: Ms = 125_000;
/// Not ticked for this long, an escape is over.
const TICK_SKIP: Ms = 2500;
/// A new spot within the safe place at most this often, or this
/// once the flight ends inside it.
const MOVE_THROTTLE: Ms = 500;
const DEST_INSIDE_THROTTLE: Ms = 3000;
/// A portal's or station's safe circle (its diameter: 400, a base 500).
const RADIUS: f64 = 200.0;
const BASE_RADIUS: f64 = 250.0;
/// Parked this long, a hull lower than a tick ago means the repair is losing…
const REPAIR_SETTLE: Ms = 2000;
/// …and parked this long, a hull lower than at parking.
const STUCK_REPAIR: Ms = 7500;
/// Losing at a portal this near, it jumps through…
const PORTAL_JUMP_RANGE: f64 = 200.0;
/// …asking again at most this often (the last jump 3000 back)…
const JUMP_RETRY: Ms = 3000;
/// …and giving that portal up after this.
const JUMP_GIVE_UP: Ms = 20_000;
/// On the other side, a hull lower than on arrival after this, still falling, ends the repair
/// there (the far side's 7500 and 3000 ms).
const FAR_SIDE_STUCK: Ms = 7500;
const HULL_FALLING: Ms = 3000;
/// NPCs alone fire on it: the module has the ship until the hull stopped falling this long.
const SIEGE_OVER: Ms = 10_000;
/// A skipped repair lapses this long after it was last asked.
const HP_REPAIR_SKIP_LEASE: Ms = 2000;
/// Fleeing on sight goes on this much past the sight distance.
const SIGHT_EXIT_MARGIN: f64 = 1000.0;
/// Smart fleeing: how near an enemy counts as in its range…
const ENEMY_RANGE: f64 = 700.0;
/// …checked this often along the way to a safe place…
const ROUTE_STEP: f64 = 200.0;
/// …and again this often while fleeing; another place is taken once its way keeps this many
/// seconds more ahead of the enemies.
const REROUTE_EVERY: Ms = 1000;
/// Smart fleeing weighs only places at most this many times as far as the nearest: against a
/// faster hunter a long detour is lost anyway.
const DETOUR: f64 = 1.5;
/// A Sight escape, and the wait at the safe place, last until no enemy has been seen for this
/// long: the client shows ships only within about 2000, and a hunter steps just out of that.
const SIGHT_GONE: Ms = 30_000;
/// Our speed when the server hasn't said.
const FALLBACK_SPEED: f64 = 300.0;
/// Repaired, it holds the ship this much longer ("Safety cleared - resume in 3s").
const SETTLE: Ms = 3000;
/// The jump CPU's items, used as the ship's ability fleeing.
const JUMP_CPUS: [&str; 2] = ["equipment_extra_cpu_jp", "equipment_extra_cpu_jp-01"];

/// Parked to repair, neither hull nor shield risen this long with nothing attacking: the repair
/// is stalled, and isn't started again on that hull for this long.
const REPAIR_STALL: Ms = 300_000;
const REPAIR_STALL_RETRY: Ms = 1_800_000;

/// A repair that doesn't progress: no repair gear fitted, say.
#[derive(Clone, Copy, Debug, Default)]
struct Stall {
    /// Since when the best hull and shield stand.
    since: Ms,
    best: (i64, i64),
    /// Stalled at this hull, not repaired on it again until then.
    stalled: Option<(i64, Ms)>,
}

impl Stall {
    fn arm(&mut self, now: Ms, hp: i64, shield: i64) {
        (self.since, self.best) = (now, (hp, shield));
    }

    /// Parked again: the count goes on while hull and shield stand where it stood, so the
    /// module's turns in between (flying off and back) don't restart it.
    fn park(&mut self, now: Ms, hp: i64, shield: i64) {
        if self.since == 0 || self.best != (hp, shield) {
            self.arm(now, hp, shield);
        }
    }

    /// Whether the repair's stalled now; anything firing, or the hull or shield rising, starts
    /// the count again.
    fn stalled(&mut self, now: Ms, hp: i64, shield: i64, reset: bool) -> bool {
        if reset || hp > self.best.0 || shield > self.best.1 {
            self.arm(now, hp.max(self.best.0), shield.max(self.best.1));
            return false;
        }
        if now.saturating_sub(self.since) < REPAIR_STALL {
            return false;
        }
        self.stalled = Some((hp, now + REPAIR_STALL_RETRY));
        true
    }

    /// No repair now: stalled at this hull or lower, not long ago. A lower hull doesn't start
    /// another wait, since nothing repaired the higher one; a risen one shows repair works again.
    fn suppresses(&mut self, now: Ms, hp: i64) -> bool {
        match self.stalled {
            Some((at, until)) if hp <= at && now < until => true,
            _ => {
                self.stalled = None;
                false
            }
        }
    }
}

/// Repairing both configs: on the other one at most this long, back
/// once its shield stopped rising this long by more than `PROGRESS`, and
/// waiting at most this long to be back.
const MAX_OTHER: Ms = 60_000;
const STALL: Ms = 8000;
const PROGRESS: f64 = 0.001;
const RETURN_TIMEOUT: Ms = 15_000;

/// Repairing both configs: parked on the repair config, it
/// switches to the other so that one's shield refills too, then back.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
enum Second {
    #[default]
    Idle,
    /// On the other config since then, its best shield and when.
    Other {
        since: Ms,
        best: f64,
        best_at: Ms,
    },
    Returning {
        since: Ms,
    },
    Done,
}

/// Why the safety has the ship, most urgent first.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Escaping {
    /// An enemy attacks now.
    Enemy,
    /// An enemy in sight.
    Sight,
    Repair,
    /// At the safe place, waiting to be repaired and clear.
    Waiting,
    #[default]
    None,
}

/// A safe place: a portal or a battle station on our side.
#[derive(Clone, Debug, PartialEq)]
struct Place {
    x: i32,
    y: i32,
    portal: bool,
    kind: PlaceKind,
    run: RunMode,
    jump: JumpMode,
    radius: f64,
    name: String,
}

/// Waiting at a place to be repaired: since when, and the hull then and a tick ago.
#[derive(Clone, Copy, Debug)]
struct Parked {
    since: Ms,
    start_hp: i64,
    last_hp: i64,
}

/// Through a portal: the map left, when the jump began, and on arrival
/// when and with what hull.
#[derive(Clone, Copy, Debug)]
struct FarSide {
    from: u32,
    /// Staying there a while (repairing, or `AlwaysOtherSide`), else straight back.
    stay: bool,
    /// Repairing there, in the repair config.
    repair: bool,
    jumped: Ms,
    arrived: Option<(Ms, i64)>,
    /// On the way back to `from`.
    back: bool,
    /// Fled from an enemy: not back before it's forgotten (Remember enemies).
    until: Ms,
}

/// The map's portals safety would flee through by default: its own company's, to a known map,
/// not into a galaxy gate.
pub fn escape_portals(world: &World) -> Vec<(i32, i32)> {
    (places(world).into_iter())
        .filter(|p| p.portal && p.run != RunMode::Never)
        .map(|p| (p.x, p.y))
        .collect()
}

/// The map's safe places with their defaults: portals to a known
/// map, but not into a galaxy gate or the like, nor where it isn't known where they lead (an
/// event's mode portal opens a window instead of jumping); headquarters and repair stations; and,
/// never by default, own battle stations, booster and space stations.
fn places(world: &World) -> Vec<Place> {
    let atlas = atlas::Atlas::known();
    let faction = world.hero.as_ref().map(|h| h.faction);
    let portals = (world.portals.iter()).map(|(id, p)| {
        let to = (world.map_id).and_then(|map| atlas.leads_to(map, p.x, p.y));
        // Another company's own gate on the pirate maps: no jump through it for us.
        let theirs = (world.portal_company.get(id)).is_some_and(|&c| Some(c) != faction);
        // Into a galaxy gate: by where the atlas says it leads, or (they have no fixed place)
        // by the look of a gate's entry.
        let gg = to.is_some_and(|to| atlas::GG_MAPS.contains(&to))
            || crate::game::modules::galaxy_gate::ENTRY_DESIGNS.contains(&p.design);
        // `Always` with a target map that isn't a gate's, else `Never`. Not knowing
        // where it leads counts only on a map whose portals the atlas knows: an extra one there
        // is an event's mode portal (seen on OpenOrbit's 1-1: it opens a window, no jump), while
        // without the atlas every portal would be `Never` and there'd be no escape at all.
        let unknown = to.is_none() && world.map_id.is_some_and(|m| atlas.knows(m));
        // In the Frozen Labyrinth, walls cut each map into four sides: a portal on another
        // side than the hero's can't be reached.
        let walled = world.map_id.is_some_and(labyrinth::is_lab_map)
            && world.hero.as_ref().is_some_and(|h| {
                // Where its move began: the walls keep it on that side.
                let side = labyrinth::side_of(h.motion.from, labyrinth::lab_size(world));
                !labyrinth::on_side(side, (p.x, p.y), labyrinth::lab_size(world), 0.0)
            });
        let run = if gg || unknown || theirs || walled {
            RunMode::Never
        } else {
            RunMode::Always
        };
        let name = to.map_or_else(|| "Portal".to_owned(), |to| format!("→ {}", map_name(to)));
        Place::new(PlaceKind::Portal, p.x, p.y, run, name)
    });
    let stations = (world.stations.values()).filter_map(|s| {
        let (kind, run, name) = match s.kind.as_str() {
            "battlestation" if world.station_ours(s) => {
                let name = if s.name.is_empty() {
                    "Battle station"
                } else {
                    &s.name
                };
                (PlaceKind::Cbs, RunMode::Never, name)
            }
            _ if s.hq() => (PlaceKind::Base, RunMode::Always, "Headquarters"),
            _ if s.repair_dock() => (PlaceKind::Base, RunMode::Always, "Repair station"),
            "booster_station" => (PlaceKind::Base, RunMode::Never, "Booster station"),
            _ => return None,
        };
        Some(Place::new(kind, s.x, s.y, run, name.to_owned()))
    });
    let space = (world.space_stations.values()).map(|&(x, y)| {
        Place::new(
            PlaceKind::Base,
            x,
            y,
            RunMode::Never,
            "Space station".to_owned(),
        )
    });
    portals.chain(stations).chain(space).collect()
}

/// The map's portals the safety may use, as the profile has them (not set to Never).
pub fn usable_portals(world: &World, profile: &Profile) -> Vec<(i32, i32)> {
    (places(world).into_iter())
        .filter(|p| p.portal)
        .map(|p| p.with_set(world, profile))
        .filter(|p| p.run != RunMode::Never)
        .map(|p| p.at())
        .collect()
}

/// The map's bases (headquarters, repair and booster stations, and space stations).
pub(crate) fn bases(world: &World) -> impl Iterator<Item = (i32, i32)> {
    (places(world).into_iter())
        .filter(|p| p.kind == PlaceKind::Base)
        .map(|p| (p.x, p.y))
}

/// Where to flee a player to: the nearest safe place that may
/// be fled to (`Always` or `EnemyFleeOnly`), a little inside it on our side; portals are among
/// them.
pub fn flee_to(world: &World, profile: &Profile, from: (i32, i32)) -> Option<(i32, i32)> {
    let place = (places(world).into_iter())
        .map(|p| p.with_set(world, profile))
        .filter(|p| matches!(p.run, RunMode::Always | RunMode::EnemyFleeOnly))
        .nearest(from, |p| p.at())?;
    Some(along(place.at(), from, place.radius * 0.6))
}

/// Where an NPC flagged Drag to spot is led, the nearest to `from`
/// of: the company's headquarters on the map (not with Portal), a portal the safety may use
/// (not with Base); with its kind.
pub fn drag_spot(
    world: &World,
    profile: &Profile,
    mode: DragSpot,
    from: (i32, i32),
) -> Option<((i32, i32), &'static str)> {
    let faction = world.faction();
    let bases = (world.stations.values())
        .filter(|s| mode != DragSpot::Portal && s.faction == faction)
        .filter(|s| s.hq())
        .map(|s| ((s.x, s.y), "base"));
    let portals = (places(world).into_iter())
        .filter(|p| mode != DragSpot::Base && p.portal)
        .map(|p| p.with_set(world, profile))
        .filter(|p| p.run != RunMode::Never)
        .map(|p| (p.at(), "portal"));
    bases.chain(portals).nearest(from, |a| a.0)
}

/// The map's safe places with their defaults, for the editor.
pub fn view(world: &World) -> Vec<MapPlace> {
    (places(world).into_iter())
        .map(|p| MapPlace {
            place: SafetyPlace {
                kind: p.kind,
                x: p.x,
                y: p.y,
                run_mode: p.run,
                jump_mode: p.jump,
            },
            name: p.name,
        })
        .collect()
}

impl Place {
    /// A place with its defaults: portals jumped through escaping an attack (`Escaping`),
    /// bases a wider circle.
    fn new(kind: PlaceKind, x: i32, y: i32, run: RunMode, name: String) -> Self {
        Self {
            name,
            x,
            y,
            portal: kind == PlaceKind::Portal,
            kind,
            run,
            jump: if kind == PlaceKind::Portal {
                JumpMode::Escaping
            } else {
                JumpMode::Never
            },
            radius: if kind == PlaceKind::Base {
                BASE_RADIUS
            } else {
                RADIUS
            },
        }
    }

    /// As the profile has it on this map, if changed there (matched within 100).
    fn with_set(mut self, world: &World, profile: &Profile) -> Self {
        let set = (world.map_id)
            .and_then(|map| profile.safety_places.get(&map))
            .and_then(|places| {
                places.iter().find(|p| {
                    p.kind == self.kind && (p.x - self.x).abs() < 100 && (p.y - self.y).abs() < 100
                })
            });
        if let Some(set) = set {
            self.run = set.run_mode;
            if self.portal {
                self.jump = set.jump_mode;
            }
        }
        self
    }

    fn at(&self) -> (i32, i32) {
        (self.x, self.y)
    }

    /// Within 0.8 of its radius.
    fn inside(&self, at: (i32, i32)) -> bool {
        distance(at, self.at()) < self.radius * 0.8
    }
}

/// The safety's state for one bot run.
#[derive(Default)]
pub struct Safety {
    escape: Escaping,
    place: Option<Place>,
    /// Since when it waits.
    waiting_since: Option<Ms>,
    last_tick: Option<Ms>,
    /// Enemies that attacked us, until when they're run from.
    remembered: HashMap<i32, Ms>,
    moved_at: Option<Ms>,
    /// For where in the safe place to stop.
    rng: Rng,
    parked: Option<Parked>,
    far_side: Option<FarSide>,
    /// The portal it last tried to jump through and since when, and the last jump asked.
    jump_try: Option<((i32, i32), Ms)>,
    jumped_at: Option<Ms>,
    /// Portals given up on this map, and the map.
    given_up: Vec<(i32, i32)>,
    map: Option<u32>,
    /// NPCs alone fire on it: the module has the ship.
    npc_siege: bool,
    /// The hull a tick ago, and when it last fell.
    hp: Option<i64>,
    hp_fell_at: Option<Ms>,
    /// Repaired: it holds the ship until then.
    resume_at: Option<Ms>,
    second: Second,
    stall: Stall,
    /// No repair for the hull until then (a 2000 ms lease).
    hp_repair_skipped: Option<Ms>,
    /// Smart fleeing: when the way to the place was last checked, whether this escape was
    /// rerouted already (once at most), and the places it turned from.
    rerouted_at: Option<Ms>,
    rerouted: bool,
    left: Vec<(i32, i32)>,
    /// When an enemy to run from was last seen.
    enemy_seen_at: Option<Ms>,
}

impl Safety {
    pub fn new(seed: u64) -> Self {
        Self {
            rng: Rng::new(seed),
            ..Self::default()
        }
    }

    pub fn escaping(&self) -> Escaping {
        self.escape
    }

    /// The enemy `id` is run from as one that fired at us, until `until` at least (told by the
    /// fleet, see [`super::shared_danger`]).
    pub fn remember(&mut self, id: i32, until: Ms) {
        let at = self.remembered.entry(id).or_default();
        *at = (*at).max(until);
    }

    /// Every enemy remembered forgotten: ids from another game server mean other players.
    pub fn forget(&mut self) {
        self.remembered.clear();
    }

    /// No repair escape now, fleeing enemies only (the Ore Seller holds
    /// it while selling); renewed every tick, it lapses after 2 s.
    pub fn skip_hp_repair(&mut self, now: Ms) {
        self.hp_repair_skipped = Some(now + HP_REPAIR_SKIP_LEASE);
    }

    fn hp_repair_skipped(&self, now: Ms) -> bool {
        self.hp_repair_skipped.is_some_and(|until| now < until)
    }

    /// Repairing at a safe place now: escaping, parked there (or on
    /// the far side of a portal), the hull below the repair hull. The event config and the
    /// rotation wait for it.
    pub fn repairing(&self, world: &World, profile: &Profile) -> bool {
        let at_place = self.parked.is_some() || self.far_side.is_some_and(|f| f.arrived.is_some());
        self.escape != Escaping::None
            && at_place
            && (world.hero.as_ref())
                .is_some_and(|h| h.hull_share() < fraction(profile.safety.repair_hp_until_percent))
    }

    /// One tick: whether the module may fly this tick; if not, the safety's
    /// orders are in `orders`.
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        let Some(hero) = &world.hero else {
            return true;
        };
        self.remembered.retain(|_, until| now < *until);
        let hp = hero.hitpoints;
        if self.hp.is_some_and(|before| hp < before) {
            self.hp_fell_at = Some(now);
        }
        self.hp = Some(hp);
        if world.map_id != self.map {
            self.map = world.map_id;
            self.given_up.clear();
        }
        if let Some(until) = self.resume_at {
            if now < until {
                return false;
            }
            self.resume_at = None;
        }
        if let Some(free) = self.far_side(world, profile, now) {
            // A map load isn't a gap between ticks.
            self.last_tick = Some(now);
            return free;
        }
        // Waited out: the module has the ship a few seconds.
        if self.should_time_out(now) {
            return true;
        }
        self.end_siege(world, profile, now);
        let was = self.escape;
        self.active_tick(world, profile, now);
        if self.resume_at.is_some() {
            return false;
        }
        if was != Escaping::Enemy && self.escape == Escaping::Enemy {
            self.ship_ability(world, profile, now, orders);
        }
        let Some(place) = self.place.clone().filter(|_| self.escape != Escaping::None) else {
            self.parked = None;
            return true;
        };
        let here = hero.motion.at(now);
        if !place.inside(here) {
            self.parked = None;
            self.move_to(world, profile, &place, now, orders);
            return false;
        }
        let tier = self.escape;
        // On a portal escaping: through it, or once the hull fell in the
        // last 200 ms; back at once unless it stays on the other side.
        let falling = self
            .hp_fell_at
            .is_some_and(|at| now.saturating_sub(at) <= 200);
        let escape_jump = place.portal
            && place.jump != JumpMode::Never
            && (place.jump as u8 > tier as u8 || falling);
        if escape_jump {
            let repair = tier == Escaping::Repair
                || (tier == Escaping::Waiting && !self.hp_repair_skipped(now));
            let stay = place.jump == JumpMode::AlwaysOtherSide || repair;
            match self.jump(world, profile, &place, now, (stay, repair), orders) {
                Some(held) => return held,
                None => return self.given_up(),
            }
        }
        self.escape = Escaping::Waiting;
        if self.parked.is_none() {
            self.second = Second::Idle;
            self.stall.park(now, hp, i64::from(hero.shield));
        }
        let parked = *self.parked.get_or_insert(Parked {
            since: now,
            start_hp: hp,
            last_hp: hp,
        });
        self.second(world, profile, now);
        let parked_for = now.saturating_sub(parked.since);
        let stuck = parked_for > STUCK_REPAIR && hp < parked.start_hp;
        // Still losing hull at a portal: through it, to repair on the other side.
        // A jump begun goes on until through or given up.
        let losing = (parked_for >= REPAIR_SETTLE && hp < parked.last_hp) || stuck;
        let jumping = self.jump_try.is_some_and(|(at, _)| at == place.at());
        let repair = !self.hp_repair_skipped(now);
        if place.portal && place.jump != JumpMode::Never && ((losing && repair) || jumping) {
            match self.jump(world, profile, &place, now, (true, true), orders) {
                Some(held) => return held,
                None => return self.given_up(),
            }
        }
        // NPCs alone fire on it and it can't jump away: the module may fight back.
        if stuck
            && world.under_fire()
            && !self.under_attack(world, profile, now)
            && !self.has_enemy(world, profile, now)
        {
            self.npc_siege = true;
            self.reset();
            return true;
        }
        // The repair not progressing, nothing about: the module goes on.
        let reset = world.under_fire() || self.has_enemy(world, profile, now);
        if !self.done_repairing(world, profile, now)
            && self.stall.stalled(now, hp, i64::from(hero.shield), reset)
        {
            tracing::info!(
                "safety: Repair not progressing at {}: hull {hp}/{} has not risen in {} min with nothing attacking - releasing the hold so the module can go on. Check that the ship has repair gear fitted",
                place.name,
                hero.hitpoints_max,
                now.saturating_sub(self.stall.since) / 60_000
            );
            // Only the shield not filling (the hull up already): no hold on a hull repair later,
            // which would otherwise keep any hull from being repaired for 30 min.
            if hero.hull_share() >= fraction(profile.safety.repair_hp_until_percent) {
                self.stall.stalled = None;
            }
            self.reset();
            return true;
        }
        if self.done_repairing(world, profile, now)
            && !self.has_enemy(world, profile, now)
            && !self.enemy_seen_lately(now)
        {
            self.reset();
            self.resume_at = Some(now + SETTLE);
            return false;
        }
        if let Some(parked) = &mut self.parked {
            parked.last_hp = hp;
        }
        false
    }

    /// Through `place`, a portal: onto it, then the jump, again now and then; `None` once given
    /// up on it, else whether the module may fly (never).
    fn jump(
        &mut self,
        world: &World,
        profile: &Profile,
        place: &Place,
        now: Ms,
        (stay, repair): (bool, bool),
        orders: &mut Orders,
    ) -> Option<bool> {
        let here = world.hero_at(now)?;
        let (_, since) = *self.jump_try.get_or_insert((place.at(), now));
        if now.saturating_sub(since) > JUMP_GIVE_UP {
            self.given_up.push(place.at());
            self.jump_try = None;
            self.place = None;
            return None;
        }
        if distance(here, place.at()) > PORTAL_JUMP_RANGE {
            orders.move_to = Some(place.at());
        } else if due(self.jumped_at, JUMP_RETRY, now) {
            orders.jump = true;
            self.jumped_at = Some(now);
            if let Some(from) = world.map_id {
                // No longer than its own memory would wait: the fleet's, kept longer for
                // fleeing on sight, doesn't stretch the wait.
                let own = now + secs(profile.running.remember_enemies_s);
                let until = (self.remembered.values().copied())
                    .filter(|&until| until > now)
                    .max()
                    .map_or(0, |until| until.min(own));
                self.far_side.get_or_insert(FarSide {
                    from,
                    stay,
                    repair,
                    jumped: now,
                    arrived: None,
                    back: false,
                    until,
                });
            }
        }
        Some(false)
    }

    /// Through a portal: `None` when not, else whether the
    /// module may fly. Jumped clear, it goes back to the map it left (travel driven by
    /// the bot, see [`Self::returning`]); staying, it stands where it came out until repaired
    /// (or, `AlwaysOtherSide` without a repair, until the hull and shield are up), then goes
    /// back; an enemy firing there, or the hull still falling, lets the safety start over there.
    /// Back, it finishes the repair at a place there before handing back.
    fn far_side(&mut self, world: &World, profile: &Profile, now: Ms) -> Option<bool> {
        let far = self.far_side?;
        let hero = world.hero.as_ref()?;
        if world.map_id == Some(far.from) {
            if far.back {
                self.far_side = None;
                self.reset();
                // Already up (repaired over there): done, not off to the repair place again
                // (through the same portal, over and over). By the hull: back in the run config,
                // the shield is that config's, maybe never filled.
                let up = hero.hull_share() >= fraction(profile.safety.repair_hp_until_percent);
                if up {
                    tracing::info!("safety: Returned to map {} - repaired", map_name(far.from));
                    return None;
                }
                tracing::info!(
                    "safety: Returned to map {} - finishing the repair",
                    map_name(far.from)
                );
                self.escape = Escaping::Repair;
                self.last_tick = Some(now);
                return None;
            }
            // Not through yet: the jump goes on from the waiting.
            if now.saturating_sub(far.jumped) > JUMP_GIVE_UP {
                self.far_side = None;
            }
            return None;
        }
        self.jump_try = None;
        if far.back {
            return Some(false);
        }
        let to = world.map_id.map_or_else(String::new, map_name);
        // Fled from an enemy: kept here (repairing) until it's forgotten, not back into it.
        if now < far.until {
            if self.far_side.is_some_and(|f| f.arrived.is_none()) {
                tracing::info!(
                    "safety: Jumped clear to map {to} from an enemy - staying {}s before map {}",
                    (far.until - now) / 1000,
                    map_name(far.from)
                );
            }
            if let Some(f) = &mut self.far_side {
                f.arrived.get_or_insert((now, hero.hitpoints));
            }
            if self.under_attack(world, profile, now) {
                tracing::info!(
                    "safety: Taking damage on the far side - letting safety re-evaluate on map {to}"
                );
                self.far_side = None;
                self.reset();
                return None;
            }
            self.second(world, profile, now);
            return Some(false);
        }
        if !far.stay {
            tracing::info!(
                "safety: Jumped clear to map {to} - returning to map {}",
                map_name(far.from)
            );
            return self.go_back();
        }
        let (since, start_hp) = *self
            .far_side
            .as_mut()?
            .arrived
            .get_or_insert((now, hero.hitpoints));
        let safety = &profile.safety;
        let up = hero.hull_share() >= fraction(safety.repair_hp_until_percent)
            && hero.shield_share() >= fraction(safety.refill_shield_to_percent);
        if (far.repair && self.done_repairing(world, profile, now)) || up {
            tracing::info!(
                "safety: Far-side repair complete - returning to map {}",
                map_name(far.from)
            );
            return self.go_back();
        }
        if !far.repair {
            // Staying only for the place's jump mode: hit, straight back.
            if self
                .hp_fell_at
                .is_some_and(|at| now.saturating_sub(at) <= 100)
            {
                tracing::info!(
                    "safety: Far-side repair interrupted - returning to map {}",
                    map_name(far.from)
                );
                return self.go_back();
            }
            return Some(false);
        }
        let falling = self
            .hp_fell_at
            .is_some_and(|at| now.saturating_sub(at) <= HULL_FALLING);
        if self.under_attack(world, profile, now)
            || (now.saturating_sub(since) > FAR_SIDE_STUCK && hero.hitpoints < start_hp && falling)
        {
            tracing::info!(
                "safety: Taking damage on the far side - letting safety re-evaluate on map {to}"
            );
            self.far_side = None;
            self.reset();
            return None;
        }
        self.second(world, profile, now);
        Some(false)
    }

    /// Off back to the map it jumped from; the ship's held meanwhile.
    fn go_back(&mut self) -> Option<bool> {
        if let Some(far) = &mut self.far_side {
            far.back = true;
        }
        Some(false)
    }

    /// The map the safety is on its way back to, the bot's travel taking it there.
    pub fn returning(&self) -> Option<u32> {
        self.far_side.filter(|f| f.back).map(|f| f.from)
    }

    /// Not back after all (no way back known, `why`): it stays where it is, the safety starting
    /// over.
    pub fn stay_here(&mut self, why: &str) {
        if let Some(far) = self.far_side.take_if(|f| f.back) {
            tracing::warn!("safety: {why} {} - staying here", map_name(far.from));
            self.reset();
        }
    }

    /// A portal given up on (it won't jump): waiting
    /// there turns back into a repair, so the next tick picks another place; the ship's held.
    fn given_up(&mut self) -> bool {
        if self.escape == Escaping::Waiting {
            self.escape = Escaping::Repair;
        }
        self.waiting_since = None;
        self.parked = None;
        false
    }

    /// Starting to flee an enemy that fires, the ship's ability when the safe place is far
    /// enough: the jump CPU, as its ability key never resolves.
    fn ship_ability(&self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let (Some(place), Some(hero)) = (&self.place, &world.hero) else {
            return;
        };
        let min = f64::from(profile.running.ship_ability_min_distance);
        if distance(hero.motion.at(now), place.at()) < min {
            return;
        }
        let ready = |id: &str| {
            world
                .menu
                .get(id)
                .is_some_and(|i| i.available && !i.blocked)
        };
        if let Some(cpu) = JUMP_CPUS.into_iter().find(|id| ready(id)) {
            orders.use_items.push(cpu.to_owned());
        }
    }

    /// An NPC siege ends when an enemy player turns up, or the hull stopped falling a while.
    fn end_siege(&mut self, world: &World, profile: &Profile, now: Ms) {
        if self.npc_siege
            && (self.has_enemy(world, profile, now) || due(self.hp_fell_at, SIEGE_OVER, now))
        {
            self.npc_siege = false;
        }
    }

    /// The ship is destroyed or just back: nothing to escape from, no siege, no far side.
    pub fn release(&mut self) {
        self.reset();
        self.npc_siege = false;
        self.far_side = None;
        self.resume_at = None;
    }

    /// A captcha has the ship and the safety starts over, unless through a portal (jumped or on
    /// the way back), which goes on after it.
    pub fn yield_to_captcha(&mut self, world: &World) {
        if self.far_side.is_some_and(|f| world.map_id != Some(f.from)) {
            return;
        }
        self.release();
    }

    /// Back to nothing to escape from.
    fn reset(&mut self) {
        self.escape = Escaping::None;
        self.place = None;
        self.parked = None;
        self.jump_try = None;
        self.rerouted = false;
        self.left.clear();
    }

    /// After waiting `ESCAPE_TIMEOUT` it lets the
    /// module have the ship until `ESCAPE_TIMEOUT_RESET`, then waits afresh; and a long gap
    /// between ticks ends an escape.
    fn should_time_out(&mut self, now: Ms) -> bool {
        // A wait that ended, however, doesn't count towards the next one.
        if self.escape != Escaping::Waiting {
            self.waiting_since = None;
        }
        if self.escape == Escaping::Waiting {
            let since = *self.waiting_since.get_or_insert(now);
            let waited = now.saturating_sub(since);
            if waited > ESCAPE_TIMEOUT {
                if waited > ESCAPE_TIMEOUT_RESET {
                    self.waiting_since = None;
                }
                return true;
            }
        }
        if self
            .last_tick
            .is_some_and(|last| now.saturating_sub(last) > TICK_SKIP)
        {
            self.escape = Escaping::None;
        }
        self.last_tick = Some(now);
        false
    }

    /// Why to escape, and where to, when that changes.
    fn active_tick(&mut self, world: &World, profile: &Profile, now: Ms) {
        let old = self.escape;
        self.escape = self.why(world, profile, now);
        // The enemy gone: settle a moment before handing back ("Escape tier X -> NONE - resume
        // in 3s").
        if matches!(old, Escaping::Enemy | Escaping::Sight) && self.escape == Escaping::None {
            tracing::info!("safety: Escape tier {old:?} -> None - resume in 3s");
            self.resume_at = Some(now + SETTLE);
        }
        if matches!(self.escape, Escaping::None | Escaping::Waiting) {
            return;
        }
        // Fired on while parked: it stays with where it parked if that place serves an escape
        // from an enemy too (a portal it jumps through, see `tick`).
        let bounce = old == Escaping::Waiting
            && self.escape == Escaping::Enemy
            && self.parked.is_some()
            && (self.place.as_ref()).is_some_and(|p| p.run as u8 <= Escaping::Enemy as u8);
        if bounce {
            if let Some(place) = &self.place {
                let what = if place.portal && place.jump != JumpMode::Never {
                    "jumping through"
                } else {
                    "holding"
                };
                tracing::info!(
                    "safety: Under enemy fire while parked at {} - {what}",
                    place.name
                );
            }
            return;
        }
        if self.escape != old || self.place.is_none() {
            // A new escape: no reroute taken, no place turned from.
            if !matches!(old, Escaping::Enemy | Escaping::Sight) {
                self.rerouted = false;
                self.left.clear();
            }
            self.place = self.best_place(world, profile, now);
            self.rerouted_at = Some(now);
        } else if profile.running.smart_fleeing
            && matches!(self.escape, Escaping::Enemy | Escaping::Sight)
            && self.parked.is_none()
            && self.jump_try.is_none()
            && due(self.rerouted_at, REROUTE_EVERY, now)
        {
            self.rerouted_at = Some(now);
            self.reroute(world, profile, now);
        }
        if self.place.is_none() {
            self.escape = Escaping::None;
        }
    }

    fn why(&mut self, world: &World, profile: &Profile, now: Ms) -> Escaping {
        if self.escape == Escaping::Enemy || self.under_attack(world, profile, now) {
            Escaping::Enemy
        } else if self.escape == Escaping::Waiting {
            Escaping::Waiting
        } else if self.in_sight(world, profile, now) {
            Escaping::Sight
        } else if !self.npc_siege
            && !self.hp_repair_skipped(now)
            && !(self.stall).suppresses(now, world.hero.as_ref().map_or(0, |h| h.hitpoints))
            && self.needs_repairing(world, profile)
        {
            Escaping::Repair
        } else {
            Escaping::None
        }
    }

    /// Fleeing on sight goes on while an enemy's within the sight distance and 1000 more
    /// (`SIGHT_EXIT_MARGIN`) and for 30 s after one was last seen (`SIGHT_GONE`: out of the
    /// client's view isn't gone), or for good without "stop running out of sight".
    fn in_sight(&mut self, world: &World, profile: &Profile, now: Ms) -> bool {
        let sight = f64::from(profile.running.max_sight_distance);
        if self.escape != Escaping::Sight {
            return self.has_enemy_within(world, profile, now, sight);
        }
        !profile.running.stop_running_out_of_sight
            || self.has_enemy_within(world, profile, now, sight + SIGHT_EXIT_MARGIN)
            || self.enemy_seen_lately(now)
    }

    /// An enemy to run from seen within the last 30 s (`SIGHT_GONE`).
    fn enemy_seen_lately(&self, now: Ms) -> bool {
        (self.enemy_seen_at).is_some_and(|at| now.saturating_sub(at) < SIGHT_GONE)
    }

    /// Below the repair hull, or below the "no NPC" one when not fighting (or
    /// the target still has over 90% of its hull).
    fn needs_repairing(&self, world: &World, profile: &Profile) -> bool {
        let hp = world.hero_hull();
        let safety = &profile.safety;
        let fight_young = || {
            let Some(target) = world.attacking.and_then(|id| world.ships.get(&id)) else {
                return world.attacking.is_none();
            };
            target
                .hull
                .is_some_and(|(hp, max)| max > 0 && hp as f64 / max as f64 > 0.9)
        };
        self.escape == Escaping::Repair
            || hp < fraction(safety.repair_hp_below_percent)
            || (hp < fraction(safety.repair_hp_no_npc_percent) && fight_young())
    }

    /// Repaired, without switching to the repair config; at once with the repair skipped.
    fn done_repairing(&self, world: &World, profile: &Profile, now: Ms) -> bool {
        if self.hp_repair_skipped(now) {
            return true;
        }
        let Some(hero) = &world.hero else { return true };
        hero.shield_share() >= fraction(profile.safety.refill_shield_to_percent)
            && hero.hull_share() >= fraction(profile.safety.repair_hp_until_percent)
            && (!profile.safety.repair_both_configs || self.second == Second::Done)
    }

    /// The ship config and formation the safety wants, while it has the ship: the repair config
    /// waiting to be repaired (the other one while refilling that, see [`Second`]), the run
    /// config fleeing; `None` to leave them.
    pub fn mode(&self, profile: &Profile) -> Option<ShipMode> {
        let repair = profile.safety.repair_config;
        if self.returning().is_some() {
            return Some(profile.configs.run);
        }
        let waiting = self.escape == Escaping::Waiting
            || self
                .far_side
                .is_some_and(|f| f.repair && f.arrived.is_some())
            || self.resume_at.is_some();
        if waiting {
            return Some(if matches!(self.second, Second::Other { .. }) {
                ShipMode {
                    config: 3 - repair.config,
                    ..repair
                }
            } else {
                repair
            });
        }
        (self.escape != Escaping::None).then_some(profile.configs.run)
    }

    /// One step of repairing both configs.
    fn second(&mut self, world: &World, profile: &Profile, now: Ms) {
        let Some(hero) = &world.hero else { return };
        let target = fraction(profile.safety.refill_shield_to_percent);
        if !profile.safety.repair_both_configs || target <= 0.0 {
            self.second = Second::Done;
            return;
        }
        let on_repair = world.config == Some(profile.safety.repair_config.config);
        // Anything firing at the hero, NPCs too.
        let attacked = world.under_fire();
        let shield = hero.shield_share();
        self.second = match self.second {
            Second::Idle if attacked || !on_repair => Second::Idle,
            Second::Idle if hero.shield_max <= 0 => Second::Done,
            Second::Idle => Second::Other {
                since: now,
                best: 0.0,
                best_at: now,
            },
            Second::Other { since, .. } if attacked || now.saturating_sub(since) >= MAX_OTHER => {
                Second::Returning { since: now }
            }
            other @ Second::Other { .. } if on_repair => other,
            Second::Other { .. } if hero.shield_max <= 0 || shield >= target => {
                Second::Returning { since: now }
            }
            Second::Other { since, best, .. } if shield > best + PROGRESS => Second::Other {
                since,
                best: shield,
                best_at: now,
            },
            Second::Other { best_at, .. } if now.saturating_sub(best_at) >= STALL => {
                Second::Returning { since: now }
            }
            Second::Returning { since }
                if on_repair || now.saturating_sub(since) >= RETURN_TIMEOUT =>
            {
                Second::Done
            }
            unchanged => unchanged,
        };
    }

    /// With "run from enemies", an enemy player firing at us now (remembered for
    /// a while, which counts only for the sight tier, [`Self::has_enemy`]).
    fn under_attack(&mut self, world: &World, profile: &Profile, now: Ms) -> bool {
        if !profile.running.run_from_enemies {
            return false;
        }
        let Some(hero) = world.hero_id() else {
            return false;
        };
        let firing: Vec<i32> = enemies(world, profile)
            .filter(|id| world.ships.get(id).is_some_and(|s| s.fires_at(hero)))
            .collect();
        for &id in &firing {
            self.attacking(world, profile, id, now);
        }
        !firing.is_empty()
    }

    /// Any enemy to run from, within the sight distance.
    fn has_enemy(&mut self, world: &World, profile: &Profile, now: Ms) -> bool {
        let sight = f64::from(profile.running.max_sight_distance);
        self.has_enemy_within(world, profile, now, sight)
    }

    /// An enemy that attacks or attacked us (with "run from enemies"), or
    /// within `sight` (by line of sight).
    fn has_enemy_within(&mut self, world: &World, profile: &Profile, now: Ms, sight: f64) -> bool {
        let running = &profile.running;
        if !running.run_from_enemies && !running.run_by_line_of_sight {
            return false;
        }
        let seen = enemies(world, profile).any(|id| self.run_from(world, profile, id, now, sight));
        if seen {
            self.enemy_seen_at = Some(now);
        }
        seen
    }

    /// An enemy player fires at us (with "run from enemies"), or is within its range of us:
    /// past dodging, the nearest way out is the one left.
    fn fired_on(&mut self, world: &World, profile: &Profile, now: Ms) -> bool {
        if self.under_attack(world, profile, now) {
            return true;
        }
        let Some(here) = world.hero_at(now) else {
            return false;
        };
        (threats(world, profile, now).iter()).any(|&(at, _)| distance(at, here) <= ENEMY_RANGE)
    }

    /// An enemy that attacks or attacked us (with "run from enemies"), or
    /// (by line of sight) is within `sight`.
    fn run_from(&mut self, world: &World, profile: &Profile, id: i32, now: Ms, sight: f64) -> bool {
        if profile.running.run_from_enemies && self.attacking(world, profile, id, now) {
            return true;
        }
        let running = &profile.running;
        let (Some(hero), Some(ship)) = (&world.hero, world.ships.get(&id)) else {
            return false;
        };
        running.run_by_line_of_sight && distance(ship.motion.at(now), hero.motion.at(now)) < sight
    }

    /// Firing at us now remembers it for a while.
    fn attacking(&mut self, world: &World, profile: &Profile, id: i32, now: Ms) -> bool {
        let hero = world.hero_id();
        if (world.ships.get(&id)).is_some_and(|s| hero.is_some_and(|h| s.fires_at(h))) {
            // Not shorter than the fleet has it remembered.
            self.remember(id, now + secs(profile.running.remember_enemies_s));
        }
        self.remembered.get(&id).is_some_and(|&until| now < until)
            || world.blacklisted.contains_key(&id)
    }

    /// The nearest place, by distance to its centre (a station's farther fleeing). With smart
    /// fleeing and not fired on yet, the nearest whose way stays out of every enemy's range
    /// among those at most 1.5 times as far (`DETOUR`), not one turned from, else the nearest;
    /// without it, when fleeing an enemy and the nearest isn't within `run_to_furthest_portal`,
    /// the first one nearer to us than to every enemy player around.
    fn best_place(&mut self, world: &World, profile: &Profile, now: Ms) -> Option<Place> {
        let hero = world.hero.as_ref()?;
        let here = hero.motion.at(now);
        let given_up = |x: i32, y: i32| {
            (self.given_up.iter()).any(|&(gx, gy)| (gx - x).abs() <= 100 && (gy - y).abs() <= 100)
        };
        // Not given up on, nor in an avoided zone.
        let avoided = (world.map_id).and_then(|m| profile.avoided.get(&m));
        let size = world.size();
        let mut places: Vec<(f64, Place)> = (places(world).into_iter())
            .filter(|p| !(p.portal && given_up(p.x, p.y)))
            .filter(|p| !(p.portal && avoided.is_some_and(|z| z.contains(p.at(), size))))
            .map(|p| p.with_set(world, profile))
            // The run mode allows this escape.
            .filter(|p| p.run as u8 <= self.escape as u8)
            .map(|p| {
                // Fleeing, a station counts farther than a portal.
                let fleeing = matches!(self.escape, Escaping::Enemy | Escaping::Sight);
                let penalty = match (fleeing, p.kind) {
                    (true, PlaceKind::Cbs) => 2.0,
                    (true, PlaceKind::Base) => 1.5,
                    _ => 1.0,
                };
                (distance(here, p.at()) * penalty, p)
            })
            .collect();
        places.sort_by(|a, b| a.0.total_cmp(&b.0));
        // Smart fleeing: fired on, the nearest place; not yet, the nearest near enough whose way
        // there stays out of every enemy's range, else the nearest (never a far corner: a faster
        // hunter catches up on a long way round anyway).
        let threats = threats(world, profile, now);
        let fleeing = matches!(self.escape, Escaping::Enemy | Escaping::Sight);
        if profile.running.smart_fleeing && fleeing && !threats.is_empty() {
            if self.fired_on(world, profile, now) {
                return places.first().map(|(_, p)| p.clone());
            }
            let speed = our_speed(world);
            let nearest = places.first()?.0;
            let clear = (places.iter())
                .take_while(|(d, _)| *d <= nearest * DETOUR)
                .find(|(_, p)| {
                    !self.left.contains(&p.at())
                        && route_margin(here, p.at(), speed, &threats) >= 0.0
                });
            return clear.or(places.first()).map(|(_, p)| p.clone());
        }
        let (best_distance, best) = places.first()?.clone();
        let furthest = f64::from(profile.running.run_to_furthest_portal);
        if self.escape == Escaping::Repair || furthest == 0.0 || best_distance < furthest {
            return Some(best);
        }
        let chased: Vec<(i32, i32)> = enemies(world, profile)
            .filter_map(|id| world.ships.get(&id).map(|s| s.motion.at(now)))
            .collect();
        let from_enemies = |p: &Place| {
            (chased.iter())
                .map(|&e| distance(e, p.at()))
                .fold(f64::INFINITY, f64::min)
        };
        Some(
            (places.iter())
                .find(|(d, p)| *d < from_enemies(p))
                .map_or(best, |(_, p)| p.clone()),
        )
    }

    /// Smart fleeing, on the way and not fired on yet: an enemy cutting off the way to the place
    /// sends us to another near one whose way is clear, once an escape and never back to the
    /// place turned from. Fired on, it keeps to the place.
    fn reroute(&mut self, world: &World, profile: &Profile, now: Ms) {
        if self.rerouted || self.fired_on(world, profile, now) {
            return;
        }
        let (Some(place), Some(hero)) = (self.place.clone(), &world.hero) else {
            return;
        };
        let here = hero.motion.at(now);
        let threats = threats(world, profile, now);
        if place.inside(here) || threats.is_empty() {
            return;
        }
        let speed = our_speed(world);
        let now_margin = route_margin(here, place.at(), speed, &threats);
        if now_margin >= 0.0 {
            return;
        }
        let Some(other) = self.best_place(world, profile, now) else {
            return;
        };
        let clear = route_margin(here, other.at(), speed, &threats) >= 0.0;
        if other.at() != place.at() && !self.left.contains(&other.at()) && clear {
            tracing::info!(
                "safety: The way to {} runs into an enemy - fleeing to {} instead",
                place.name,
                other.name
            );
            self.left.push(place.at());
            self.rerouted = true;
            self.place = Some(other);
        }
    }

    /// In the run mode, ceasing fire (unless fleeing on sight with "stop
    /// running out of sight"), to a spot inside the place on its far side from us, 0.1 to 0.7 of
    /// its radius from the centre; again every 500 ms, or 3 s once the flight ends inside it.
    fn move_to(
        &mut self,
        world: &World,
        profile: &Profile,
        place: &Place,
        now: Ms,
        orders: &mut Orders,
    ) {
        let Some(hero) = &world.hero else { return };
        if !(self.escape == Escaping::Sight && profile.running.stop_running_out_of_sight) {
            orders.stop_firing = true;
        }
        let throttle = if place.inside(hero.motion.to) {
            DEST_INSIDE_THROTTLE
        } else {
            MOVE_THROTTLE
        };
        if !due(self.moved_at, throttle, now) {
            return;
        }
        let here = hero.motion.at(now);
        let towards_us = f64::from(here.1 - place.y).atan2(f64::from(here.0 - place.x));
        let angle = towards_us + self.rng.unit() * 0.2 - 0.1;
        let reach = -place.radius * (0.7 - 0.6 * self.rng.unit());
        orders.move_to = Some((
            place.x + (angle.cos() * reach).round() as i32,
            place.y + (angle.sin() * reach).round() as i32,
        ));
        self.moved_at = Some(now);
    }
}

/// The enemy players around, by id: of another side, or carrying the profile's Enemy tag.
/// Enemy players around: where they are and how fast they're taken to fly (at least as fast
/// as us: one standing still may well be quicker).
fn threats(world: &World, profile: &Profile, now: Ms) -> Vec<((i32, i32), f64)> {
    let ours = our_speed(world);
    (enemies(world, profile).filter_map(|id| world.ships.get(&id)))
        .map(|s| (s.motion.at(now), s.motion.speed().max(ours)))
        .collect()
}

fn our_speed(world: &World) -> f64 {
    (world.hero.as_ref())
        .map(|h| f64::from(h.speed))
        .filter(|&v| v > 0.0)
        .unwrap_or(FALLBACK_SPEED)
}

/// How many seconds the straight way from `here` to `to` keeps ahead of the enemies: at each
/// point along it, how much longer the nearest enemy needs to get that point in its range than
/// we need to get there (the worst point). Below 0 the enemy gets there first; with an enemy
/// already in range every way is, and the one away from it is still the least bad.
fn route_margin(
    here: (i32, i32),
    to: (i32, i32),
    speed: f64,
    threats: &[((i32, i32), f64)],
) -> f64 {
    let length = distance(here, to);
    let steps = (length / ROUTE_STEP).ceil().max(1.0) as usize;
    let mut worst = f64::INFINITY;
    for step in 1..=steps {
        let done = (step as f64 * ROUTE_STEP).min(length);
        let t = if length > 0.0 { done / length } else { 1.0 };
        let point = (
            here.0 + (f64::from(to.0 - here.0) * t).round() as i32,
            here.1 + (f64::from(to.1 - here.1) * t).round() as i32,
        );
        let ours = done / speed;
        for &(enemy, their_speed) in threats {
            let theirs = (distance(enemy, point) - ENEMY_RANGE).max(0.0) / their_speed;
            worst = worst.min(theirs - ours);
        }
    }
    worst
}

pub(crate) fn enemies<'a>(
    world: &'a World,
    profile: &'a Profile,
) -> impl Iterator<Item = i32> + 'a {
    let faction = world.faction();
    let tagged = move |id: i32| {
        let tag = profile.running.enemy_tag.as_ref();
        let player = u32::try_from(id)
            .ok()
            .and_then(|id| profile.players.get(&id));
        tag.zip(player).is_some_and(|(tag, p)| p.tags.contains(tag))
    };
    (world.ships.values())
        .filter(move |s| !s.npc && (s.kind(faction) == ShipKind::Enemy || tagged(s.user_id)))
        .map(|s| s.user_id)
}

#[cfg(test)]
mod sim;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use crate::game::world::Motion;
    use orbiter_protocol::*;

    /// A hero of faction 1 at 1000/1000, with `hp` of 1000 hull and a full shield; portals at
    /// 2000/1000 and 9000/1000.
    fn world(hp: i64) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            factionId: 1,
            x: 1000,
            y: 1000,
            speed: 500,
            hitPoints: hp,
            hitMax: 1000,
            shield: 100,
            shieldMax: 100,
            ..Default::default()
        });
        for (id, x) in [(1, 2000), (2, 9000)] {
            world.apply(
                &Message::JumpgateCreateCommand(JumpgateCreateCommand {
                    gateId: id,
                    x,
                    y: 1000,
                    ..Default::default()
                }),
                0,
            );
        }
        world
    }

    #[test]
    fn the_drag_spot_is_the_nearest_own_base_or_usable_portal_as_set() {
        let mut world = world(1000);
        let profile = Profile::default();
        let hq = |faction, x| crate::game::world::Station {
            kind: "company_hq_home".into(),
            available: true,
            instant_repairs: None,
            name: String::new(),
            faction,
            clan_id: 0,
            clan_friend: None,
            x,
            y: 1000,
        };
        world.stations.insert(10, hq(1, 5000));
        world.stations.insert(11, hq(2, 1500));
        let spot = |mode, from| drag_spot(&world, &profile, mode, from);
        assert_eq!(
            spot(DragSpot::Safety, (1000, 1000)),
            Some(((2000, 1000), "portal"))
        );
        assert_eq!(
            spot(DragSpot::Safety, (5500, 1000)),
            Some(((5000, 1000), "base"))
        );
        assert_eq!(
            spot(DragSpot::Base, (1000, 1000)),
            Some(((5000, 1000), "base"))
        );
        assert_eq!(
            spot(DragSpot::Portal, (5500, 1000)),
            Some(((2000, 1000), "portal"))
        );
        let mut bare = world.clone();
        bare.stations.clear();
        bare.portals.clear();
        assert_eq!(drag_spot(&bare, &profile, DragSpot::Safety, (0, 0)), None);
    }

    fn enemy(world: &mut World, id: i32, x: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                factionId: 2,
                x,
                y: 1000,
                ..Default::default()
            },
        );
    }

    /// One tick at `now`: whether the module may fly, and where the safety flies.
    fn tick(
        safety: &mut Safety,
        world: &World,
        profile: &Profile,
        now: Ms,
    ) -> (bool, Option<(i32, i32)>) {
        let mut orders = Orders::default();
        let free = safety.tick(world, profile, now, &mut orders);
        (free, orders.move_to)
    }

    fn set_hp(world: &mut World, hp: i32, now: Ms) {
        world.apply(
            &Message::AttributeHitpointUpdateCommand(AttributeHitpointUpdateCommand {
                hitpointsNow: hp,
                hitpointsMax: 1000,
            }),
            now,
        );
    }

    #[test]
    fn a_low_hull_flies_to_the_nearest_portal_waits_and_hands_back() {
        let profile = Profile::default();
        let mut safety = Safety::new(1);
        // Healthy, the module flies.
        assert_eq!(tick(&mut safety, &world(1000), &profile, 0), (true, None));

        // Below "no NPC near" (50%): off to the nearest portal, inside its circle.
        let mut world = world(450);
        let (free, to) = tick(&mut safety, &world, &profile, 100);
        assert!(!free);
        let to = to.expect("flies");
        assert!(distance(to, (2000, 1000)) < RADIUS, "{to:?}");
        assert_eq!(safety.escaping(), Escaping::Repair);

        // There, the hull no longer falling: it waits while repairing, below 95% or the shield
        // not full.
        world.hero.as_mut().unwrap().motion = Motion::still(2000, 1000);
        assert_eq!(tick(&mut safety, &world, &profile, 350), (false, None));
        assert_eq!(safety.escaping(), Escaping::Waiting);
        set_hp(&mut world, 960, 360);
        world.hero.as_mut().unwrap().shield = 50;
        assert!(!tick(&mut safety, &world, &profile, 360).0);
        // Repaired and the shield refilled: after settling 3 s, the ship is the module's again.
        world.hero.as_mut().unwrap().shield = 100;
        assert_eq!(tick(&mut safety, &world, &profile, 400), (false, None));
        assert_eq!(safety.escaping(), Escaping::None);
        assert_eq!(tick(&mut safety, &world, &profile, 3400), (true, None));

        // A later repair waits afresh: the first wait doesn't count towards its timeout.
        set_hp(&mut world, 300, 121_700);
        tick(&mut safety, &world, &profile, 121_700);
        assert_eq!(tick(&mut safety, &world, &profile, 122_000), (false, None));
        assert_eq!(safety.escaping(), Escaping::Waiting);
        set_hp(&mut world, 1000, 122_100);
        assert_eq!(tick(&mut safety, &world, &profile, 122_100), (false, None));
        assert_eq!(tick(&mut safety, &world, &profile, 125_100), (true, None));
    }

    #[test]
    fn a_repair_that_never_progresses_lets_go_though_the_module_flies_off_between_waits() {
        let profile = Profile::default();
        let mut safety = Safety::new(1);
        let mut world = world(450);
        tick(&mut safety, &world, &profile, 100);
        world.hero.as_mut().unwrap().motion = Motion::still(2000, 1000);
        assert_eq!(tick(&mut safety, &world, &profile, 350), (false, None));
        // Each time the wait times out the module flies off, and the ship is parked afresh.
        let (mut free, mut released) = (0, None);
        for now in (2350..400_350).step_by(2000) {
            if tick(&mut safety, &world, &profile, now).0 {
                free += 1;
                world.hero.as_mut().unwrap().motion = Motion::still(2000, 4000);
                if safety.escaping() == Escaping::None {
                    released = Some(now);
                    break;
                }
            } else if free > 0 {
                world.hero.as_mut().unwrap().motion = Motion::still(2000, 1000);
            }
        }
        let released = released.expect("the stalled repair let go");
        assert!((300_000..320_000).contains(&released), "{released}");
    }

    #[test]
    fn a_repair_that_never_progresses_lets_the_module_go_on() {
        let profile = Profile::default();
        let mut safety = Safety::new(1);
        let mut world = world(450);
        tick(&mut safety, &world, &profile, 100);
        world.hero.as_mut().unwrap().motion = Motion::still(2000, 1000);
        assert_eq!(tick(&mut safety, &world, &profile, 350), (false, None));
        assert_eq!(safety.escaping(), Escaping::Waiting);
        // The hull stands at 450 for 5 min, nothing firing: let go. (Every 2 min the wait times
        // out for 5 s, the module flying meanwhile.)
        let mut free = 0;
        for now in (2350..300_350).step_by(2000) {
            free += usize::from(tick(&mut safety, &world, &profile, now).0);
        }
        assert_eq!(free, 6);
        assert_eq!(tick(&mut safety, &world, &profile, 300_350), (true, None));
        assert_eq!(safety.escaping(), Escaping::None);
        // Not repaired again on that hull or a lower one for 30 min…
        assert_eq!(tick(&mut safety, &world, &profile, 301_000), (true, None));
        set_hp(&mut world, 440, 302_000);
        assert_eq!(tick(&mut safety, &world, &profile, 302_000), (true, None));
        // …but once it rises.
        set_hp(&mut world, 460, 303_000);
        assert!(!tick(&mut safety, &world, &profile, 303_000).0);
        assert_eq!(safety.escaping(), Escaping::Waiting);
    }

    #[test]
    fn a_shield_only_stall_doesnt_keep_a_low_hull_from_repairing() {
        // Repairing (as after coming back from a far side) with the hull full, the shield at 0
        // and never filling: let go after 5 min…
        let profile = Profile::default();
        let mut safety = Safety::new(1);
        let mut world = world(1000);
        world.hero.as_mut().unwrap().shield = 0;
        world.hero.as_mut().unwrap().motion = Motion::still(2000, 1000);
        safety.escape = Escaping::Repair;
        // Each return from the far side starts "finishing the repair" again.
        let mut released = false;
        for now in (100..300_350).step_by(2000) {
            if safety.escaping() == Escaping::None {
                safety.escape = Escaping::Repair;
            }
            tick(&mut safety, &world, &profile, now);
            released |= safety.stall.since > 0 && safety.escaping() == Escaping::None;
        }
        assert!(released);
        // …but a hull hit hard later is repaired, not held off for 30 min.
        set_hp(&mut world, 300, 310_000);
        assert!(!tick(&mut safety, &world, &profile, 310_000).0);
        assert_ne!(safety.escaping(), Escaping::None);
    }

    #[test]
    fn an_enemy_firing_at_us_is_fled_and_remembered() {
        let mut profile = Profile::default();
        let mut world = world(1000);
        enemy(&mut world, 9, 1500);
        let mut safety = Safety::new(1);
        // Only in sight, it isn't fled unless running by line of sight.
        assert!(tick(&mut safety, &world, &profile, 0).0);
        profile.running.run_by_line_of_sight = true;
        assert!(!tick(&mut safety, &world, &profile, 100).0);
        assert_eq!(safety.escaping(), Escaping::Sight);
        profile.running.run_by_line_of_sight = false;

        // Firing at us: fled, and still remembered after it stops.
        let mut safety = Safety::new(1);
        world.apply(
            &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                attackerId: 9,
                targetId: 7,
                ..Default::default()
            }),
            0,
        );
        assert!(!tick(&mut safety, &world, &profile, 0).0);
        assert_eq!(safety.escaping(), Escaping::Enemy);
        world.apply(
            &Message::AttackAbortLaserCommand(AttackAbortLaserCommand { uid: 9 }),
            100,
        );
        assert!(safety.has_enemy(&world, &profile, 200_000));
        assert!(!safety.has_enemy(&world, &profile, 300_001));

        // Turned off, enemies are left alone.
        profile.running.run_from_enemies = false;
        assert!(Safety::new(1).tick(&world, &profile, 0, &mut Orders::default()));
    }

    #[test]
    fn the_enemy_tier_is_only_an_attack_now_a_remembered_one_counts_for_sight() {
        let mut profile = Profile::default();
        let mut world = world(1000);
        fire(&mut world, 9, 2, 0);
        let mut safety = Safety::new(1);
        assert!(safety.under_attack(&world, &profile, 0));
        assert!(safety.has_enemy(&world, &profile, 0));
        world.apply(
            &Message::AttackAbortLaserCommand(AttackAbortLaserCommand { uid: 9 }),
            100,
        );
        assert!(!safety.under_attack(&world, &profile, 200));
        assert!(safety.has_enemy(&world, &profile, 200));
        // By line of sight alone, one firing from beyond the sight distance isn't run from.
        profile.running.run_from_enemies = false;
        profile.running.run_by_line_of_sight = true;
        let mut world = world.clone();
        world.ships.clear();
        fire(&mut world, 9, 2, 0);
        world.ships.get_mut(&9).unwrap().motion = Motion::still(6000, 1000);
        let mut safety = Safety::new(1);
        assert!(!safety.under_attack(&world, &profile, 0));
        assert!(!safety.has_enemy(&world, &profile, 0));
    }

    #[test]
    fn fleeing_on_sight_ends_30_s_after_no_enemy_is_within_1000_past_the_sight_distance() {
        let mut profile = Profile::default();
        profile.running.run_by_line_of_sight = true;
        let mut world = world(1000);
        enemy(&mut world, 9, 4500);
        let mut safety = Safety::new(1);
        assert!(!tick(&mut safety, &world, &profile, 0).0);
        assert_eq!(safety.escaping(), Escaping::Sight);
        // At 4000 + 500 from us: past the sight distance, within its margin.
        let at = |world: &mut World, x| {
            world.ships.get_mut(&9).unwrap().motion = Motion::still(x, 1000);
        };
        at(&mut world, 5500);
        tick(&mut safety, &world, &profile, 100);
        assert_eq!(safety.escaping(), Escaping::Sight);
        // Past the margin, then out of view: still fled for 30 s after it was last seen.
        at(&mut world, 6100);
        tick(&mut safety, &world, &profile, 200);
        assert_eq!(safety.escaping(), Escaping::Sight);
        world.ships.clear();
        ticks(&mut safety, &world, &profile, 1000..30_100);
        assert_eq!(safety.escaping(), Escaping::Sight);
        tick(&mut safety, &world, &profile, 30_100);
        assert_ne!(safety.escaping(), Escaping::Sight);
    }

    /// A tick every second over `times` (an escape ends on a gap of 2.5 s).
    fn ticks(safety: &mut Safety, world: &World, profile: &Profile, times: std::ops::Range<Ms>) {
        for now in times.step_by(1000) {
            tick(safety, world, profile, now);
        }
    }

    /// A headquarters at 1500/1000, the portals gone: the only safe place.
    fn base_only(world: &mut World) {
        world.portals.clear();
        world.stations.insert(
            10,
            crate::game::world::Station {
                kind: "company_hq_home".into(),
                available: true,
                instant_repairs: None,
                name: String::new(),
                faction: 1,
                clan_id: 0,
                clan_friend: None,
                x: 1500,
                y: 1000,
            },
        );
    }

    #[test]
    fn fired_on_while_parked_it_holds_where_it_parked() {
        let profile = Profile::default();
        let mut world = world(300);
        base_only(&mut world);
        // A portal a little farther, which fleeing an enemy would make the best place (a base
        // counts 1.5 times as far then).
        world.apply(
            &Message::JumpgateCreateCommand(JumpgateCreateCommand {
                gateId: 1,
                x: 1390,
                y: 1000,
                ..Default::default()
            }),
            0,
        );
        world.portals.retain(|_, p| p.x == 1390);
        world.hero.as_mut().unwrap().motion = Motion::still(1450, 1000);
        let mut safety = Safety::new(1);
        tick(&mut safety, &world, &profile, 0);
        tick(&mut safety, &world, &profile, 100);
        assert_eq!(safety.escaping(), Escaping::Waiting);
        assert_eq!(safety.place.as_ref().map(Place::at), Some((1500, 1000)));
        fire(&mut world, 9, 2, 200);
        let (free, to) = tick(&mut safety, &world, &profile, 200);
        assert!(!free);
        assert_eq!(to, None);
        assert_eq!(safety.place.as_ref().map(Place::at), Some((1500, 1000)));
    }

    #[test]
    fn the_no_npc_hull_repairs_only_out_of_a_fight_or_early_in_one() {
        let profile = Profile::default();
        // 45%: below "no NPC near" (50), above the repair hull.
        let mut world = world(450);
        fire(&mut world, 9, 0, 0);
        world.attacking = Some(9);
        let target =
            |world: &mut World, hp| world.ships.get_mut(&9).unwrap().hull = Some((hp, 1000));
        target(&mut world, 500);
        let safety = Safety::new(1);
        assert!(!safety.needs_repairing(&world, &profile));
        target(&mut world, 950);
        assert!(safety.needs_repairing(&world, &profile));
        world.attacking = None;
        assert!(safety.needs_repairing(&world, &profile));
    }

    #[test]
    fn fleeing_ceases_fire() {
        let profile = Profile::default();
        let mut safety = Safety::new(1);
        let mut orders = Orders::default();
        assert!(!safety.tick(&world(300), &profile, 0, &mut orders));
        assert!(orders.move_to.is_some() && orders.stop_firing);
    }

    /// Seen against live hunters: one dropping just out of the client's view (about 2000) was
    /// taken for gone, the module flew back, and it dived in again.
    #[test]
    fn the_enemy_out_of_view_for_30_s_it_settles_3_s_before_handing_back() {
        let mut profile = Profile::default();
        profile.running.run_by_line_of_sight = true;
        let mut world = world(1000);
        enemy(&mut world, 9, 3000);
        let mut safety = Safety::new(1);
        assert!(!tick(&mut safety, &world, &profile, 0).0);
        world.ships.clear();
        assert!(!tick(&mut safety, &world, &profile, 100).0);
        assert_eq!(safety.escaping(), Escaping::Sight);
        ticks(&mut safety, &world, &profile, 1000..30_000);
        assert!(!tick(&mut safety, &world, &profile, 29_900).0);
        assert_eq!(safety.escaping(), Escaping::Sight);
        assert!(!tick(&mut safety, &world, &profile, 30_000).0);
        assert_eq!(safety.escaping(), Escaping::None);
        ticks(&mut safety, &world, &profile, 31_000..33_000);
        assert!(!tick(&mut safety, &world, &profile, 32_900).0);
        assert!(tick(&mut safety, &world, &profile, 33_000).0);
    }

    /// Parked at a portal and only then seen, the enemy gone from view: it waits there 30 s more
    /// before handing back.
    #[test]
    fn parked_it_waits_30_s_after_the_last_enemy_seen() {
        let mut profile = Profile::default();
        profile.running.run_by_line_of_sight = true;
        let mut world = world(300);
        let mut safety = Safety::new(1);
        parked(&mut safety, &mut world, &profile, 0);
        enemy(&mut world, 9, 3500);
        assert!(!tick(&mut safety, &world, &profile, 1000).0);
        world.ships.clear();
        set_hp(&mut world, 1000, 2000);
        assert!(!tick(&mut safety, &world, &profile, 2000).0);
        assert_eq!(safety.escaping(), Escaping::Waiting);
        ticks(&mut safety, &world, &profile, 3000..31_000);
        assert!(!tick(&mut safety, &world, &profile, 30_900).0);
        assert_eq!(safety.escaping(), Escaping::Waiting);
        assert!(!tick(&mut safety, &world, &profile, 31_000).0);
        ticks(&mut safety, &world, &profile, 32_000..34_000);
        assert!(tick(&mut safety, &world, &profile, 34_000).0);
    }

    #[test]
    fn it_parks_within_0_1_to_0_7_of_the_radius_and_moves_less_once_headed_inside() {
        let profile = Profile::default();
        let mut world = world(300);
        let mut safety = Safety::new(1);
        let (_, to) = tick(&mut safety, &world, &profile, 0);
        let to = to.expect("flies");
        let off = distance(to, (2000, 1000));
        assert!((0.1 * RADIUS..=0.7 * RADIUS).contains(&off), "{off}");
        // Headed for that spot: not again for 3 s.
        world.hero.as_mut().unwrap().motion = crate::game::world::Motion {
            from: (1000, 1000),
            to,
            start: 0,
            duration: 100_000,
        };
        assert_eq!(tick(&mut safety, &world, &profile, 600).1, None);
        assert!(tick(&mut safety, &world, &profile, 2000).1.is_none());
        assert!(tick(&mut safety, &world, &profile, 3100).1.is_some());
    }

    #[test]
    fn past_run_to_furthest_portal_a_place_nearer_us_than_the_enemy() {
        // Without smart fleeing (with it, fired on, the nearest).
        let mut profile = Profile::default();
        profile.running.smart_fleeing = false;
        // The hero far from both portals, the enemy right by the nearer one.
        let mut world = world(1000);
        world.hero.as_mut().unwrap().motion = Motion::still(5000, 1000);
        enemy(&mut world, 9, 2100);
        world.apply(
            &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                attackerId: 9,
                targetId: 7,
                ..Default::default()
            }),
            0,
        );
        let mut safety = Safety::new(1);
        let to = tick(&mut safety, &world, &profile, 0).1.expect("flies");
        assert!(distance(to, (9000, 1000)) < RADIUS, "{to:?}");
    }

    #[test]
    fn the_fleets_longer_memory_doesnt_stretch_the_far_side_wait() {
        let mut profile = Profile::default();
        profile.running.remember_enemies_s = 30;
        let mut world = world(1000);
        world.map_id = Some(1);
        let mut safety = Safety::new(1);
        // Told by the fleet: remembered for 10 minutes.
        safety.remember(9, 600_000);
        let portal = Place::new(PlaceKind::Portal, 1000, 1000, RunMode::Always, "P".into());
        let mut orders = Orders::default();
        safety.jump(&world, &profile, &portal, 0, (false, false), &mut orders);
        assert!(orders.jump);
        assert_eq!(safety.far_side.map(|f| f.until), Some(30_000));
    }

    /// The hero at 5000/1000: the portal at 2000 3000 away, the one at 9000 4000 away (within
    /// 1.5 times as far); an enemy in sight at `x`, not firing.
    fn between_portals(x: i32) -> (World, Profile) {
        let mut profile = Profile::default();
        profile.running.run_by_line_of_sight = true;
        let mut world = world(1000);
        world.hero.as_mut().unwrap().motion = Motion::still(5000, 1000);
        enemy(&mut world, 9, x);
        (world, profile)
    }

    fn flies_to(safety: &mut Safety, world: &World, profile: &Profile, now: Ms) -> (i32, i32) {
        tick(safety, world, profile, now);
        safety.place.as_ref().map(Place::at).expect("a place")
    }

    #[test]
    fn smart_fleeing_passes_over_a_portal_behind_the_enemy() {
        // The enemy sits on the way to the near portal.
        let (world, mut profile) = between_portals(3800);
        assert_eq!(
            flies_to(&mut Safety::new(1), &world, &profile, 0),
            (9000, 1000)
        );
        // Turned off (and "run to furthest portal" too), the nearest one, through the enemy.
        profile.running.smart_fleeing = false;
        profile.running.run_to_furthest_portal = 0;
        assert_eq!(
            flies_to(&mut Safety::new(1), &world, &profile, 0),
            (2000, 1000)
        );
    }

    /// Seen on 3-3 at 09:43: chased under fire, it turned between two portals every second and
    /// died 107 from the near one.
    #[test]
    fn fired_on_it_goes_to_the_nearest_portal_even_past_the_enemy() {
        let (mut world, profile) = between_portals(3800);
        world.ships.get_mut(&9).unwrap().laser_target = Some(7);
        let mut safety = Safety::new(1);
        assert_eq!(flies_to(&mut safety, &world, &profile, 0), (2000, 1000));
        // Wherever the enemy goes meanwhile, no reroute.
        for (now, x) in [(1100, 4400), (2200, 3000), (3300, 4600)] {
            world.ships.get_mut(&9).unwrap().motion = Motion::still(x, 1000);
            assert_eq!(flies_to(&mut safety, &world, &profile, now), (2000, 1000));
        }
    }

    #[test]
    fn an_enemy_within_its_range_counts_as_firing() {
        // 600 off, on the way to the near portal, not firing (yet): the near portal.
        let (mut world, profile) = between_portals(4400);
        world.hero.as_mut().unwrap().motion = Motion::still(5000, 1000);
        assert_eq!(
            flies_to(&mut Safety::new(1), &world, &profile, 0),
            (2000, 1000)
        );
    }

    #[test]
    fn no_clear_way_takes_the_nearest_not_the_far_corner() {
        // Enemies on both ways: the near portal, not the one the way to keeps furthest ahead.
        let (mut world, profile) = between_portals(3800);
        enemy(&mut world, 10, 6200);
        assert_eq!(
            flies_to(&mut Safety::new(1), &world, &profile, 0),
            (2000, 1000)
        );
    }

    #[test]
    fn a_clear_way_much_longer_than_the_nearest_isnt_taken() {
        // At 3500 the near portal is 1500 away, the other 5500 (over 1.5 times): the near one
        // even with the enemy on the way.
        let (mut world, profile) = between_portals(2700);
        world.hero.as_mut().unwrap().motion = Motion::still(3500, 1000);
        assert_eq!(
            flies_to(&mut Safety::new(1), &world, &profile, 0),
            (2000, 1000)
        );
    }

    #[test]
    fn smart_fleeing_reroutes_once_and_never_back() {
        // In sight off both ways: the near portal.
        let (mut world, profile) = between_portals(5000);
        let to = |world: &mut World, x, y| {
            world.ships.get_mut(&9).unwrap().motion = Motion::still(x, y);
        };
        to(&mut world, 5000, 3000);
        let mut safety = Safety::new(1);
        assert_eq!(flies_to(&mut safety, &world, &profile, 0), (2000, 1000));
        // It cuts off the way there: off to the other, once a second has passed.
        to(&mut world, 3800, 1000);
        assert_eq!(flies_to(&mut safety, &world, &profile, 1100), (9000, 1000));
        // Then off that way and onto the other again, and back: no second reroute.
        for (now, x) in [(2200, 6200), (3300, 3800), (4400, 6200)] {
            to(&mut world, x, 1000);
            assert_eq!(flies_to(&mut safety, &world, &profile, now), (9000, 1000));
        }
    }

    #[test]
    fn a_portal_parked_at_is_jumped_through_once_fired_on() {
        let profile = Profile::default();
        let mut world = world(300);
        world.map_id = Some(900);
        let mut safety = Safety::new(1);
        parked(&mut safety, &mut world, &profile, 0);
        fire(&mut world, 9, 2, 1000);
        let mut orders = Orders::default();
        assert!(!safety.tick(&world, &profile, 1000, &mut orders));
        assert!(orders.jump);
    }

    #[test]
    fn smart_fleeing_turns_away_once_the_enemy_cuts_the_way_off() {
        let mut profile = Profile::default();
        profile.running.run_by_line_of_sight = true;
        let mut world = world(1000);
        world.hero.as_mut().unwrap().motion = Motion::still(5000, 1000);
        // In sight, well off the way to the near portal: that one it is.
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                factionId: 2,
                x: 5000,
                y: 4000,
                ..Default::default()
            },
        );
        let mut safety = Safety::new(1);
        let to = tick(&mut safety, &world, &profile, 0).1.expect("flies");
        assert!(distance(to, (2000, 1000)) < RADIUS, "{to:?}");
        // Now it sits on the way there: off to the other portal, once a second has passed.
        enemy(&mut world, 9, 3000);
        let to = tick(&mut safety, &world, &profile, 500).1;
        assert!(
            to.is_none_or(|to| distance(to, (2000, 1000)) < RADIUS),
            "{to:?}"
        );
        let to = tick(&mut safety, &world, &profile, 1100).1.expect("flies");
        assert!(distance(to, (9000, 1000)) < RADIUS, "{to:?}");
    }

    /// An NPC (or enemy, by `faction`) at 2100/1000 firing at the hero.
    fn fire(world: &mut World, id: i32, faction: i32, now: Ms) {
        world.apply(
            &Message::ShipCreateCommand(ShipCreateCommand {
                userId: id,
                factionId: faction,
                npc: faction == 0,
                x: 2100,
                y: 1000,
                ..Default::default()
            }),
            now,
        );
        world.apply(
            &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                attackerId: id,
                targetId: 7,
                ..Default::default()
            }),
            now,
        );
    }

    /// Low on hull, parked at the portal at 2000/1000 by `now`.
    fn parked(safety: &mut Safety, world: &mut World, profile: &Profile, now: Ms) {
        tick(safety, world, profile, now);
        world.hero.as_mut().unwrap().motion = Motion::still(2000, 1000);
        tick(safety, world, profile, now + 100);
        assert_eq!(safety.escaping(), Escaping::Waiting);
    }

    #[test]
    fn a_portal_of_unknown_lead_on_a_known_map_is_never_by_default() {
        // 1-1, whose portals the atlas knows: its portal to 1-2, and an event's mode portal
        // elsewhere (it opens a window, it doesn't jump).
        let mut world = world(1000);
        world.map_id = Some(1);
        world.portals.clear();
        for (id, x, y) in [(1, 18500, 11500), (2, 5000, 5000)] {
            world.apply(
                &Message::JumpgateCreateCommand(JumpgateCreateCommand {
                    gateId: id,
                    x,
                    y,
                    designId: 300,
                    ..Default::default()
                }),
                0,
            );
        }
        let runs: Vec<_> = (places(&world).into_iter())
            .filter(|p| p.portal)
            .map(|p| ((p.x, p.y), p.run))
            .collect();
        assert!(runs.contains(&((18500, 11500), RunMode::Always)));
        assert!(runs.contains(&((5000, 5000), RunMode::Never)));
        // A map the atlas doesn't know: no way to tell, so every portal may be run to.
        world.map_id = Some(900);
        assert!(
            places(&world)
                .iter()
                .all(|p| !p.portal || p.run == RunMode::Always)
        );
    }

    /// Seen against OpenOrbit: on 5-1 the ship fled under fire to the VRU gate to 5-2, which an
    /// MMO ship can't take, and was destroyed on the way.
    #[test]
    fn another_companys_own_gate_on_the_pirate_maps_is_never_by_default() {
        let mut world = world(1000);
        world.map_id = Some(91);
        world.portals.clear();
        for (id, x, y, company) in [(1, 5200, 6800, 3), (2, 5200, 20600, 1)] {
            world.apply(
                &Message::JumpgateCreateCommand(JumpgateCreateCommand {
                    gateId: id,
                    x,
                    y,
                    designId: 51,
                    decoratorAssetTypes: vec![company],
                    ..Default::default()
                }),
                0,
            );
        }
        let runs: Vec<_> = (places(&world).into_iter())
            .filter(|p| p.portal)
            .map(|p| ((p.x, p.y), p.run))
            .collect();
        assert!(runs.contains(&((5200, 20600), RunMode::Always)));
        assert!(runs.contains(&((5200, 6800), RunMode::Never)));
    }

    #[test]
    fn losing_hull_while_repairing_at_a_portal_jumps_through_and_repairs_there() {
        let profile = Profile::default();
        let mut world = world(300);
        world.map_id = Some(900);
        let mut safety = Safety::new(1);
        parked(&mut safety, &mut world, &profile, 0);
        // Repairing: the hull rises, it waits.
        set_hp(&mut world, 320, 1000);
        let mut orders = Orders::default();
        assert!(!safety.tick(&world, &profile, 1000, &mut orders));
        assert!(!orders.jump);
        // Settled in, the hull falls: through the portal.
        fire(&mut world, 9, 0, 2500);
        set_hp(&mut world, 310, 2500);
        let mut orders = Orders::default();
        assert!(!safety.tick(&world, &profile, 2500, &mut orders));
        assert!(orders.jump);

        // On the other side it stands until repaired, in the repair config…
        world.map_id = Some(901);
        world.ships.clear();
        let mut orders = Orders::default();
        assert!(!safety.tick(&world, &profile, 4000, &mut orders));
        assert_eq!(orders, Orders::default());
        assert_eq!(safety.mode(&profile), Some(profile.safety.repair_config));
        assert_eq!(safety.returning(), None);
        // …then goes back (the bot's travel takes it), in the run config.
        set_hp(&mut world, 1000, 9000);
        assert!(!safety.tick(&world, &profile, 9000, &mut Orders::default()));
        assert_eq!(safety.returning(), Some(900));
        assert_eq!(safety.mode(&profile), Some(profile.configs.run));
        // Back, repaired over there: done at once (a place there would be the portal again).
        world.map_id = Some(900);
        assert!(safety.tick(&world, &profile, 9500, &mut Orders::default()));
        assert_eq!(safety.returning(), None);
    }

    #[test]
    fn attacked_on_a_portal_it_hops_through_and_back_unless_set_never() {
        let mut world = world(1000);
        world.map_id = Some(900);
        world.hero.as_mut().unwrap().motion = Motion::still(2000, 1000);
        fire(&mut world, 9, 2, 0);
        let mut profile = Profile::default();
        let mut safety = Safety::new(1);
        let mut orders = Orders::default();
        assert!(!safety.tick(&world, &profile, 0, &mut orders));
        assert!(orders.jump);
        // Through and clear: it stays until the enemy's forgotten, not back into it…
        world.map_id = Some(901);
        world.ships.clear();
        assert!(!safety.tick(&world, &profile, 2000, &mut Orders::default()));
        assert_eq!(safety.returning(), None);
        let forgotten = secs(profile.running.remember_enemies_s) + 1000;
        assert!(!safety.tick(&world, &profile, forgotten - 2000, &mut Orders::default()));
        assert_eq!(safety.returning(), None);
        // …then back, the safety holding the ship on the way.
        assert!(!safety.tick(&world, &profile, forgotten, &mut Orders::default()));
        assert_eq!(safety.returning(), Some(900));
        // No way back known: it stays there.
        safety.stay_here("Could not route back to");
        assert_eq!(safety.returning(), None);
        assert!(safety.tick(&world, &profile, forgotten + 100, &mut Orders::default()));

        // Set to never jump there, it waits on the portal.
        world.map_id = Some(900);
        fire(&mut world, 9, 2, 3000);
        profile.safety_places.insert(
            900,
            vec![SafetyPlace {
                kind: PlaceKind::Portal,
                x: 2000,
                y: 1000,
                run_mode: RunMode::Always,
                jump_mode: JumpMode::Never,
            }],
        );
        let mut safety = Safety::new(1);
        let mut orders = Orders::default();
        assert!(!safety.tick(&world, &profile, 3000, &mut orders));
        assert!(!orders.jump);
    }

    #[test]
    fn always_other_side_without_a_repair_waits_for_hull_and_shield_then_goes_back() {
        let mut world = world(1000);
        world.map_id = Some(900);
        world.hero.as_mut().unwrap().motion = Motion::still(2000, 1000);
        fire(&mut world, 9, 2, 0);
        let mut profile = Profile::default();
        // The enemy forgotten at once: the place's mode alone.
        profile.running.remember_enemies_s = 0;
        profile.safety.repair_config.config = 2;
        profile.safety_places.insert(
            900,
            vec![SafetyPlace {
                kind: PlaceKind::Portal,
                x: 2000,
                y: 1000,
                run_mode: RunMode::Always,
                jump_mode: JumpMode::AlwaysOtherSide,
            }],
        );
        let mut safety = Safety::new(1);
        let mut orders = Orders::default();
        assert!(!safety.tick(&world, &profile, 0, &mut orders));
        assert!(orders.jump);
        // Over there, the shield down: it stands, not in the repair config.
        world.map_id = Some(901);
        world.ships.clear();
        world.hero.as_mut().unwrap().shield = 10;
        assert!(!safety.tick(&world, &profile, 2000, &mut Orders::default()));
        assert_eq!(safety.returning(), None);
        assert_eq!(safety.mode(&profile), Some(profile.configs.run));
        // Hit there: straight back.
        set_hp(&mut world, 900, 3000);
        assert!(!safety.tick(&world, &profile, 3000, &mut Orders::default()));
        assert_eq!(safety.returning(), Some(900));
    }

    #[test]
    fn back_from_a_repair_on_the_far_side_it_isnt_sent_over_again() {
        // Low hull, the place a portal to repair on its far side.
        let mut world = world(300);
        world.map_id = Some(900);
        world.hero.as_mut().unwrap().motion = Motion::still(2000, 1000);
        let mut profile = Profile::default();
        profile.safety_places.insert(
            900,
            vec![SafetyPlace {
                kind: PlaceKind::Portal,
                x: 2000,
                y: 1000,
                run_mode: RunMode::Always,
                jump_mode: JumpMode::AlwaysOtherSide,
            }],
        );
        let mut safety = Safety::new(1);
        let mut orders = Orders::default();
        safety.tick(&world, &profile, 0, &mut orders);
        assert!(orders.jump);
        // Repaired over there: back.
        world.map_id = Some(901);
        set_hp(&mut world, 1000, 1000);
        safety.tick(&world, &profile, 2000, &mut Orders::default());
        assert_eq!(safety.returning(), Some(900));
        // Back, already up: done, not through the portal again.
        world.map_id = Some(900);
        let mut orders = Orders::default();
        assert!(safety.tick(&world, &profile, 3000, &mut orders));
        assert!(!orders.jump);
        assert_eq!(safety.escaping(), Escaping::None);
    }

    #[test]
    fn a_captcha_leaves_a_trip_through_a_portal_alone() {
        let mut world = world(1000);
        world.map_id = Some(900);
        world.hero.as_mut().unwrap().motion = Motion::still(2000, 1000);
        fire(&mut world, 9, 2, 0);
        let mut profile = Profile::default();
        profile.running.remember_enemies_s = 0;
        let mut safety = Safety::new(1);
        safety.tick(&world, &profile, 0, &mut Orders::default());
        world.map_id = Some(901);
        world.ships.clear();
        safety.tick(&world, &profile, 2000, &mut Orders::default());
        safety.yield_to_captcha(&world);
        assert_eq!(safety.returning(), Some(900));
        // On this side of the portal, it lets go.
        let mut world = world.clone();
        world.map_id = Some(900);
        let mut safety = Safety::new(1);
        let mut low = world.clone();
        set_hp(&mut low, 300, 0);
        safety.tick(&low, &profile, 0, &mut Orders::default());
        safety.yield_to_captcha(&low);
        assert_eq!(safety.escaping(), Escaping::None);
    }

    #[test]
    fn selling_ores_the_hull_isnt_repaired() {
        let profile = Profile::default();
        let world = world(300);
        let mut safety = Safety::new(1);
        safety.skip_hp_repair(0);
        assert!(tick(&mut safety, &world, &profile, 0).0);
        assert!(tick(&mut safety, &world, &profile, 1999).0);
        // Not asked again, it lapses after 2 s.
        assert!(!tick(&mut safety, &world, &profile, 2000).0);
        assert_eq!(safety.escaping(), Escaping::Repair);
    }

    #[test]
    fn repairing_is_parked_at_a_place_below_the_repair_hull() {
        let profile = Profile::default();
        let mut world = world(300);
        let mut safety = Safety::new(1);
        tick(&mut safety, &world, &profile, 0);
        assert!(!safety.repairing(&world, &profile));
        world.hero.as_mut().unwrap().motion = Motion::still(2000, 1000);
        tick(&mut safety, &world, &profile, 100);
        assert!(safety.repairing(&world, &profile));
    }

    #[test]
    fn a_portal_in_an_avoided_zone_isnt_fled_to() {
        let mut profile = Profile::default();
        let mut world = world(300);
        world.map_id = Some(900);
        let mut avoided = crate::api::ZoneGrid::new(10);
        avoided.paint((0, 0), (0, 0), true);
        profile.avoided.insert(900, avoided);
        let mut safety = Safety::new(1);
        let to = tick(&mut safety, &world, &profile, 0).1.expect("flies");
        assert!(distance(to, (9000, 1000)) < RADIUS, "{to:?}");
    }

    #[test]
    fn only_npcs_firing_where_it_cant_jump_the_module_fights_back() {
        let mut profile = Profile::default();
        let mut world = world(300);
        // No portal, an own battle station set to repair at (by default it's not used).
        world.portals.clear();
        world.map_id = Some(1);
        profile.safety_places.insert(
            1,
            vec![SafetyPlace {
                kind: PlaceKind::Cbs,
                x: 2030,
                y: 990,
                run_mode: RunMode::Always,
                jump_mode: JumpMode::Never,
            }],
        );
        world.apply(
            &Message::AssetCreateCommand(AssetCreateCommand {
                assetId: 3,
                r#type: Some(Box::new(AssetTypeModule {
                    typeValue: AssetType::BATTLESTATION,
                })),
                factionId: 1,
                posX: 2000,
                posY: 1000,
                ..Default::default()
            }),
            0,
        );
        let mut safety = Safety::new(1);
        parked(&mut safety, &mut world, &profile, 0);
        fire(&mut world, 9, 0, 1000);
        set_hp(&mut world, 250, 8000);
        // Losing more than it had after 7.5 s, to NPCs alone: the module has the ship.
        assert!(safety.tick(&world, &profile, 8000, &mut Orders::default()));
        assert_eq!(safety.escaping(), Escaping::None);
        assert!(safety.tick(&world, &profile, 9000, &mut Orders::default()));
        // Ten seconds without losing hull: repairing again.
        let mut orders = Orders::default();
        assert!(!safety.tick(&world, &profile, 18_001, &mut orders));
        assert_eq!(safety.escaping(), Escaping::Waiting);
    }

    #[test]
    fn repairing_both_configs_refills_the_other_shield_then_comes_back() {
        let mut profile = Profile::default();
        profile.safety.repair_both_configs = true;
        let mut world = world(300);
        let config = |world: &mut World, n: u8, now: Ms| {
            world.apply(
                &Message::LegacyModule(LegacyModule {
                    message: format!("0|A|CC|{n}"),
                }),
                now,
            );
        };
        config(&mut world, 1, 0);
        let mut safety = Safety::new(1);
        parked(&mut safety, &mut world, &profile, 0);
        // Repaired on config 1: now config 2's shield.
        set_hp(&mut world, 1000, 1000);
        assert!(!safety.tick(&world, &profile, 1000, &mut Orders::default()));
        assert_eq!(safety.mode(&profile).map(|m| m.config), Some(2));
        config(&mut world, 2, 2000);
        world.hero.as_mut().unwrap().shield = 40;
        assert!(!safety.tick(&world, &profile, 2000, &mut Orders::default()));
        // Full there: back to config 1, then done.
        world.hero.as_mut().unwrap().shield = 100;
        assert!(!safety.tick(&world, &profile, 3000, &mut Orders::default()));
        assert_eq!(safety.mode(&profile).map(|m| m.config), Some(1));
        config(&mut world, 1, 4000);
        assert!(!safety.tick(&world, &profile, 4000, &mut Orders::default()));
        assert_eq!(safety.escaping(), Escaping::None);
        assert!(safety.tick(&world, &profile, 7000, &mut Orders::default()));
    }

    #[test]
    fn waited_out_the_module_has_the_ship_a_few_seconds() {
        let profile = Profile::default();
        let mut world = world(300);
        let mut safety = Safety::new(1);
        parked(&mut safety, &mut world, &profile, 0);
        // The wait counts from the first tick it's seen.
        for now in (2000..=122_000).step_by(2000) {
            assert!(!tick(&mut safety, &world, &profile, now).0);
        }
        // Waiting over 2 min: the module flies, until 125 s…
        assert!(tick(&mut safety, &world, &profile, 122_100).0);
        assert!(tick(&mut safety, &world, &profile, 124_000).0);
        assert!(tick(&mut safety, &world, &profile, 126_000).0);
        // …then the wait starts afresh, holding the ship.
        assert!(tick(&mut safety, &world, &profile, 127_100).0);
        assert!(!tick(&mut safety, &world, &profile, 127_200).0);
        assert_eq!(safety.escaping(), Escaping::Waiting);
    }

    #[test]
    fn a_portal_that_wont_jump_is_given_up_for_another_place() {
        let profile = Profile::default();
        let mut world = world(300);
        world.map_id = Some(900);
        let mut safety = Safety::new(1);
        parked(&mut safety, &mut world, &profile, 0);
        // Losing hull there: it asks to jump, and the jump never takes.
        set_hp(&mut world, 250, 3000);
        let mut orders = Orders::default();
        assert!(!safety.tick(&world, &profile, 3000, &mut orders));
        assert!(orders.jump);
        for now in (6000..=23_000).step_by(1000) {
            assert!(!tick(&mut safety, &world, &profile, now).0);
        }
        // 20 s on: given up, back to a repair, and off to the other portal.
        assert!(!tick(&mut safety, &world, &profile, 23_100).0);
        assert_eq!(safety.escaping(), Escaping::Repair);
        let (free, to) = tick(&mut safety, &world, &profile, 23_200);
        assert!(!free);
        assert!(distance(to.expect("flies"), (9000, 1000)) < RADIUS);
    }

    #[test]
    fn a_player_with_the_enemy_tag_is_fled_whatever_its_side() {
        let mut profile = Profile::default();
        let mut world = world(1000);
        // One of our own faction fires at us.
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                factionId: 1,
                x: 1500,
                y: 1000,
                ..Default::default()
            },
        );
        world.apply(
            &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                attackerId: 9,
                targetId: 7,
                ..Default::default()
            }),
            0,
        );
        assert!(Safety::new(1).tick(&world, &profile, 0, &mut Orders::default()));
        // Tagged an enemy: fled.
        profile.running.enemy_tag = Some("Enemy".into());
        profile.players.insert(
            9,
            crate::api::PlayerInfo {
                tags: vec!["Enemy".into()],
                ..Default::default()
            },
        );
        let mut safety = Safety::new(1);
        assert!(!safety.tick(&world, &profile, 0, &mut Orders::default()));
        assert_eq!(safety.escaping(), Escaping::Enemy);
    }

    #[test]
    fn without_a_safe_place_it_lets_go() {
        let profile = Profile::default();
        let mut world = world(300);
        world.portals.clear();
        let mut safety = Safety::new(1);
        assert!(tick(&mut safety, &world, &profile, 0).0);
        assert_eq!(safety.escaping(), Escaping::None);
    }

    #[test]
    fn escape_portals_on_5_1_are_only_the_companys_own() {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 91,
            factionId: 1,
            x: 20000,
            y: 13500,
            ..Default::default()
        });
        for (id, x, y, company) in [(1, 5200, 6800, 3), (2, 2900, 13500, 2), (3, 5200, 20600, 1)] {
            world.apply(
                &Message::JumpgateCreateCommand(JumpgateCreateCommand {
                    gateId: id,
                    designId: 51,
                    x,
                    y,
                    decoratorAssetTypes: vec![company],
                    ..Default::default()
                }),
                0,
            );
        }
        assert_eq!(escape_portals(&world), vec![(5200, 20600)]);
    }
}
