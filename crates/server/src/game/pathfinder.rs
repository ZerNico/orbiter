//! Flying around what's dangerous: points around every obstacle, a
//! straight line wherever no obstacle crosses it, and the shortest way through those (A*).
//!
//! Obstacles:
//! - the active, not inverted zones that keep out (no access, faction no access: the 5-x maps'
//!   debris) or hurt (radiation); a mine field's mines one by one, not the field;
//! - with Avoid NPCs, the NPCs it lists, its distance around where each is and is heading;
//! - mines, 200 around (500 for the Frozen Labyrinth's, type 21), with "Avoid mines";
//! - hostile battle stations' weapon modules, 800 around, with "Avoid CBs" (only laser and
//!   rocket modules, of clans hostile to ours).
//!
//! Following the way: on to the next waypoint once within
//! [`WP_ARRIVAL_DISTANCE`], the way kept while the destination stays within
//! [`PATH_STABILITY_RADIUS`], and the leg ahead looked at again every [`LEG_RECHECK`] for anything
//! new in it. A destination inside an obstacle becomes the nearest point outside it, and so does a start inside one: the way out comes first.

use std::collections::{BinaryHeap, HashMap};

use super::world::{Ms, World};
use crate::api::{Profile, ZoneShape};
use crate::game::behaviours::avoid_npcs;
use crate::game::geometry::{Nearest, dist, distance};

/// Points around a circle are this far apart.
const POINT_DISTANCE: f64 = 100.0;
/// And this far outside it.
const MARGIN: f64 = 25.0;
/// A wall's edge is kept this far off: no way runs along one or stops on one. The server stops
/// a ship where its way meets a wall, a little beyond the wall it shows, and one stopped where
/// two walls touch (5-2's station) can never leave: each step out is into one of them.
const EDGE_CLEARANCE: f64 = 30.0;
/// A wall's corner is gone around this far out on each side, or, where that isn't free, just
/// past the clearance.
const CORNER_CLEARANCE: f64 = 130.0;
const CORNER_CLEARANCE_NEAR: f64 = EDGE_CLEARANCE + 10.0;
/// A ship at a wall first leaves it this far out from the wall's side; a destination at one is
/// moved just past the clearance.
const ESCAPE_CLEARANCE: f64 = EDGE_CLEARANCE + 150.0;
const GOAL_CLEARANCE: f64 = EDGE_CLEARANCE + 5.0;
/// A battle station's weapon module shoots this far.
const STATION_RANGE: f64 = 800.0;
const MINE_RANGE: f64 = 200.0;
/// The Frozen Labyrinth's mines reach further.
const FROZEN_LAB_MINE: &str = "21";
const FROZEN_LAB_MINE_RANGE: f64 = 500.0;
const WP_ARRIVAL_DISTANCE: f64 = 60.0;
const PATH_STABILITY_RADIUS: f64 = 50.0;
const DIRECT_MOVE_DISTANCE: f64 = 200.0;
const LEG_RECHECK: Ms = 500;

/// Something to fly around.
#[derive(Debug, Clone, PartialEq)]
pub enum Area {
    Circle { x: f64, y: f64, r: f64 },
    Polygon(Vec<(f64, f64)>),
}

impl Area {
    pub(crate) fn contains(&self, (px, py): (f64, f64)) -> bool {
        match self {
            Self::Circle { x, y, r } => (px - x).hypot(py - y) < *r,
            Self::Polygon(points) => {
                // Even-odd ray casting.
                let mut inside = false;
                let mut j = points.len() - 1;
                for i in 0..points.len() {
                    let ((xi, yi), (xj, yj)) = (points[i], points[j]);
                    if (yi > py) != (yj > py) && px < (xj - xi) * (py - yi) / (yj - yi) + xi {
                        inside = !inside;
                    }
                    j = i;
                }
                inside
            }
        }
    }

    /// The leg from `a` to `b` goes into it, or for a polygon within [`EDGE_CLEARANCE`] of its
    /// edge.
    fn crosses(&self, a: (f64, f64), b: (f64, f64)) -> bool {
        match self {
            Self::Circle { x, y, r } => segment_distance(a, b, (*x, *y)) <= *r,
            Self::Polygon(points) => {
                self.contains(a)
                    || self.contains(b)
                    || self.near(a, b, EDGE_CLEARANCE)
                        && edges(points)
                            .any(|(c, d)| segments_distance(a, b, c, d) < EDGE_CLEARANCE)
            }
        }
    }

    /// A polygon's box, widened by `by`, meets the leg's: its edges are worth a look.
    fn near(&self, a: (f64, f64), b: (f64, f64), by: f64) -> bool {
        let Self::Polygon(points) = self else {
            return true;
        };
        let (mut x0, mut y0, mut x1, mut y1) = (f64::MAX, f64::MAX, f64::MIN, f64::MIN);
        for &(x, y) in points {
            (x0, y0, x1, y1) = (x0.min(x), y0.min(y), x1.max(x), y1.max(y));
        }
        a.0.min(b.0) <= x1 + by
            && a.0.max(b.0) >= x0 - by
            && a.1.min(b.1) <= y1 + by
            && a.1.max(b.1) >= y0 - by
    }

