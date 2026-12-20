//! The Galaxy Gate's combat tuning, on the gate engine's fight: the DarkBot-style circling, leaning
//! toward the top-left drag's home ring and away from the walls; the back-off from a herd; the
//! stand for the corner cleanup; and the repair flee, straight or through the fewest NPC ranges.
//! Pure.

use std::f64::consts::{FRAC_PI_4, PI, TAU};

use crate::api::GalaxyGateSettings;
use crate::game::geometry::{P, dist};
use crate::game::rng::Rng;
use crate::game::world::Ms;

/// What the fight is tuned with: the corner rule and its attack radius, the walls, the herd
/// back-off, the top-left drag (with its home ring) and the straight repair flee.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GateTuning {
    pub corner: bool,
    pub corner_radius: f64,
    pub walls: bool,
    pub herd: bool,
    pub drag: bool,
    pub straight_flee: bool,
}

impl GateTuning {
    pub fn galaxy_gate(s: &GalaxyGateSettings) -> Self {
        Self {
            corner: s.cornered_last,
            corner_radius: f64::from(s.corner_radius),
            walls: s.avoid_walls,
            herd: s.herd_retreat,
            drag: s.drag_top_left,
            straight_flee: s.repair_straight_flee,
        }
    }
}

/// The corner rule: a wounded NPC this near its flee corner is cornered, and back in play this far;
/// runners are left while another fights this near, except out-rangers (weapon range past this),
/// finished first this near.
pub const CORNER_DROP: f64 = 3000.0;
pub const CORNER_RELEASE: f64 = 3500.0;
pub const LEAVE_FLEEING_RANGE: f64 = 1500.0;
pub const OUTRANGER_REACH: f64 = 650.0;
pub const OUTRANGER_CHASE: f64 = 1500.0;
/// NEAREST's switch bias; the locked target this near is kept while no NPC of another kind has the
/// ship in range.
pub const TARGET_BIAS: f64 = 40.0;
pub const KEEP_CLOSE: f64 = 650.0;
pub const KEEP_CLOSE_BIAS: f64 = 100_000.0;
/// A target down to this share of its hull, this near, is kept whoever's nearer.
pub const COMMITTED_HULL: f64 = 0.6;
pub const COMMITTED_RANGE: f64 = 1000.0;
/// Walls count this near.
const WALL_RANGE: f64 = 1500.0;
/// The herd back-off: from this many, at this multiple of the herd's speed, the target kept
/// this near; moved this often; turned toward the drag point by at most this.
const HERD_TRIGGER: usize = 1;
const HERD_PACE: f64 = 1.6;
const HERD_MAX_DISTANCE: f64 = 600.0;
const HERD_CADENCE: Ms = 200;
const DRAG_TURN_DEG: f64 = 20.0;
/// The home ring: round a point a quarter across and a third down, this wide, this strong.
const RING_ANCHOR: P = (0.25, 0.33);
const RING_RADIUS: f64 = 2000.0;
const RING_WEIGHT: f64 = 0.25;
/// The drag point is let go this near (a share of the map's diagonal), taken again this far.
const DRAG_ARRIVE: f64 = 0.05;
const DRAG_LEAVE: f64 = 0.1;
/// A wounded NPC: under a quarter of its hull.
const LOW_HULL: f64 = 0.25;
/// Chased: an NPC this much past its reach, at this share of the hero's speed or more, can't be
/// run from (the repair flee also takes the slower repair config, and nothing repairs while hit).
const OUTPACED_MARGIN: f64 = 300.0;
const OUTPACED_SHARE: f64 = 0.75;

/// Whether running is pointless: one of `npcs` (place, reach, speed) near the hero is about as fast.
/// A Protegit swarm in Kappa or Gamma, say (360 to 410 against the hero's 469): backing off only
/// stops the shooting.
pub fn outpaced(hero: P, hero_speed: f64, npcs: &[(P, f64, f64)]) -> bool {
    hero_speed > 0.0
        && (npcs.iter()).any(|&(p, reach, speed)| {
            speed >= hero_speed * OUTPACED_SHARE && dist(p, hero) <= reach + OUTPACED_MARGIN
        })
}

/// The repair flee: away to this far from the nearest NPC, again once it's nearer than this.
pub const REPAIR_FLEE: f64 = 2500.0;
const REPAIR_REFLEE: f64 = 2000.0;

fn dir(a: f64) -> P {
    (a.cos(), a.sin())
}

fn ahead(from: P, a: f64, d: f64) -> P {
    (from.0 + d * a.cos(), from.1 + d * a.sin())
}

/// How near the nearest map edge.
pub fn edge_distance(p: P, (w, h): P) -> f64 {
    p.0.min(w - p.0).min(p.1.min(h - p.1))
}

/// The nearer of the top-left and bottom-right corners.
pub fn flee_corner_distance(p: P, (w, h): P) -> f64 {
    p.0.hypot(p.1).min((w - p.0).hypot(h - p.1))
}

/// The smallest angle between two headings.
fn angle_diff(a: f64, b: f64) -> f64 {
    (a - b).rem_euclid(TAU).min((b - a).rem_euclid(TAU))
}

/// `a` turned toward `b` by at most `max`.
fn turn_toward(a: f64, b: f64, max: f64) -> f64 {
    a + remainder(b - a).clamp(-max, max)
}

/// `a` modulo 2π, in −π…π.
fn remainder(a: f64) -> f64 {
    a - TAU * (a / TAU).round()
}

/// On the top-left half of the map.
fn top_left_side(p: P, (w, h): P) -> bool {
    (p.0 - w / 2.0) * w + (p.1 - h / 2.0) * h < 0.0
}

