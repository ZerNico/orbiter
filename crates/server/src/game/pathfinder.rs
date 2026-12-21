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
//! A start in a no-access wall or on its edge goes out along the walls' edges, never through one.

use std::collections::{BinaryHeap, HashMap};

use super::world::{Ms, World};
use crate::api::{Profile, ZoneShape};
use crate::game::behaviours::avoid_npcs;
use crate::game::geometry::{Nearest, dist, distance};

/// Points around a circle are this far apart.
const POINT_DISTANCE: f64 = 100.0;
/// And this far outside it.
const MARGIN: f64 = 25.0;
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
/// On a wall's edge within this, not inside it.
const EDGE: f64 = 1.0;
/// The walls whose corners a way out of one goes by: those this near the start.
const WALLS_NEAR: f64 = 3000.0;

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

    fn crosses(&self, a: (f64, f64), b: (f64, f64)) -> bool {
        match self {
            Self::Circle { x, y, r } => segment_distance(a, b, (*x, *y)) <= *r,
            Self::Polygon(points) => {
                self.contains(a)
                    || self.contains(b)
                    || (0..points.len())
                        .any(|i| segments_cross(a, b, points[i], points[(i + 1) % points.len()]))
            }
        }
    }

    /// Whether the way from `a` to `b` goes through its inside, more than along or onto its edge.
    fn enters(&self, a: (f64, f64), b: (f64, f64)) -> bool {
        match self {
            Self::Circle { x, y, r } => segment_distance(a, b, (*x, *y)) < r - EDGE,
            Self::Polygon(points) => {
                // The way cut where it meets an edge, each piece's middle looked at.
                let mut cuts = vec![0.0, 1.0];
                for i in 0..points.len() {
                    let (c, d) = (points[i], points[(i + 1) % points.len()]);
                    cuts.extend(meets(a, b, c, d));
                }
                cuts.sort_by(f64::total_cmp);
                cuts.windows(2).filter(|w| w[1] - w[0] > 1e-9).any(|w| {
                    let t = (w[0] + w[1]) / 2.0;
                    let m = (a.0 + (b.0 - a.0) * t, a.1 + (b.1 - a.1) * t);
                    self.contains(m) && self.edge_distance(m) > EDGE
                })
            }
        }
    }

    fn edge_distance(&self, p: (f64, f64)) -> f64 {
        match self {
            Self::Circle { x, y, r } => ((p.0 - x).hypot(p.1 - y) - r).abs(),
            Self::Polygon(points) => (0..points.len())
                .map(|i| segment_distance(points[i], points[(i + 1) % points.len()], p))
                .fold(f64::INFINITY, f64::min),
        }
    }

    /// The points a way around it goes through, just outside it.
    fn points(&self) -> Vec<(f64, f64)> {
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
            Self::Polygon(points) => {
                // Each corner pushed out from the middle.
                let n = points.len() as f64;
                let (cx, cy) = points
                    .iter()
                    .fold((0.0, 0.0), |(a, b), p| (a + p.0 / n, b + p.1 / n));
                points
                    .iter()
                    .map(|&(x, y)| {
                        let length = (x - cx).hypot(y - cy).max(1.0);
                        (
                            x + (x - cx) / length * MARGIN,
                            y + (y - cy) / length * MARGIN,
                        )
                    })
                    .collect()
            }
        }
    }

    /// The nearest point on its edge to `p`.
    fn to_side(&self, (px, py): (f64, f64)) -> (f64, f64) {
        match self {
            Self::Circle { x, y, r } => {
                let angle = (y - py).atan2(x - px);
                (x - angle.cos() * (r + 1.0), y - angle.sin() * (r + 1.0))
            }
            Self::Polygon(points) => (0..points.len())
                .map(|i| nearest_on_segment((px, py), points[i], points[(i + 1) % points.len()]))
                .nearest_f((px, py), |&p| p)
                .unwrap_or((px, py)),
        }
    }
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
    let goal = fix(areas, (f64::from(to.0), f64::from(to.1)), size);
    if let Some(way) = out_of_walls(areas, start, goal, size) {
        return (round(way), true);
    }
    let free_start = fix(areas, start, size);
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
    nodes.extend(
        areas
            .iter()
            .flat_map(Area::points)
            .filter(|&p| in_map(p) && !areas.iter().any(|a| a.contains(p))),
    );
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

/// The way from a start in a no-access wall or on its edge. A revive or the server's push back
/// leaves a ship there, and the server takes no move through a wall back (seen live: a ship on
/// the edge between two of 5-2's station walls, held for hours by moves out through one). So
/// the way runs along the edges by the walls' own corners, then on as usual. None when the start
/// is clear of every wall, or no such way is found.
fn out_of_walls(
    areas: &[Area],
    start: (f64, f64),
    goal: (f64, f64),
    size: (i32, i32),
) -> Option<Vec<(f64, f64)>> {
    let wall = |a: &&Area| matches!(a, Area::Polygon(_));
    let held: Vec<&Area> = (areas.iter().filter(wall))
        .filter(|a| a.contains(start) || a.edge_distance(start) <= EDGE)
        .collect();
    if held.is_empty() {
        return None;
    }
    // Deep inside one: from the nearest point on its edge.
    let from = (held.iter())
        .find(|a| a.contains(start) && a.edge_distance(start) > EDGE)
        .map_or(start, |a| a.to_side(start));
    let in_map = |(x, y): (f64, f64)| {
        x >= 0.0 && y >= 0.0 && x <= f64::from(size.0) && y <= f64::from(size.1)
    };
    let mut nodes = vec![from, goal];
    for area in areas.iter().filter(wall) {
        if let Area::Polygon(points) = area
            && area.edge_distance(from) <= WALLS_NEAR
        {
            nodes.extend(points.iter().copied().filter(|&p| in_map(p)));
        }
    }
    nodes.extend(
        (areas.iter().flat_map(Area::points))
            .filter(|&p| in_map(p) && !areas.iter().any(|a| a.contains(p))),
    );
    let clear = |a, b| !areas.iter().any(|area| area.enters(a, b));
    let path = astar(&nodes, &clear)?;
    let mut way = Vec::new();
    if dist(start, from) > 5.0 {
        way.push(from);
    }
    way.extend(path.into_iter().skip(1).map(|i| nodes[i]));
    Some(way)
}