    /// `p` is within `by` of a polygon's edge.
    fn edge_within(&self, p: (f64, f64), by: f64) -> bool {
        match self {
            Self::Polygon(points) => {
                self.near(p, p, by) && edges(points).any(|(c, d)| segment_distance(c, d, p) < by)
            }
            Self::Circle { .. } => false,
        }
    }

    /// The points a way around it goes through: a circle's just outside it, a wall's corners
    /// `margin` out.
    fn points(&self, margin: f64) -> Vec<(f64, f64)> {
        match self {
            Self::Circle { x, y, r } => {
                let count = ((std::f64::consts::TAU * r / POINT_DISTANCE) as usize).max(8);
                (0..count)
                    .map(|i| {
                        let angle = std::f64::consts::TAU * i as f64 / count as f64;
                        (
                            x - angle.cos() * (r + MARGIN),
                            y - angle.sin() * (r + MARGIN),
                        )
                    })
                    .collect()
            }
            Self::Polygon(points) if winding(points) != 0.0 => {
                // Each corner pushed out off both its edges, by `margin` from each (pushed from
                // the middle instead, a long thin wall's corner stays on its edge's line).
                let n = points.len();
                (0..n)
                    .filter_map(|i| {
                        let p = points[i];
                        let before = (1..n).map(|k| points[(i + n - k) % n]).find(|&q| q != p)?;
                        let after = (1..n).map(|k| points[(i + k) % n]).find(|&q| q != p)?;
                        let (n1, n2) = (outward(points, before, p), outward(points, p, after));
                        let bend = (1.0 + n1.0 * n2.0 + n1.1 * n2.1).max(0.2);
                        Some((
                            p.0 + (n1.0 + n2.0) / bend * margin,
                            p.1 + (n1.1 + n2.1) / bend * margin,
                        ))
                    })
                    .collect()
            }
            Self::Polygon(points) => {
                // A line (no inside): each end pushed out from the middle.
                let n = points.len() as f64;
                let (cx, cy) = points
                    .iter()
                    .fold((0.0, 0.0), |(a, b), p| (a + p.0 / n, b + p.1 / n));
                points
                    .iter()
                    .map(|&(x, y)| {
                        let length = (x - cx).hypot(y - cy).max(1.0);
                        (
                            x + (x - cx) / length * margin,
                            y + (y - cy) / length * margin,
                        )
                    })
                    .collect()
            }
        }
    }

    /// The nearest point just outside it to `p`, which is inside: past a circle's edge, or
    /// `margin` out from a polygon's nearest edge.
    fn to_side(&self, (px, py): (f64, f64), margin: f64) -> (f64, f64) {
        match self {
            Self::Circle { x, y, r } => {
                let angle = (y - py).atan2(x - px);
                (x - angle.cos() * (r + 1.0), y - angle.sin() * (r + 1.0))
            }
            Self::Polygon(points) => edges(points)
                .filter(|(c, d)| c != d)
                .map(|(c, d)| {
                    let on = nearest_on_segment((px, py), c, d);
                    let n = outward(points, c, d);
                    (on.0 + n.0 * margin, on.1 + n.1 * margin)
                })
                .nearest_f((px, py), |&p| p)
                .unwrap_or((px, py)),
        }
    }
}

/// A polygon's edges, each from a corner to the next.
fn edges(points: &[(f64, f64)]) -> impl Iterator<Item = ((f64, f64), (f64, f64))> + '_ {
    (0..points.len()).map(|i| (points[i], points[(i + 1) % points.len()]))
}

/// Twice a polygon's signed area: its corners' turning way (0 for a line).
fn winding(points: &[(f64, f64)]) -> f64 {
    edges(points).map(|(a, b)| a.0 * b.1 - b.0 * a.1).sum()
}

/// The unit normal of a polygon's edge from `a` to `b` pointing out of it.
fn outward(points: &[(f64, f64)], a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx.hypot(dy).max(f64::EPSILON);
    let sign = if winding(points) > 0.0 { 1.0 } else { -1.0 };
    (sign * dy / length, -sign * dx / length)
}