/// The home ring's centre.
pub fn anchor((w, h): P) -> P {
    (w * RING_ANCHOR.0, h * RING_ANCHOR.1)
}

fn off_ring(p: P, anchor: P) -> f64 {
    (RING_RADIUS - dist(p, anchor)).abs()
}

/// How far from the walls counts against a point.
fn edge_penalty(p: P, size: P, range: f64) -> f64 {
    if range <= 0.0 {
        return 0.0;
    }
    let e = edge_distance(p, size);
    if e >= range {
        0.0
    } else if e >= 0.0 {
        range - e
    } else {
        range + e.abs()
    }
}

/// The DarkBot-style radius: tightened on a wounded follower, at most 560 while it gets away
/// unshot, at most 600 on one still or wounded.
#[allow(clippy::too_many_arguments)]
pub fn modify_radius(
    radius: f64,
    hull: f64,
    aggressive_follow: bool,
    attacking: bool,
    moving: bool,
    heading: Option<f64>,
    angle: f64,
    follow_factor: f64,
) -> f64 {
    let mut r = radius;
    if hull < LOW_HULL && aggressive_follow {
        r *= follow_factor;
    }
    if !attacking && moving && heading.is_some_and(|h| angle_diff(h, angle) > 1.6) {
        r = r.min(560.0);
    }
    if !moving || hull < LOW_HULL {
        r = r.min(600.0);
    }
    r
}

/// An NPC as the mover sees it: its radius, weapon reach and speed.
#[derive(Clone, Debug)]
pub struct MoveNpc {
    pub id: i32,
    pub at: P,
    pub radius: f64,
    pub reach: f64,
    pub speed: f64,
    pub passive: bool,
}

/// The target: where it is and will be (250 ms on), its hull share, speed and heading.
#[derive(Clone, Debug)]
pub struct MoveTarget {
    pub id: i32,
    pub at: P,
    pub ahead: P,
    pub hull: f64,
    pub speed: f64,
    pub moving: bool,
    pub heading: Option<f64>,
    pub aggressive_follow: bool,
    pub no_circle: bool,
    /// Its table radius (600 without).
    pub radius: f64,
}

/// The rest a step needs: the hero, the map, the move under way, whether the target's being
/// shot, when the lasers were last refused as out of range, the corner cleanup.
pub struct MoveTick<'a> {
    pub hero: P,
    pub hero_speed: f64,
    pub size: P,
    pub dest: Option<P>,
    pub attacking: bool,
    pub refused_at: Option<Ms>,
    pub follow_factor: f64,
    pub max_iterations: i32,
    pub now: Ms,
    /// Cleaning up the corners, and where the cornered NPCs are.
    pub corner_attack: bool,
    pub cornered: &'a [P],
    pub can_move: &'a dyn Fn(P) -> bool,
}

/// A threat to the repair flee: where, its reach and weight.
#[derive(Clone, Copy, Debug)]
pub struct Threat {
    pub at: P,
    pub reach: f64,
    pub threat: f64,
}

/// The mover's state across ticks.
pub struct GateMover {
    backwards: bool,
    drag_on: bool,
    herd: Herd,
    park: Park,
    flee: StraightFlee,
    fleeing: bool,
    rng: Rng,
}

impl GateMover {
    pub fn new(seed: u64) -> Self {
        Self {
            backwards: false,
            drag_on: true,
            herd: Herd::default(),
            park: Park::default(),
            flee: StraightFlee::default(),
            fleeing: false,
            rng: Rng::new(seed),
        }
    }

    /// Whether it's backing off from a herd.
    pub fn retreating(&self) -> bool {
        self.herd.retreating
    }

    /// Where to fly this tick round the target; none: stay.
    pub fn step(
        &mut self,
        t: &MoveTick,
        target: &MoveTarget,
        npcs: &[MoveNpc],
        tuning: &GateTuning,
    ) -> Option<P> {
        let table = if t.corner_attack && tuning.corner {
            tuning.corner_radius
        } else {
            target.radius
        };
        let angle = (t.hero.1 - target.at.1).atan2(t.hero.0 - target.at.0);
        let radius = modify_radius(
            table,
            target.hull,
            target.aggressive_follow,
            t.attacking,
            target.moving,
            target.heading,
            angle,
            t.follow_factor,
        );
        if t.corner_attack {
            self.herd.reset();
            return Some(self.park.step(
                target.id,
                target.at,
                t.hero,
                t.cornered,
                t.size,
                radius,
                t.refused_at,
                t.now,
            ));
        }
        self.park.reset();
        let others: Vec<(P, f64)> = (npcs.iter())
            .filter(|n| n.id != target.id)
            .map(|n| (n.at, n.radius.max(n.reach)))
            .collect();
        let drag = if tuning.drag {
            self.drag_point(t.hero, t.size)
        } else {
            None
        };
        let ring = (tuning.drag && target.hull > LOW_HULL).then(|| anchor(t.size));
        let walls = if tuning.walls { WALL_RANGE } else { 0.0 };
        let dest = self.circle(t, target, radius, &others, walls, ring);
        if !tuning.herd {
            self.herd.reset();
            return dest;
        }
        let herd: Vec<(P, f64, f64)> = (npcs.iter())
            .filter(|n| n.id != target.id && !n.passive)
            .map(|n| (n.at, n.reach, n.speed))
            .collect();
        let back = self.herd.step(target.id, target.at, t, radius, &herd, drag);
        back.or(dest)
    }