/// Where on the way from `a` to `b` (0 to 1) it meets the segment from `c` to `d`: where they
/// cross, else the ends of where they run together.
fn meets(a: (f64, f64), b: (f64, f64), c: (f64, f64), d: (f64, f64)) -> Vec<f64> {
    let cross = |p: (f64, f64), q: (f64, f64)| p.0 * q.1 - p.1 * q.0;
    let (r, s, ac) = (
        (b.0 - a.0, b.1 - a.1),
        (d.0 - c.0, d.1 - c.1),
        (c.0 - a.0, c.1 - a.1),
    );
    let denom = cross(r, s);
    if denom.abs() > 1e-9 {
        let (t, u) = (cross(ac, s) / denom, cross(ac, r) / denom);
        return if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
            vec![t]
        } else {
            vec![]
        };
    }
    let rr = r.0 * r.0 + r.1 * r.1;
    if rr == 0.0 || cross(ac, r).abs() > 1e-6 * rr.sqrt() {
        return vec![];
    }
    let along = |p: (f64, f64)| (((p.0 - a.0) * r.0 + (p.1 - a.1) * r.1) / rr).clamp(0.0, 1.0);
    vec![along(c), along(d)]
}

fn round(way: Vec<(f64, f64)>) -> Vec<(i32, i32)> {
    way.into_iter()
        .map(|(x, y)| (x.round() as i32, y.round() as i32))
        .collect()
}

/// How far `p` is from the nearest point outside every area: how near the hero can get to it.
pub fn closest_distance(areas: &[Area], p: (i32, i32), size: (i32, i32)) -> f64 {
    dist(as_f(p), fix(areas, as_f(p), size))
}

/// `p`, or the nearest point to it outside every area and within the map: the side
/// of the area it's in, else a widening spiral.
fn fix(areas: &[Area], p: (f64, f64), size: (i32, i32)) -> (f64, f64) {
    let (w, h) = (f64::from(size.0), f64::from(size.1));
    let free = |q: (f64, f64)| !areas.iter().any(|a| a.contains(q));
    let mut q = p;
    if let Some(area) = areas.iter().find(|a| a.contains(q)) {
        q = area.to_side(q);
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
        *end = round(vec![fix(&areas, as_f(to), size)])[0];
    }
    while route.waypoints.len() > 1 && distance(here, route.waypoints[0]) <= WP_ARRIVAL_DISTANCE {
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

    /// 5-2's station walls as seen live, a ship held on the edge between two of them.
    #[test]
    fn from_a_walls_edge_the_way_out_runs_along_the_edges_not_through_a_wall() {
        let rect = |x0: f64, y0: f64, x1: f64, y1: f64| {
            Area::Polygon(vec![(x0, y0), (x1, y0), (x1, y1), (x0, y1)])
        };
        let areas = [
            rect(9728.0, 7083.0, 11264.0, 7168.0),
            rect(9728.0, 7168.0, 9984.0, 7324.0),
            rect(9984.0, 7168.0, 10752.0, 7424.0),
            rect(9984.0, 7424.0, 10240.0, 7552.0),
        ];
        for from in [(10287, 7168), (10287, 7140)] {
            let way = plan(&areas, from, (2833, 3535), MAP);
            assert_eq!(way.last(), Some(&(2833, 3535)), "{way:?}");
            let mut at = as_f(from);
            if areas[0].edge_distance(at) > EDGE {
                at = areas[0].to_side(at);
            }
            for &next in &way {
                let next = as_f(next);
                assert!(
                    !areas.iter().any(|a| a.enters(at, next)),
                    "{at:?} to {next:?} in {way:?}"
                );
                at = next;
            }
        }
        // Clear of every wall: planned as before.
        assert_eq!(
            plan(&areas, (5000, 3000), (6000, 3000), MAP),
            [(6000, 3000)]
        );
    }

    #[test]
    fn a_way_through_a_walls_inside_enters_it_one_along_its_edge_does_not() {
        let wall = Area::Polygon(vec![(0.0, 0.0), (100.0, 0.0), (100.0, 100.0), (0.0, 100.0)]);
        assert!(wall.enters((50.0, -10.0), (50.0, 110.0)));
        assert!(wall.enters((50.0, 0.0), (50.0, 50.0)));
        assert!(!wall.enters((-10.0, 0.0), (200.0, 0.0)));
        assert!(!wall.enters((50.0, 0.0), (50.0, -50.0)));
        assert!(!wall.enters((100.0, 0.0), (200.0, 50.0)));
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