/// What the hero should fly around now.
pub fn obstacles(world: &World, profile: &Profile) -> Vec<Area> {
    let settings = &profile.travel;
    let mut areas = Vec::new();
    // The map's avoided zones, each row's run of cells one rectangle.
    let size = world.size();
    if let Some(avoided) = world.map_id.and_then(|m| profile.avoided.get(&m)) {
        for (left, top, right, bottom) in avoided.rects(size) {
            areas.push(Area::Polygon(vec![
                (left, top),
                (right, top),
                (right, bottom),
                (left, bottom),
            ]));
        }
    }
    areas.extend(zones(world));
    areas.extend(avoid_npcs::areas(world, profile));
    if settings.avoid_mines {
        for mine in world.entities.values().filter(|e| e.kind == "mine") {
            let r = if mine.detail == FROZEN_LAB_MINE {
                FROZEN_LAB_MINE_RANGE
            } else {
                MINE_RANGE
            };
            areas.push(Area::Circle {
                x: f64::from(mine.x),
                y: f64::from(mine.y),
                r,
            });
        }
    }
    if settings.avoid_cbs {
        let hero_clan = world.hero.as_ref().map_or(0, |h| h.clan_id);
        for station in world.stations.values() {
            // Only the modules that shoot, and not ours, nor an allied clan's or one in a pact
            // with ours.
            let shoots = station.kind == "satellite" && weapon(&station.name);
            let hostile = station.clan_id != hero_clan && station.clan_friend != Some(true);
            if shoots && hostile {
                areas.push(Area::Circle {
                    x: f64::from(station.x),
                    y: f64::from(station.y),
                    r: STATION_RANGE,
                });
            }
        }
    }
    areas
}

/// The map's zones the hero keeps out of: active no-access and radiation zones. A mine field
/// isn't one: its mines are avoided one by one ("Avoid mines"), the field flown through.
pub fn zones(world: &World) -> Vec<Area> {
    let mut areas = Vec::new();
    for zone in world.zones.values() {
        let avoided = matches!(
            zone.kind.as_str(),
            "no_access" | "faction_no_access" | "radiation"
        );
        if !avoided || !zone.active || zone.inverted {
            continue;
        }
        areas.push(match &zone.shape {
            ZoneShape::Circle { x, y, radius } => Area::Circle {
                x: f64::from(*x),
                y: f64::from(*y),
                r: f64::from(*radius),
            },
            ZoneShape::Polygon { points } => Area::Polygon(
                points
                    .iter()
                    .map(|p| (f64::from(p.x), f64::from(p.y)))
                    .collect(),
            ),
        });
    }
    areas
}

/// A module by its name is a laser (`LTM-…`) or rocket launcher (`RAM-…`, `RTM-…`), as
/// `AssetCreateCommand` names its type.
fn weapon(name: &str) -> bool {
    let name = name.to_uppercase();
    ["LTM", "RAM", "RTM"].iter().any(|p| name.starts_with(p))
}

/// The way from `from` to `to` around `areas` within a map of `size`: the waypoints, the last
/// one where it ends. Straight when nothing's in the way, or when no way around exists.
pub fn plan(areas: &[Area], from: (i32, i32), to: (i32, i32), size: (i32, i32)) -> Vec<(i32, i32)> {
    way(areas, from, to, size).0
}

/// Whether the hero can get from where it is to `to` (or the nearest point outside what it
/// avoids) without crossing anything it avoids.
pub fn reachable(world: &World, profile: &Profile, to: (i32, i32), now: Ms) -> bool {
    let Some(hero) = &world.hero else {
        return false;
    };
    way(
        &obstacles(world, profile),
        hero.motion.at(now),
        to,
        world.size(),
    )
    .1
}

/// [`plan`]'s way, and whether it goes around what's in the way (not straight for want of one).
fn way(
    areas: &[Area],
    from: (i32, i32),
    to: (i32, i32),
    size: (i32, i32),
) -> (Vec<(i32, i32)>, bool) {
    let start = (f64::from(from.0), f64::from(from.1));
    let free_start = fix(areas, start, size, ESCAPE_CLEARANCE);
    let goal = fix(
        areas,
        (f64::from(to.0), f64::from(to.1)),
        size,
        GOAL_CLEARANCE,
    );
    let clear = |a, b| !areas.iter().any(|area| area.crosses(a, b));
    let mut way = Vec::new();
    if dist(start, free_start) > 5.0 {
        way.push(free_start);
    }
    if dist(free_start, goal) <= DIRECT_MOVE_DISTANCE || clear(free_start, goal) {
        way.push(goal);
        return (round(way), true);
    }
    let in_map = |(x, y): (f64, f64)| {
        x >= 0.0 && y >= 0.0 && x <= f64::from(size.0) && y <= f64::from(size.1)
    };
    let mut nodes = vec![free_start, goal];
    // Each corner well clear of its wall, or just past the clearance where that isn't free (a
    // narrow passage); a corner where another wall touches has neither.
    let usable = |p: (f64, f64)| in_map(p) && free(areas, p);
    nodes.extend(areas.iter().flat_map(|area| {
        let near = area.points(CORNER_CLEARANCE_NEAR);
        (area.points(CORNER_CLEARANCE).into_iter().zip(near))
            .filter_map(|(far, near)| [far, near].into_iter().find(|&p| usable(p)))
    }));
    let found = match astar(&nodes, &clear) {
        Some(path) => {
            way.extend(path.into_iter().skip(1).map(|i| nodes[i]));
            true
        }
        None => {
            way.push(goal);
            false
        }
    };
    (round(way), found)
}