    /// The top-left third while the hero's away from it.
    fn drag_point(&mut self, hero: P, size: P) -> Option<P> {
        let point = (size.0 / 3.0, size.1 / 3.0);
        let away = dist(hero, point);
        let diagonal = size.0.hypot(size.1);
        if away < diagonal * DRAG_ARRIVE {
            self.drag_on = false;
        } else if away > diagonal * DRAG_LEAVE {
            self.drag_on = true;
        }
        self.drag_on.then_some(point)
    }

    /// Round the target at its radius, the side chosen by the NPCs' ranges, the walls and the home
    /// ring.
    fn circle(
        &mut self,
        t: &MoveTick,
        target: &MoveTarget,
        radius: f64,
        others: &[(P, f64)],
        walls: f64,
        ring: Option<P>,
    ) -> Option<P> {
        let pred = target.ahead;
        let angle = (t.hero.1 - pred.1).atan2(t.hero.0 - pred.0);
        let mut radius = radius;
        let (distance, delta);
        if target.no_circle && radius <= 750.0 {
            let min = (radius - 200.0).min(radius * 0.5).max(0.0);
            if let Some(d) = t.dest {
                let off = dist(d, pred);
                if off <= radius && off >= min {
                    return None;
                }
            }
            distance = min + self.rng.unit() * (radius - min - 10.0);
            delta = self.rng.unit() * 0.1 - 0.05;
        } else {
            let half = radius / 2.0;
            radius += f64::from((radius - dist(t.hero, target.at)).clamp(-half, half) as i32);
            distance = radius;
            let on = ahead(pred, angle, radius);
            let reach = t.hero_speed * 0.625 + target.speed.max(200.0) * 0.625 - dist(t.hero, on);
            delta = reach.max(0.0) / radius;
        }
        let a = self.side(t, pred, angle, delta, distance, others, walls, ring);
        Some(self.reachable(pred, a, distance, t.can_move))
    }

    /// Which way round: the side with fewer NPC ranges and walls, leaning to the ring.
    #[allow(clippy::too_many_arguments)]
    fn side(
        &mut self,
        t: &MoveTick,
        pred: P,
        angle: f64,
        delta: f64,
        distance: f64,
        others: &[(P, f64)],
        walls: f64,
        ring: Option<P>,
    ) -> f64 {
        let max = if t.max_iterations > 0 {
            t.max_iterations
        } else {
            5
        };
        let score = |p: P| {
            let base = if (t.can_move)(p) { 0.0 } else { -1000.0 };
            let ranges: f64 = (others.iter())
                .map(|&(at, r)| (r - dist(at, p)).max(0.0))
                .sum();
            base - ranges - edge_penalty(p, t.size, walls)
        };
        let (mut fwd, mut back, mut lean) = (0.0, 0.0, 0.0);
        let mut differ;
        let mut i = 1;
        let broke = loop {
            let f = ahead(pred, angle + delta * f64::from(i), distance);
            let b = ahead(pred, angle - delta * f64::from(i), distance);
            fwd += score(f);
            back += score(b);
            if let Some(anchor) = ring {
                lean += RING_WEIGHT * (off_ring(b, anchor) - off_ring(f, anchor));
            }
            differ = (fwd < 0.0) != (back < 0.0);
            if differ || (fwd + lean - back).abs() > 300.0 {
                break true;
            }
            i += 1;
            if i > max {
                break false;
            }
        };
        if broke {
            self.backwards = if differ {
                back > fwd
            } else {
                back > fwd + lean
            };
        }
        angle + if self.backwards { -delta } else { delta }
    }

    /// The point, moved on round until the hero can fly there.
    fn reachable(&self, pred: P, angle: f64, distance: f64, can_move: &dyn Fn(P) -> bool) -> P {
        let (mut a, mut d) = (angle, distance);
        let mut p = ahead(pred, a, d);
        while !can_move(p) && d < 10_000.0 {
            a += if self.backwards { -0.3 } else { 0.3 };
            d += 2.0;
            p = ahead(pred, a, d);
        }
        if d >= 10_000.0 {
            p = ahead(pred, a, 500.0);
        }
        p
    }

    /// Where to fly while repairing, `start` its first tick: away from the NPCs past 2500, again
    /// once one is nearer than 2000; straight, else through the fewest ranges. None: stay, unless
    /// over 5000 from the nearest, then back to 2500 off `target`.
    #[allow(clippy::too_many_arguments)]
    pub fn repair(
        &mut self,
        start: bool,
        hero: P,
        (nearest, target): (Option<P>, Option<P>),
        threats: &[Threat],
        size: P,
        straight: bool,
        now: Ms,
    ) -> Option<P> {
        let away = nearest.map_or(f64::INFINITY, |n| dist(hero, n));
        if start {
            self.fleeing = true;
            self.flee.reset();
        }
        if self.fleeing && away > REPAIR_FLEE {
            self.fleeing = false;
        } else if !self.fleeing && away < REPAIR_REFLEE {
            self.fleeing = true;
        }
        if !self.fleeing {
            self.flee.reset();
            // Held, but over twice that from the nearest: back towards the target, to 2500 off
            // it (`j(target, REPAIR_ORBIT_RADIUS)`).
            let t = target.filter(|_| away > 2.0 * REPAIR_FLEE)?;
            let off = dist(hero, t).max(1.0);
            let to = (
                t.0 + (hero.0 - t.0) / off * REPAIR_FLEE,
                t.1 + (hero.1 - t.1) / off * REPAIR_FLEE,
            );
            return Some((to.0.clamp(0.0, size.0), to.1.clamp(0.0, size.1)));
        }
        if straight && !threats.is_empty() {
            return Some(self.flee.step(hero, threats, size, anchor(size), now));
        }
        if !threats.is_empty() {
            let heading = safe_heading(hero, threats, size);
            return Some(clamp_in(ahead(hero, heading, 1200.0), size));
        }
        let n = nearest?;
        let off = dist(hero, n).max(1.0);
        let to = (
            n.0 + (hero.0 - n.0) / off * REPAIR_FLEE,
            n.1 + (hero.1 - n.1) / off * REPAIR_FLEE,
        );
        Some((to.0.clamp(0.0, size.0), to.1.clamp(0.0, size.1)))
    }