fn round(way: Vec<(f64, f64)>) -> Vec<(i32, i32)> {
    way.into_iter()
        .map(|(x, y)| (x.round() as i32, y.round() as i32))
        .collect()
}

/// How far `p` is from the nearest point outside every area: how near the hero can get to it.
pub fn closest_distance(areas: &[Area], p: (i32, i32), size: (i32, i32)) -> f64 {
    dist(as_f(p), fix(areas, as_f(p), size, GOAL_CLEARANCE))
}

/// `p` is outside every area and [`EDGE_CLEARANCE`] off every wall's edge.
fn free(areas: &[Area], p: (f64, f64)) -> bool {
    !areas
        .iter()
        .any(|a| a.contains(p) || a.edge_within(p, EDGE_CLEARANCE))
}

/// `p`, or the nearest point to it outside every area, off every wall's edge and within the
/// map: `margin` out from the side of the area it's in, else a widening spiral.
fn fix(areas: &[Area], p: (f64, f64), size: (i32, i32), margin: f64) -> (f64, f64) {
    let (w, h) = (f64::from(size.0), f64::from(size.1));
    let free = |q: (f64, f64)| free(areas, q);
    let mut q = p;
    if let Some(area) = areas
        .iter()
        .find(|a| a.contains(q) || a.edge_within(q, EDGE_CLEARANCE))
    {
        q = area.to_side(q, margin);
    }
    q = (q.0.clamp(0.0, w), q.1.clamp(0.0, h));
    if free(q) {
        return q;
    }
    let (mut angle, mut distance) = (0.0_f64, 0.0_f64);
    while distance < 20_000.0 {
        let s = (p.0 - angle.cos() * distance, p.1 - angle.sin() * distance);
        if s.0 >= 0.0 && s.1 >= 0.0 && s.0 <= w && s.1 <= h && free(s) {
            return s;
        }
        angle += 0.306;
        distance += 5.0;
    }
    p
}

/// The shortest way from node 0 to node 1 through nodes in sight of each other.
fn astar(
    nodes: &[(f64, f64)],
    clear: &dyn Fn((f64, f64), (f64, f64)) -> bool,
) -> Option<Vec<usize>> {
    #[derive(PartialEq)]
    struct Open(f64, usize);
    impl Eq for Open {}
    impl Ord for Open {
        fn cmp(&self, other: &Self) -> std::cmp::Ordering {
            other.0.total_cmp(&self.0)
        }
    }
    impl PartialOrd for Open {
        fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
            Some(self.cmp(other))
        }
    }
    let goal = 1;
    let mut cost: HashMap<usize, f64> = HashMap::from([(0, 0.0)]);
    let mut came: HashMap<usize, usize> = HashMap::new();
    let mut open = BinaryHeap::from([Open(dist(nodes[0], nodes[goal]), 0)]);
    let mut closed = vec![false; nodes.len()];
    while let Some(Open(_, at)) = open.pop() {
        if at == goal {
            let mut path = vec![goal];
            let mut node = goal;
            while let Some(&prev) = came.get(&node) {
                path.push(prev);
                node = prev;
            }
            path.reverse();
            return Some(path);
        }
        if std::mem::replace(&mut closed[at], true) {
            continue;
        }
        for next in 0..nodes.len() {
            if closed[next] || next == at || !clear(nodes[at], nodes[next]) {
                continue;
            }
            let g = cost[&at] + dist(nodes[at], nodes[next]);
            if cost.get(&next).is_none_or(|&known| g < known) {
                cost.insert(next, g);
                came.insert(next, at);
                open.push(Open(g + dist(nodes[next], nodes[goal]), next));
            }
        }
    }
    None
}

/// The way the hero is flying: where to, and the waypoints still ahead.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Route {
    pub to: (i32, i32),
    pub waypoints: Vec<(i32, i32)>,
    pub checked_at: Ms,
}