    pub fn reset(&mut self) {
        self.drag_on = true;
        self.herd.reset();
        self.park.reset();
        self.flee.reset();
        self.fleeing = false;
    }
}

/// 300 in from the edges.
fn clamp_in(p: P, size: P) -> P {
    (
        p.0.clamp(300.0, (size.0 - 300.0).max(300.0)),
        p.1.clamp(300.0, (size.1 - 300.0).max(300.0)),
    )
}

/// The back-off from a herd.
#[derive(Default)]
struct Herd {
    retreating: bool,
    unit: P,
    target: i32,
    speed: f64,
    centre: P,
    sliding: bool,
}

impl Herd {
    fn reset(&mut self) {
        self.retreating = false;
        self.sliding = false;
    }

    /// `herd`: the other NPCs' place, reach and speed.
    fn step(
        &mut self,
        target: i32,
        at: P,
        t: &MoveTick,
        radius: f64,
        herd: &[(P, f64, f64)],
        drag: Option<P>,
    ) -> Option<P> {
        let hero = t.hero;
        let (mut count, mut near) = (0usize, 0usize);
        let (mut sx, mut sy, mut ss) = (0.0, 0.0, 0.0);
        for &(p, reach, speed) in herd {
            let d = dist(p, hero);
            if d <= reach {
                count += 1;
                sx += p.0;
                sy += p.1;
                ss += speed;
            }
            if d <= reach + 150.0 {
                near += 1;
            }
        }
        // Nothing to gain backing off from what's faster: it only stops the shooting.
        let chased = outpaced(hero, t.hero_speed, herd);
        if self.retreating {
            let wall = edge_distance(ahead_unit(hero, self.unit, 600.0), t.size) < 300.0;
            if near == 0 || target != self.target || wall || chased {
                self.retreating = false;
            }
            if !self.retreating {
                self.sliding = false;
            }
        } else if count >= HERD_TRIGGER && !chased {
            let n = count as f64;
            let (mut ax, mut ay) = (hero.0 - sx / n, hero.1 - sy / n);
            if ax.hypot(ay) < 1.0 {
                (ax, ay) = (hero.0 - at.0, hero.1 - at.1);
                let l = ax.hypot(ay).max(1e-6);
                (ax, ay) = (ax / l, ay / l);
            }
            let mut heading = ay.atan2(ax);
            if let Some(d) = drag
                && dist(d, hero) >= 1.0
            {
                let toward = (d.1 - hero.1).atan2(d.0 - hero.0);
                heading = turn_toward(heading, toward, DRAG_TURN_DEG.to_radians());
            }
            if let Some(unit) = deflect(heading, hero, t.size) {
                self.retreating = true;
                self.sliding = false;
                self.unit = unit;
                self.target = target;
            }
        }
        if !self.retreating {
            return None;
        }
        if count > 0 {
            let n = count as f64;
            self.speed = ss / n;
            self.centre = (sx / n, sy / n);
        }
        let mut speed = HERD_PACE * self.speed;
        if t.hero_speed > 0.0 {
            speed = speed.min(t.hero_speed);
        }
        let step = speed * HERD_CADENCE as f64 / 1000.0;
        let mut p = ahead_unit(hero, self.unit, step);
        let max = radius.min(HERD_MAX_DISTANCE);
        let d = dist(p, at);
        if d > max {
            p = (at.0 + (p.0 - at.0) * max / d, at.1 + (p.1 - at.1) * max / d);
            if self.sliding || dist(p, hero) < step / 2.0 {
                self.sliding = true;
                let a0 = (hero.1 - at.1).atan2(hero.0 - at.0);
                let mut ah = (at.1 - self.centre.1).atan2(at.0 - self.centre.0);
                if dist(at, self.centre) < 1.0 {
                    ah = (p.1 - at.1).atan2(p.0 - at.0);
                }
                let turn = step / max;
                let a = a0 + remainder(ah - a0).clamp(-turn, turn);
                p = ahead(at, a, max);
            }
        }
        Some(p)
    }
}

fn ahead_unit(from: P, unit: P, d: f64) -> P {
    (from.0 + unit.0 * d, from.1 + unit.1 * d)
}

/// The heading, or the nearest within 90° (15° steps) that leaves room ahead.
fn deflect(heading: f64, hero: P, size: P) -> Option<P> {
    let step = 15f64.to_radians();
    for k in 0..=6 {
        for side in [1.0, -1.0] {
            let u = dir(heading + side * f64::from(k) * step);
            if edge_distance(ahead_unit(hero, u, 1500.0), size) >= 800.0 {
                return Some(u);
            }
            if k == 0 {
                break;
            }
        }
    }
    None
}

/// The stand for the corner cleanup: a point at the radius from the target, on the map's side of
/// it, covering the most cornered NPCs; picked again, a little nearer, when standing on it leaves
/// the target out of range.
#[derive(Default)]
struct Park {
    point: Option<(i32, P)>,
    out_since: Option<Ms>,
    on_since: Option<Ms>,
    inset: f64,
    refused_tries: u32,
}

impl Park {
    fn reset(&mut self) {
        *self = Self::default();
    }