/// Where to fly next on the way to `to`: the next waypoint of the hero's route, planned anew
/// when the destination moved, or when something new is in the way of the leg ahead.
pub fn steer(world: &mut World, profile: &Profile, to: (i32, i32), now: Ms) -> Option<(i32, i32)> {
    let here = world.hero_at(now)?;
    let areas = obstacles(world, profile);
    let size = world.size();
    let fresh = |checked_at| Route {
        to,
        waypoints: plan(&areas, here, to, size),
        checked_at,
    };
    let route = match world.route.take() {
        Some(route) if distance(route.to, to) <= PATH_STABILITY_RADIUS => {
            let leg_blocked = now >= route.checked_at + LEG_RECHECK
                && route.waypoints.first().is_some_and(|&next| {
                    let (a, b) = (as_f(here), as_f(next));
                    areas
                        .iter()
                        .any(|area| area.crosses(a, b) && !area.contains(a))
                });
            if leg_blocked {
                fresh(now)
            } else if now >= route.checked_at + LEG_RECHECK {
                Route {
                    checked_at: now,
                    ..route
                }
            } else {
                route
            }
        }
        _ => fresh(now),
    };
    // The way kept still ends where it's going now, not up to 50 short of it.
    let mut route = route;
    if let Some(end) = route.waypoints.last_mut() {
        *end = round(vec![fix(&areas, as_f(to), size, GOAL_CLEARANCE)])[0];
    }
    // Near a waypoint, on to the next, if the way there from here is clear: the way out of a
    // wall's edge is a short first leg, not one to skip.
    while route.waypoints.len() > 1
        && distance(here, route.waypoints[0]) <= WP_ARRIVAL_DISTANCE
        && !(areas.iter()).any(|a| a.crosses(as_f(here), as_f(route.waypoints[1])))
    {
        route.waypoints.remove(0);
    }
    let next = route.waypoints.first().copied();
    world.route = Some(route);
    next
}

fn as_f((x, y): (i32, i32)) -> (f64, f64) {
    (f64::from(x), f64::from(y))
}

fn nearest_on_segment(p: (f64, f64), a: (f64, f64), b: (f64, f64)) -> (f64, f64) {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let length = dx * dx + dy * dy;
    if length == 0.0 {
        return a;
    }
    let t = (((p.0 - a.0) * dx + (p.1 - a.1) * dy) / length).clamp(0.0, 1.0);
    (a.0 + t * dx, a.1 + t * dy)
}

fn segment_distance(a: (f64, f64), b: (f64, f64), p: (f64, f64)) -> f64 {
    dist(nearest_on_segment(p, a, b), p)
}