    #[allow(clippy::too_many_arguments)]
    fn step(
        &mut self,
        target: i32,
        at: P,
        hero: P,
        cornered: &[P],
        size: P,
        radius: f64,
        refused_at: Option<Ms>,
        now: Ms,
    ) -> P {
        let hero_off = dist(hero, at);
        let mut last = None;
        if let Some((id, p)) = self.point {
            last = Some(p);
            let off = dist(at, p);
            let mut keep = if id == target {
                off <= radius + 25.0
            } else {
                off <= radius
            };
            if keep && id == target {
                let on = dist(hero, p) <= 15.0;
                if !on {
                    self.on_since = None;
                } else if self.on_since.is_none() {
                    self.on_since = Some(now);
                }
                let out = hero_off > radius + 0.5;
                let refused = on
                    && self.refused_tries < 5
                    && self.inset < 20.0
                    && (refused_at.zip(self.on_since)).is_some_and(|(r, s)| r >= s + 500);
                if !(on && (out || refused)) {
                    self.out_since = None;
                } else if self.out_since.is_none() {
                    self.out_since = Some(now);
                } else if self.out_since.is_some_and(|s| now >= s + 1000) {
                    keep = false;
                    let more = if out { (hero_off - off).max(0.5) } else { 1.0 };
                    self.inset = (self.inset + more).min(20.0);
                    if !out {
                        self.refused_tries += 1;
                    }
                }
            }
            if keep {
                self.point = Some((target, p));
                return p;
            }
        }
        let p = park_point(
            at,
            hero,
            last,
            cornered,
            size,
            (radius - self.inset).max(0.0),
        );
        self.point = Some((target, p));
        self.out_since = None;
        self.on_since = None;
        p
    }
}

/// The corner cleanup's stand, picked.
fn park_point(at: P, hero: P, last: Option<P>, cornered: &[P], size: P, r: f64) -> P {
    let top_left = at.0.hypot(at.1) <= (size.0 - at.0).hypot(size.1 - at.1);
    let base = if top_left { FRAC_PI_4 } else { 5.0 * FRAC_PI_4 };
    let step = 5f64.to_radians();
    let mut best: Option<(usize, P)> = None;
    for k in 0..=9 {
        for side in [1.0, -1.0] {
            let a = base + side * f64::from(k) * step;
            let q = nearest_whole(ahead(at, a, r), at, r);
            let inside = q.0 >= 50.0 && q.1 >= 50.0 && q.0 <= size.0 - 50.0 && q.1 <= size.1 - 50.0;
            let fresh = last.is_none_or(|l| dist(q, hero) >= 30.0 && dist(q, l) >= 30.0);
            if inside && fresh {
                let cover = (cornered.iter())
                    .filter(|&&c| dist(c, q) <= r + 0.5)
                    .count();
                if best.is_none_or(|(b, _)| cover > b) {
                    best = Some((cover, q));
                }
            }
            if k == 0 {
                break;
            }
        }
    }
    if let Some((_, q)) = best {
        return q;
    }
    let (dx, dy) = (at.0 - hero.0, at.1 - hero.1);
    let d = dx.hypot(dy);
    if d > 1e-6 && last.is_some() {
        let s = (r.min(d) - 30.0).max(0.0);
        return (
            toward(at.0 - dx / d * s, at.0),
            toward(at.1 - dy / d * s, at.1),
        );
    }
    let (cx, cy) = (size.0 / 2.0 - at.0, size.1 / 2.0 - at.1);
    let l = cx.hypot(cy).max(1e-6);
    (
        toward(at.0 + cx / l * r, at.0),
        toward(at.1 + cy / l * r, at.1),
    )
}

/// Rounded toward `to`.
fn toward(v: f64, to: f64) -> f64 {
    if to >= v { v.ceil() } else { v.floor() }
}

/// The whole point nearest `p` that's at most `r` + 0.5 from `at`, its distance nearest `r`.
fn nearest_whole(p: P, at: P, r: f64) -> P {
    let mut best = (toward(p.0, at.0), toward(p.1, at.1));
    let mut off = (dist(best, at) - r).abs();
    let (fx, fy) = (p.0.floor() as i64, p.1.floor() as i64);
    for x in fx - 2..=fx + 3 {
        for y in fy - 2..=fy + 3 {
            let q = (x as f64, y as f64);
            let d = dist(q, at);
            let o = (d - r).abs();
            if d <= r + 0.5 && o < off {
                (off, best) = (o, q);
            }
        }
    }
    best
}

/// The straight repair flee: a heading picked once, 2000 ahead, picked again at a wall or an NPC in
/// the way.
#[derive(Default)]
struct StraightFlee {
    heading: Option<f64>,
    dest: P,
    picked_at: Ms,
}

impl StraightFlee {
    fn reset(&mut self) {
        self.heading = None;
    }

    fn step(&mut self, hero: P, threats: &[Threat], size: P, home: P, now: Ms) -> P {
        let repick = match self.heading {
            None => true,
            Some(h) => {
                (now >= self.picked_at + 1000 && wall_ahead(hero, h, size))
                    || (now >= self.picked_at + 1500 && blocked(hero, h, threats))
            }
        };
        if repick {
            let h = pick_heading(hero, threats, size, home);
            self.heading = Some(h);
            self.picked_at = now;
            self.dest = clamp_in(ahead(hero, h, 2000.0), size);
        } else if dist(self.dest, hero) <= 800.0
            && let Some(h) = self.heading
        {
            self.dest = clamp_in(ahead(hero, h, 2000.0), size);
        }
        self.dest
    }
}

fn wall_ahead(hero: P, h: f64, size: P) -> bool {
    edge_distance(ahead(hero, h, 600.0), size) < 300.0
}

fn clear(hero: P, h: f64, size: P) -> bool {
    edge_distance(ahead(hero, h, 1500.0), size) >= 800.0
}