/// How near the segments `a`–`b` and `c`–`d` come: 0 where they cross.
fn segments_distance(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> f64 {
    if segments_cross(a, b, c, d) {
        return 0.0;
    }
    (segment_distance(c, d, a).min(segment_distance(c, d, b)))
        .min(segment_distance(a, b, c).min(segment_distance(a, b, d)))
}

fn segments_cross(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> bool {
    let side = |p: (f64, f64), q: (f64, f64), r: (f64, f64)| {
        (q.0 - p.0) * (r.1 - p.1) - (q.1 - p.1) * (r.0 - p.0)
    };
    let (d1, d2) = (side(c, d, a), side(c, d, b));
    let (d3, d4) = (side(a, b, c), side(a, b, d));
    (d1 > 0.0) != (d2 > 0.0) && (d3 > 0.0) != (d4 > 0.0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;

    const MAP: (i32, i32) = (21000, 13100);

    /// 5-2's station as the game sends it (20 no-access walls, some flush, some only lines).
    fn station() -> Vec<Area> {
        let walls: [[i32; 8]; 20] = [
            [10240, 5888, 10496, 5888, 10496, 6315, 10240, 6315],
            [10496, 5888, 10752, 5888, 10752, 6315, 10496, 6315],
            [10752, 5888, 11008, 5888, 11008, 6315, 10752, 6315],
            [10752, 7168, 11008, 7168, 11008, 7168, 10752, 7168],
            [10752, 7168, 11264, 7168, 11264, 7168, 10752, 7168],
            [11008, 6144, 11264, 6144, 11264, 6315, 11008, 6315],
            [11264, 6144, 11424, 6144, 11424, 6315, 11264, 6315],
            [9216, 6400, 9216, 6400, 9216, 6912, 9216, 6912],
            [9216, 6400, 9472, 6400, 9472, 7068, 9216, 7068],
            [9216, 6656, 9216, 6656, 9216, 6656, 9216, 6656],
            [9472, 6144, 9472, 6144, 9472, 6400, 9472, 6400],
            [9472, 6144, 9728, 6144, 9728, 6144, 9472, 6144],
            [9472, 6144, 9728, 6144, 9728, 7324, 9472, 7324],
            [9728, 5888, 10240, 5888, 10240, 6315, 9728, 6315],
            [9728, 5888, 9728, 5888, 9728, 6144, 9728, 6144],
            [9728, 7083, 11264, 7083, 11264, 7168, 9728, 7168],
            [9728, 7168, 9984, 7168, 9984, 7324, 9728, 7324],
            [9984, 5888, 10240, 5888, 10240, 5888, 9984, 5888],
            [9984, 7168, 10752, 7168, 10752, 7424, 9984, 7424],
            [9984, 7424, 10240, 7424, 10240, 7552, 9984, 7552],
        ];
        (walls.iter())
            .map(|w| Area::Polygon(w.chunks(2).map(|c| as_f((c[0], c[1]))).collect()))
            .collect()
    }

    /// Ways into and out of 5-2's station keep the clearance off every wall, from the spots
    /// ships were held at (the seam two walls share, and just under the station) too.
    #[test]
    fn ways_through_the_station_keep_off_its_walls() {
        let areas = station();
        let size = (21000, 13500);
        let dock = (10194, 6691);
        for from in [
            (2800, 10900),
            (2800, 3600),
            (18200, 10900),
            (10287, 7168),
            (10720, 7168),
            (10450, 7460),
        ] {
            for (a, b) in [(from, dock), (dock, from)] {
                let (way, found) = way(&areas, a, b, size);
                assert!(found, "{a:?} -> {b:?}: {way:?}");
                let mut at = way[0];
                for &next in &way[1..] {
                    assert!(
                        !areas.iter().any(|w| w.crosses(as_f(at), as_f(next))),
                        "{a:?} -> {b:?}: leg {at:?} -> {next:?} of {way:?}"
                    );
                    at = next;
                }
                // Held on the seam or under it: the first point is well clear of every wall.
                if a == from && from.1 > 7000 && from.1 < 7500 {
                    assert!(free(&areas, as_f(way[0])), "{way:?}");
                }
            }
        }
    }

    fn circle(x: f64, y: f64, r: f64) -> Area {
        Area::Circle { x, y, r }
    }

    #[test]
    fn the_npcs_avoid_npcs_lists_are_flown_around_with_it_on() {
        use crate::game::modules::npc_killer::npc_key;
        use orbiter_protocol::{Message, ShipCreateCommand};
        let mut world = World::default();
        for (id, name, x) in [
            (9, "-=[ Battleray ]=-", 5000),
            (10, "-=[ Streuner ]=-", 9000),
        ] {
            world.apply(
                &Message::ShipCreateCommand(ShipCreateCommand {
                    userId: id,
                    userName: name.into(),
                    npc: true,
                    x,
                    y: 5000,
                    ..Default::default()
                }),
                0,
            );
        }
        let mut profile = Profile::default();
        profile.behaviours.avoid_npcs.npcs = vec![npc_key("-=[ Battleray ]=-")];
        assert!(obstacles(&world, &profile).is_empty());
        profile.behaviours.avoid_npcs.enabled = true;
        let areas = obstacles(&world, &profile);
        assert!(!areas.is_empty());
        assert!(areas.iter().all(|a| *a == circle(5000.0, 5000.0, 1500.0)));
        let way = plan(&areas, (2000, 5000), (8000, 5000), (21000, 13100));
        assert!(
            way.len() > 1 && clear_of(&areas, (2000, 5000), &way),
            "{way:?}"
        );
    }

    /// 5-1's debris maze comes as no-access rectangles of four corners (seen live: the ship
    /// flew into it and was pushed back for minutes); a mine field (its mines avoided one by
    /// one) isn't kept out of.
    #[test]
    fn the_debris_maze_is_kept_out_of_but_not_a_mine_field() {
        use orbiter_protocol::{MapAddPOICommand, Message, POIType, POITypeModule, ShapeType};
        let mut world = World::default();
        for (id, kind, c) in [
            (
                "Maze29",
                POIType::NO_ACCESS,
                vec![16128, 14080, 18432, 14080, 18432, 14848, 16128, 14848],
            ),
            (
                "Mines1",
                POIType::MINE_FIELD,
                vec![12500, -1000, 29500, -1000, 29500, 6600, 12500, 6600],
            ),
        ] {
            world.apply(
                &Message::MapAddPOICommand(MapAddPOICommand {
                    poiId: id.into(),
                    poiType: Some(Box::new(POITypeModule { typeValue: kind })),
                    shape: ShapeType::RECTANGLE,
                    shapeCoordinates: c,
                    active: true,
                    ..Default::default()
                }),
                0,
            );
        }
        let areas = zones(&world);
        assert_eq!(areas.len(), 1);
        // Straight down through the maze piece: around it instead.
        let (from, to) = ((17000, 13000), (17000, 16000));
        let way = plan(&areas, from, to, (42000, 26200));
        assert!(way.len() > 1, "{way:?}");
        assert!(clear_of(&areas, from, &way));
    }

    /// 5-2's station: two no-access rectangles flush on y 7168 (seen live: a ship stopped on
    /// that line could never leave, every step out was into one of them). No way stops on or
    /// runs along a wall's edge, and one from the line leaves it.
    #[test]
    fn wall_edges_are_kept_off_where_two_walls_touch() {
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| {
            Area::Polygon(vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
        };
        let areas = [
            rect(9728.0, 7083.0, 11264.0, 7168.0),
            rect(9984.0, 7168.0, 10752.0, 7424.0),
        ];
        let off_edges = |p: (i32, i32)| free(&areas, as_f(p));
        // Corners of the long thin wall are offset off both its edges, not along its line.
        for p in areas[0].points(CORNER_CLEARANCE) {
            let m = CORNER_CLEARANCE - 0.5;
            assert!((p.1 - 7168.0).abs() >= m || (p.1 - 7083.0).abs() >= m);
            assert!(!areas[0].edge_within(p, m), "{p:?}");
        }
        // A goal in a wall or on its edge comes out of it, off every edge.
        for goal in [(10800, 7160), (10287, 7168), (10287, 7180), (11264, 7100)] {
            let end = *plan(&areas, (10287, 8500), goal, MAP).last().unwrap();
            assert!(off_edges(end), "{goal:?} -> {end:?}");
        }
        // From the line, the way out comes first, then nothing near an edge.
        let way = plan(&areas, (10287, 7168), (10287, 6000), MAP);
        assert!(way.iter().all(|&p| off_edges(p)), "{way:?}");
        assert!(clear_of(&areas, way[0], &way[1..]), "{way:?}");
        // Under the walls and up past them: around, no leg grazing a corner or an edge.
        let (from, to) = ((10400, 7700), (10400, 6800));
        let way = plan(&areas, from, to, MAP);
        assert!(way.len() > 1 && clear_of(&areas, from, &way), "{way:?}");
        assert!(way.iter().all(|&p| off_edges(p)), "{way:?}");
        // A leg along the shared edge is blocked.
        assert!(areas[1].crosses((10000.0, 7168.0), (10700.0, 7168.0)));
        assert!(areas[0].crosses((9700.0, 7175.0), (10700.0, 7175.0)));
    }

    /// 5-3: a ship 1 off a wall's side (seen live) first takes the way out, straight off the
    /// side, not the leg after it from where it is, which went into the wall for minutes.
    #[test]
    fn from_a_walls_side_the_short_way_out_is_flown_first() {
        use orbiter_protocol::{
            MapAddPOICommand, Message, POIType, POITypeModule, ShapeType, ShipInitializationCommand,
        };
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 93,
            x: 27649,
            y: 6391,
            speed: 340,
            ..Default::default()
        });
        world.apply(
            &Message::MapAddPOICommand(MapAddPOICommand {
                poiId: "Right32".into(),
                poiType: Some(Box::new(POITypeModule {
                    typeValue: POIType::NO_ACCESS,
                })),
                shape: ShapeType::RECTANGLE,
                shapeCoordinates: vec![27136, 3584, 27648, 3584, 27648, 6400, 27136, 6400],
                active: true,
                ..Default::default()
            }),
            0,
        );
        let areas = zones(&world);
        let next = steer(&mut world, &Profile::default(), (20967, 7399), 0).unwrap();
        assert!(
            distance((27649, 6391), next) <= ESCAPE_CLEARANCE + 1.0,
            "{next:?}"
        );
        assert!(free(&areas, as_f(next)), "{next:?}");
        // There, on along the way, clear of the wall.
        world.apply(
            &Message::HeroMoveCommand(orbiter_protocol::HeroMoveCommand {
                x: next.0,
                y: next.1,
            }),
            100,
        );
        let after = steer(&mut world, &Profile::default(), (20967, 7399), 100).unwrap();
        assert_ne!(after, next);
        assert!(
            !areas[0].crosses(as_f(next), as_f(after)),
            "{next:?} -> {after:?}"
        );
    }

    fn clear_of(areas: &[Area], from: (i32, i32), way: &[(i32, i32)]) -> bool {
        let mut at = from;
        for &next in way {
            if areas.iter().any(|a| a.crosses(as_f(at), as_f(next))) {
                return false;
            }
            at = next;
        }
        true
    }

    #[test]
    fn straight_when_nothing_is_in_the_way() {
        let areas = [circle(5000.0, 5000.0, 800.0)];
        assert_eq!(
            plan(&areas, (1000, 1000), (3000, 1000), MAP),
            [(3000, 1000)]
        );
        assert_eq!(plan(&[], (1000, 1000), (9000, 9000), MAP), [(9000, 9000)]);
    }

    #[test]
    fn goes_around_a_station() {
        let areas = [circle(5000.0, 5000.0, 800.0)];
        let way = plan(&areas, (3000, 5000), (7000, 5000), MAP);
        assert!(way.len() > 1, "{way:?}");
        assert_eq!(way.last(), Some(&(7000, 5000)));
        // The way's legs stay out of the circle, give or take the rounding of the points.
        let wider = [circle(5000.0, 5000.0, 790.0)];
        assert!(clear_of(&wider, (3000, 5000), &way), "{way:?}");
    }

    #[test]
    fn goes_around_a_polygon_zone() {
        let zone = Area::Polygon(vec![
            (4000.0, 2000.0),
            (6000.0, 2000.0),
            (6000.0, 8000.0),
            (4000.0, 8000.0),
        ]);
        let way = plan(std::slice::from_ref(&zone), (2000, 5000), (8000, 5000), MAP);
        assert!(way.len() > 1);
        assert!(clear_of(&[zone], (2000, 5000), &way), "{way:?}");
    }

    #[test]
    fn a_destination_inside_becomes_the_nearest_point_outside() {
        let areas = [circle(5000.0, 5000.0, 800.0)];
        let way = plan(&areas, (5000, 2000), (5000, 4900), MAP);
        let end = *way.last().unwrap();
        assert!((end.1 - 4199).abs() <= 2, "{way:?}");
        // From inside, the way out comes first.
        let way = plan(&areas, (5000, 4900), (5000, 1000), MAP);
        assert!(!areas[0].contains(as_f(way[0])));
        assert_eq!(way.last(), Some(&(5000, 1000)));
    }

    #[test]
    fn steers_waypoint_by_waypoint_and_keeps_its_way() {
        use crate::game::world::Station;
        use orbiter_protocol::{Message, ShipInitializationCommand};
        let mut world = with_hero(ShipInitializationCommand {
            x: 3000,
            y: 5000,
            speed: 500,
            clanId: 1,
            ..Default::default()
        });
        world.stations.insert(
            1,
            Station {
                kind: "satellite".into(),
                name: "LTM-HR".into(),
                faction: 3,
                clan_id: 2,
                clan_friend: None,
                available: false,
                instant_repairs: None,
                x: 5000,
                y: 5000,
            },
        );
        let settings = Profile::default();
        let first = steer(&mut world, &settings, (7000, 5000), 0).unwrap();
        assert_ne!(first, (7000, 5000), "around the hostile laser module");
        let planned = world.route.clone().unwrap();
        // The same destination, give or take, keeps the way, ending at the new one.
        steer(&mut world, &settings, (7010, 5000), 100);
        let kept = &world.route.as_ref().unwrap().waypoints;
        let n = planned.waypoints.len();
        assert_eq!(kept[..n - 1], planned.waypoints[..n - 1]);
        assert_eq!(kept[n - 1], (7010, 5000));
        // At the waypoint, on to the next.
        world.apply(
            &Message::HeroMoveCommand(orbiter_protocol::HeroMoveCommand {
                x: first.0,
                y: first.1,
            }),
            200,
        );
        let second = steer(&mut world, &settings, (7010, 5000), 200).unwrap();
        assert_ne!(second, first);

        // Not avoiding CBs, or a module of an allied clan, or one that doesn't shoot: straight.
        world.route = None;
        let mut off = settings.clone();
        off.travel.avoid_cbs = false;
        assert_eq!(
            steer(&mut world, &off, (9000, 5000), 300),
            Some((9000, 5000))
        );
        for (name, friend) in [("LTM-HR", Some(true)), ("HONM-1", None)] {
            world.route = None;
            let station = world.stations.get_mut(&1).unwrap();
            station.name = name.into();
            station.clan_friend = friend;
            assert_eq!(
                steer(&mut world, &settings, (9000, 5000), 400),
                Some((9000, 5000))
            );
        }
    }

    #[test]
    fn mines_only_with_avoid_mines() {
        use orbiter_protocol::{AddMineCommand, Message, ShipInitializationCommand};
        let mut world = with_hero(ShipInitializationCommand {
            x: 1000,
            y: 1000,
            ..Default::default()
        });
        world.apply(
            &Message::AddMineCommand(AddMineCommand {
                hash: "m".into(),
                x: 2000,
                y: 1000,
                typeId: 21,
                ..Default::default()
            }),
            0,
        );
        let on = Profile::default();
        assert_eq!(obstacles(&world, &on), [circle(2000.0, 1000.0, 500.0)]);
        let mut off = on.clone();
        off.travel.avoid_mines = false;
        assert!(obstacles(&world, &off).is_empty());
    }

    #[test]
    fn around_avoided_zones() {
        use crate::api::ZoneGrid;
        use orbiter_protocol::ShipInitializationCommand;
        let world = with_hero(ShipInitializationCommand {
            mapId: 7,
            x: 1000,
            y: 6500,
            ..Default::default()
        });
        let mut profile = Profile::default();
        let mut avoided = ZoneGrid::new(10);
        // A wall down the middle of the map, but for the top and bottom rows.
        avoided.paint((5, 1), (5, 8), true);
        profile.avoided.insert(7, avoided.clone());
        let size = world.size();
        let way = plan(
            &obstacles(&world, &profile),
            (1000, 6500),
            (20000, 6500),
            size,
        );
        assert!(way.len() > 1, "around the wall: {way:?}");
        for p in &way {
            assert!(!avoided.contains(*p, size), "{p:?} is in the wall");
        }
        // Another map's zones are none of this one's business.
        profile.avoided = [(8, avoided)].into();
        assert_eq!(
            plan(
                &obstacles(&world, &profile),
                (1000, 6500),
                (20000, 6500),
                size
            ),
            [(20000, 6500)]
        );
        // How near the hero can get to a point in the wall.
        profile.avoided.insert(7, profile.avoided[&8].clone());
        let areas = obstacles(&world, &profile);
        assert!(closest_distance(&areas, (11550, 6500), size) > 400.0);
        assert!(closest_distance(&areas, (3000, 6500), size) < 1.0);
    }
}