/// An NPC's reach crosses the next 1200, and it's nearer the way than the hero by 200.
fn blocked(hero: P, h: f64, threats: &[Threat]) -> bool {
    let (c, s) = (h.cos(), h.sin());
    threats.iter().any(|t| {
        let (dx, dy) = (t.at.0 - hero.0, t.at.1 - hero.1);
        let along = dx * c + dy * s;
        if along <= 0.0 {
            return false;
        }
        let a = along.min(1200.0);
        let line = (dx - a * c).hypot(dy - a * s);
        line <= t.reach + 100.0 && line <= dx.hypot(dy) - 200.0
    })
}

/// The heading straight away from the threats near (within 3000), by weight.
fn away(hero: P, threats: &[Threat]) -> f64 {
    let (mut x, mut y, mut w) = (0.0, 0.0, 0.0);
    for t in threats.iter().filter(|t| dist(t.at, hero) <= 3000.0) {
        let k = t.threat.max(0.001);
        x += k * t.at.0;
        y += k * t.at.1;
        w += k;
    }
    if w > 0.0 {
        (hero.1 - y / w).atan2(hero.0 - x / w)
    } else {
        0.0
    }
}

/// The `i`th heading tried: straight away, then 10° either side, wider each time.
fn candidate(away: f64, i: i32) -> f64 {
    let side = if i % 2 == 0 { 1.0 } else { -1.0 };
    away + side * f64::from((i + 1) / 2) * PI / 18.0
}

/// How bad a heading is: the 1200 ahead inside the NPCs' reach, off straight away, near walls.
fn cost(hero: P, h: f64, away: f64, threats: &[Threat], size: P) -> f64 {
    let end = ahead(hero, h, 1200.0);
    let inside: f64 = (threats.iter())
        .map(|t| t.threat.max(0.05) * inside_length(hero, end, t.at, t.reach + 100.0))
        .sum();
    inside + 200.0 * angle_diff(h, away) + 3.0 * edge_penalty(end, size, 1000.0)
}

/// How much of `a`→`b` lies within `r` of `c`.
fn inside_length(a: P, b: P, c: P, r: f64) -> f64 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let (fx, fy) = (a.0 - c.0, a.1 - c.1);
    let qa = dx * dx + dy * dy;
    let qb = 2.0 * (fx * dx + fy * dy);
    let qc = fx * fx + fy * fy - r * r;
    let disc = qb * qb - 4.0 * qa * qc;
    if qa <= 0.0 || disc <= 0.0 {
        return 0.0;
    }
    let root = disc.sqrt();
    let t0 = ((-qb - root) / (2.0 * qa)).max(0.0);
    let t1 = ((-qb + root) / (2.0 * qa)).min(1.0);
    if t1 > t0 { (t1 - t0) * qa.sqrt() } else { 0.0 }
}

/// The cheapest of 36 headings.
fn safe_heading(hero: P, threats: &[Threat], size: P) -> f64 {
    let away = away(hero, threats);
    (0..36)
        .map(|i| candidate(away, i))
        .map(|h| (cost(hero, h, away, threats, size), h))
        .min_by(|a, b| a.0.total_cmp(&b.0))
        .map_or(away, |(_, h)| h)
}

/// The cheapest clear heading, kept on the home ring's side of the map when one there costs at most
/// 300 more.
fn pick_heading(hero: P, threats: &[Threat], size: P, home: P) -> f64 {
    let away = away(hero, threats);
    let (mut best, mut best_cost) = (away, f64::INFINITY);
    let mut clear_pick: Option<(f64, f64)> = None;
    for i in 0..36 {
        let h = candidate(away, i);
        let c = cost(hero, h, away, threats, size);
        if c < best_cost {
            (best, best_cost) = (h, c);
        }
        if clear_pick.is_none_or(|(_, bc)| c < bc) && clear(hero, h, size) {
            clear_pick = Some((h, c));
        }
    }
    let Some((pick, pick_cost)) = clear_pick else {
        return best;
    };
    let side = top_left_side(home, size);
    let on_side = |h: f64| {
        [1500.0, 2000.0]
            .iter()
            .all(|&d| top_left_side(ahead(hero, h, d), size) == side)
    };
    if on_side(pick) {
        return pick;
    }
    let mut chosen = pick;
    let mut chosen_cost = f64::INFINITY;
    for i in 0..36 {
        let h = candidate(away, i);
        if !on_side(h) || !clear(hero, h, size) {
            continue;
        }
        let c = cost(hero, h, away, threats, size);
        if c <= pick_cost + 300.0 && c < chosen_cost && !blocked(hero, h, threats) {
            (chosen, chosen_cost) = (h, c);
        }
    }
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;

    const SIZE: P = (21000.0, 13500.0);

    fn tick<'a>(hero: P, can_move: &'a dyn Fn(P) -> bool) -> MoveTick<'a> {
        MoveTick {
            hero,
            hero_speed: 400.0,
            size: SIZE,
            dest: None,
            attacking: true,
            refused_at: None,
            follow_factor: 0.75,
            max_iterations: 5,
            now: 0,
            corner_attack: false,
            cornered: &[],
            can_move,
        }
    }

    fn target(at: P) -> MoveTarget {
        MoveTarget {
            id: 1,
            at,
            ahead: at,
            hull: 1.0,
            speed: 300.0,
            moving: true,
            heading: None,
            aggressive_follow: false,
            no_circle: false,
            radius: 600.0,
        }
    }

    fn tuning() -> GateTuning {
        GateTuning::galaxy_gate(&GalaxyGateSettings::default())
    }

    /// An NPC well under the hero's speed (400): one it can still back off from.
    fn slow(id: i32, at: P) -> MoveNpc {
        MoveNpc {
            speed: 200.0,
            ..npc(id, at)
        }
    }

    fn npc(id: i32, at: P) -> MoveNpc {
        MoveNpc {
            id,
            at,
            radius: 600.0,
            reach: 540.0,
            speed: 300.0,
            passive: false,
        }
    }

    #[test]
    fn the_defaults() {
        let t = tuning();
        assert!(t.corner && t.drag && t.herd && t.straight_flee && !t.walls);
        assert_eq!(t.corner_radius, 599.0);
    }

    #[test]
    fn darkbots_radius_is_at_most_600_on_one_still_or_wounded_560_on_one_getting_away() {
        assert_eq!(
            modify_radius(650.0, 1.0, false, true, true, None, 0.0, 0.75),
            650.0
        );
        assert_eq!(
            modify_radius(650.0, 1.0, false, true, false, None, 0.0, 0.75),
            600.0
        );
        assert_eq!(
            modify_radius(800.0, 0.2, true, true, true, None, 0.0, 0.75),
            600.0
        );
        assert_eq!(
            modify_radius(700.0, 0.2, true, true, true, None, 0.0, 0.75),
            525.0
        );
        // Heading away from the hero, unshot.
        assert_eq!(
            modify_radius(650.0, 1.0, false, false, true, Some(PI), 0.0, 0.75),
            560.0
        );
    }

    #[test]
    fn it_circles_the_target_at_its_radius() {
        let open = |_: P| true;
        let mut m = GateMover::new(7);
        let mut tn = tuning();
        tn.herd = false;
        tn.drag = false;
        let to = m
            .step(
                &tick((10_600.0, 6000.0), &open),
                &target((10_000.0, 6000.0)),
                &[],
                &tn,
            )
            .unwrap();
        assert!((dist(to, (10_000.0, 6000.0)) - 600.0).abs() < 1.0, "{to:?}");
        assert!((to.1 - 6000.0).abs() > 50.0, "it moved round: {to:?}");
    }

    #[test]
    fn the_side_away_from_another_npcs_range_is_taken() {
        let open = |_: P| true;
        let mut tn = tuning();
        tn.herd = false;
        tn.drag = false;
        // Another NPC below the hero: circling up.
        let other = npc(2, (10_600.0, 6700.0));
        let mut m = GateMover::new(7);
        let to = m
            .step(
                &tick((10_600.0, 6000.0), &open),
                &target((10_000.0, 6000.0)),
                &[other],
                &tn,
            )
            .unwrap();
        assert!(to.1 < 6000.0, "{to:?}");
    }

    #[test]
    fn the_home_ring_leans_the_circling_toward_it() {
        let open = |_: P| true;
        let mut tn = tuning();
        tn.herd = false;
        // The ring's centre is at 5250/4455, 2000 round: the hero east of the target at
        // 9000/4455 circles north (nearer the ring, 2000 from the centre) rather than south.
        let mut m = GateMover::new(7);
        let mut t = target((8000.0, 4455.0));
        t.ahead = t.at;
        let to = m
            .step(&tick((8600.0, 4455.0), &open), &t, &[], &tn)
            .unwrap();
        let ring = anchor(SIZE);
        let other = (to.0, 2.0 * 4455.0 - to.1);
        assert!(off_ring(to, ring) <= off_ring(other, ring), "{to:?}");
    }

    #[test]
    fn a_herd_in_range_is_backed_off_from_the_target_kept_near() {
        let open = |_: P| true;
        let mut tn = tuning();
        tn.drag = false;
        let mut m = GateMover::new(7);
        let hero = (10_550.0, 6000.0);
        let herd = [slow(2, (10_900.0, 6000.0))];
        let to = m
            .step(&tick(hero, &open), &target((10_000.0, 6000.0)), &herd, &tn)
            .unwrap();
        assert!(m.retreating());
        assert!(to.0 < hero.0, "away from the herd: {to:?}");
        assert!(dist(to, (10_000.0, 6000.0)) <= 600.0 + 1e-6);
        // None in range any more: it stops.
        let far = [npc(2, (14_000.0, 6000.0))];
        m.step(&tick(hero, &open), &target((10_000.0, 6000.0)), &far, &tn);
        assert!(!m.retreating());
    }

    #[test]
    fn a_faster_herd_isnt_backed_off_from() {
        let open = |_: P| true;
        let mut tn = tuning();
        tn.drag = false;
        let mut m = GateMover::new(7);
        let hero = (10_550.0, 6000.0);
        // A Protegit in range, faster than the hero (400): it stays on the target.
        let herd = [MoveNpc {
            speed: 500.0,
            ..npc(2, (10_900.0, 6000.0))
        }];
        m.step(&tick(hero, &open), &target((10_000.0, 6000.0)), &herd, &tn);
        assert!(!m.retreating());
        // Backing off from a slower one, then a faster one turns up: it stops.
        let slow = [slow(2, (10_900.0, 6000.0))];
        m.step(&tick(hero, &open), &target((10_000.0, 6000.0)), &slow, &tn);
        assert!(m.retreating());
        let both = [
            slow[0].clone(),
            MoveNpc {
                speed: 500.0,
                ..npc(3, (10_700.0, 6200.0))
            },
        ];
        m.step(&tick(hero, &open), &target((10_000.0, 6000.0)), &both, &tn);
        assert!(!m.retreating());
    }

    #[test]
    fn outpaced_by_a_faster_npc_near_only() {
        let hero = (0.0, 0.0);
        assert!(outpaced(hero, 300.0, &[((700.0, 0.0), 540.0, 450.0)]));
        // A Protegit (363) against the hero in its fast config (469): still can't be run from.
        assert!(outpaced(hero, 469.0, &[((700.0, 0.0), 540.0, 363.0)]));
        // Much slower, or far past its reach, or the hero's speed unknown: not.
        assert!(!outpaced(hero, 300.0, &[((700.0, 0.0), 540.0, 200.0)]));
        assert!(!outpaced(hero, 300.0, &[((2000.0, 0.0), 540.0, 450.0)]));
        assert!(!outpaced(hero, 0.0, &[((700.0, 0.0), 540.0, 450.0)]));
    }

    #[test]
    fn a_herd_back_off_turns_toward_the_drag_point() {
        let open = |_: P| true;
        let tn = tuning();
        let mut m = GateMover::new(7);
        // The herd due east: backing off west, turned up toward the top-left third.
        let hero = (12_000.0, 6000.0);
        let herd = [npc(2, (12_400.0, 6000.0))];
        let to = m
            .step(&tick(hero, &open), &target((11_500.0, 6000.0)), &herd, &tn)
            .unwrap();
        assert!(to.1 < hero.1, "{to:?}");
    }

    #[test]
    fn the_corner_cleanup_stands_on_the_maps_side_of_the_target_covering_the_corner() {
        let open = |_: P| true;
        let tn = tuning();
        let mut m = GateMover::new(7);
        let at = (500.0, 400.0);
        let cornered = [at, (700.0, 300.0)];
        let mut t = tick((3000.0, 3000.0), &open);
        t.corner_attack = true;
        t.cornered = &cornered;
        let to = m.step(&t, &target(at), &[], &tn).unwrap();
        assert!(to.0 > at.0 && to.1 > at.1, "{to:?}");
        // The NPC's still: at most 600 off, and the point kept.
        let mut still = target(at);
        still.moving = false;
        let again = m.step(&t, &still, &[], &tn).unwrap();
        assert_eq!(to, again);
        assert!(dist(to, at) <= 600.5);
    }

    #[test]
    fn the_park_point_is_picked_nearer_when_standing_on_it_leaves_the_target_out_of_range() {
        let mut park = Park::default();
        let at = (500.0, 400.0);
        let p = park.step(1, at, (3000.0, 3000.0), &[], SIZE, 599.0, None, 0);
        // On the point, but the target's moved off 20 within the slack: out for a second.
        let moved = (at.0 - 14.0, at.1 - 14.0);
        assert_eq!(park.step(1, moved, p, &[], SIZE, 599.0, None, 100), p);
        assert_eq!(park.step(1, moved, p, &[], SIZE, 599.0, None, 600), p);
        let q = park.step(1, moved, p, &[], SIZE, 599.0, None, 1200);
        assert_ne!(p, q);
        assert!(dist(q, moved) < 599.0);
    }

    #[test]
    fn the_repair_flee_runs_straight_and_stops_past_2500() {
        let mut m = GateMover::new(7);
        let hero = (10_000.0, 6000.0);
        let threats = [Threat {
            at: (10_500.0, 6000.0),
            reach: 540.0,
            threat: 1.0,
        }];
        let size = SIZE;
        let to = m
            .repair(
                true,
                hero,
                (Some(threats[0].at), None),
                &threats,
                size,
                true,
                0,
            )
            .unwrap();
        assert!(to.0 < hero.0 - 1000.0, "away from it: {to:?}");
        // The same heading while flying on.
        let on = (9000.0, to.1 + (6000.0 - to.1) / 2.0);
        let again = m
            .repair(
                false,
                on,
                (Some(threats[0].at), None),
                &threats,
                size,
                true,
                500,
            )
            .unwrap();
        assert_eq!(again, to);
        // Past 2500: stop; back under 2000: flee again.
        assert!(
            m.repair(
                false,
                (7000.0, 6000.0),
                (Some(threats[0].at), None),
                &threats,
                size,
                true,
                900
            )
            .is_none()
        );
        assert!(
            m.repair(
                false,
                (8600.0, 6000.0),
                (Some(threats[0].at), None),
                &threats,
                size,
                true,
                950
            )
            .is_some()
        );
        // Held over 5000 off: back to 2500 off the target.
        let mut m = GateMover::new(7);
        let target = Some((10_000.0, 6000.0));
        let far = (4000.0, 6000.0);
        m.repair(false, (7000.0, 6000.0), (target, None), &[], size, true, 0);
        let to = m.repair(false, far, (target, target), &[], size, true, 100);
        assert_eq!(to, Some((7500.0, 6000.0)));
        let near = (6000.0, 6000.0);
        assert_eq!(
            m.repair(false, near, (target, target), &[], size, true, 200),
            None
        );
    }

    #[test]
    fn the_straight_flee_keeps_to_the_home_side_of_the_map() {
        // The NPC to the north-west: straight away would be south-east, off the top-left half.
        let hero = (10_000.0, 6500.0);
        let threats = [Threat {
            at: (9450.0, 5950.0),
            reach: 540.0,
            threat: 1.0,
        }];
        let h = pick_heading(hero, &threats, SIZE, anchor(SIZE));
        assert!(
            top_left_side(ahead(hero, h, 2000.0), SIZE),
            "{}",
            h.to_degrees()
        );
    }

    #[test]
    fn a_line_through_a_circle_counts_its_chord() {
        assert!(
            (inside_length((0.0, 0.0), (1000.0, 0.0), (500.0, 0.0), 100.0) - 200.0).abs() < 1e-6
        );
        assert_eq!(
            inside_length((0.0, 0.0), (1000.0, 0.0), (500.0, 300.0), 100.0),
            0.0
        );
    }
}
