//! Where the jump gates lead.
//!
//! [`KNOWN`] is the gate table: every regular map's gates by position, and where each leads; it
//! agrees with the gates the server sends. A gate it doesn't list, an event's say, is learned by
//! jumping: a jump starts with `JumpInitiatedCommand`, which names the destination of the gate
//! being used, and on the other side the gate nearest to where the ship arrives leads back.
//! Learned gates are saved in the data directory, shared by every account. Routes are the fewest
//! jumps (breadth first).

use std::collections::{BTreeMap, VecDeque};

use serde::{Deserialize, Serialize};

use super::geometry::distance;
use crate::game::company::is_bl_map;

/// A gate on `map` at `x`/`y`, leading to `to`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Gate {
    pub map: u32,
    pub x: i32,
    pub y: i32,
    pub to: u32,
}

/// Two gates this near on a map, on each axis, are the same gate.
const SAME_GATE_BOX: i32 = 500;

/// Gates at `a` and `b` on one map are the same gate.
fn same_gate(a: (i32, i32), b: (i32, i32)) -> bool {
    (a.0 - b.0).abs() < SAME_GATE_BOX && (a.1 - b.1).abs() < SAME_GATE_BOX
}

/// The gate table: map, position, and the map it leads to.
#[rustfmt::skip]
pub const KNOWN: &[(u32, i32, i32, u32)] = &[
    (1, 18500, 11500, 2), // 1-1 → 1-2
    (1, 10500, 6750, 401), // 1-1 → Experiment Zone 1
    (2, 2000, 2000, 1), // 1-2 → 1-1
    (2, 18500, 2000, 3), // 1-2 → 1-3
    (2, 18500, 11500, 4), // 1-2 → 1-4
    (3, 2000, 11500, 2), // 1-3 → 1-2
    (3, 18500, 11500, 4), // 1-3 → 1-4
    (3, 18500, 2000, 7), // 1-3 → 2-3
    (4, 2000, 2000, 2), // 1-4 → 1-2
    (4, 18500, 2000, 3), // 1-4 → 1-3
    (4, 19000, 6000, 13), // 1-4 → 4-1
    (4, 18500, 11500, 12), // 1-4 → 3-4
    (5, 2000, 11500, 6), // 2-1 → 2-2
    (5, 10500, 6750, 401), // 2-1 → Experiment Zone 1
    (6, 2000, 11500, 7), // 2-2 → 2-3
    (6, 18500, 11500, 8), // 2-2 → 2-4
    (6, 18500, 2000, 5), // 2-2 → 2-1
    (7, 2000, 11500, 3), // 2-3 → 1-3
    (7, 18500, 11500, 8), // 2-3 → 2-4
    (7, 18500, 2000, 6), // 2-3 → 2-2
    (8, 2000, 2000, 6), // 2-4 → 2-2
    (8, 18500, 2000, 7), // 2-4 → 2-3
    (8, 2000, 11500, 11), // 2-4 → 3-3
    (8, 10000, 12000, 14), // 2-4 → 4-2
    (9, 2000, 2000, 10), // 3-1 → 3-2
    (9, 10500, 6750, 401), // 3-1 → Experiment Zone 1
    (10, 18500, 2000, 11), // 3-2 → 3-3
    (10, 2000, 2000, 12), // 3-2 → 3-4
    (10, 18500, 11500, 9), // 3-2 → 3-1
    (11, 2000, 2000, 8), // 3-3 → 2-4
    (11, 2000, 11500, 12), // 3-3 → 3-4
    (11, 18500, 11500, 10), // 3-3 → 3-2
    (12, 2000, 2000, 4), // 3-4 → 1-4
    (12, 10000, 1500, 15), // 3-4 → 4-3
    (12, 18500, 2000, 11), // 3-4 → 3-3
    (12, 18500, 11500, 10), // 3-4 → 3-2
    (13, 1500, 6000, 4), // 4-1 → 1-4
    (13, 18500, 2000, 14), // 4-1 → 4-2
    (13, 18500, 11500, 15), // 4-1 → 4-3
    (13, 10500, 6750, 16), // 4-1 → 4-4
    (14, 10000, 1500, 8), // 4-2 → 2-4
    (14, 2000, 11500, 13), // 4-2 → 4-1
    (14, 18500, 11500, 15), // 4-2 → 4-3
    (14, 10500, 6750, 16), // 4-2 → 4-4
    (15, 19000, 6000, 12), // 4-3 → 3-4
    (15, 2000, 2000, 14), // 4-3 → 4-2
    (15, 2000, 11500, 13), // 4-3 → 4-1
    (15, 10500, 6750, 16), // 4-3 → 4-4
    (16, 7000, 13500, 17), // 4-4 → 1-5
    (16, 28000, 1376, 21), // 4-4 → 2-5
    (16, 28000, 25124, 25), // 4-4 → 3-5
    (16, 19200, 13500, 13), // 4-4 → 4-1
    (16, 21900, 11941, 14), // 4-4 → 4-2
    (16, 21900, 14559, 15), // 4-4 → 4-3
    (17, 19000, 6000, 16), // 1-5 → 4-4
    (17, 10000, 12000, 29), // 1-5 → 4-5
    (17, 2000, 2000, 18), // 1-5 → 1-6
    (17, 2000, 11500, 19), // 1-5 → 1-7
    (17, 10500, 6750, 402), // 1-5 → Experiment Zone 2-1
    (18, 18500, 11500, 17), // 1-6 → 1-5
    (18, 2000, 11500, 20), // 1-6 → 1-8
    (19, 2000, 2000, 20), // 1-7 → 1-8
    (19, 18500, 2000, 17), // 1-7 → 1-5
    (20, 18500, 2000, 18), // 1-8 → 1-6
    (20, 18500, 11500, 19), // 1-8 → 1-7
    (20, 11084, 11084, 306), // 1-8 → 1-BL
    (21, 2000, 11500, 16), // 2-5 → 4-4
    (21, 18500, 11500, 29), // 2-5 → 4-5
    (21, 2000, 2000, 22), // 2-5 → 2-6
    (21, 18500, 2000, 23), // 2-5 → 2-7
    (21, 10500, 6750, 403), // 2-5 → Experiment Zone 2-2
    (22, 2000, 11500, 21), // 2-6 → 2-5
    (22, 18500, 2000, 24), // 2-6 → 2-8
    (23, 2000, 11500, 21), // 2-7 → 2-5
    (23, 18500, 2000, 24), // 2-7 → 2-8
    (24, 2000, 11500, 22), // 2-8 → 2-6
    (24, 18500, 11500, 23), // 2-8 → 2-7
    (24, 11084, 11084, 307), // 2-8 → 2-BL
    (25, 2000, 2000, 16), // 3-5 → 4-4
    (25, 16500, 1500, 29), // 3-5 → 4-5
    (25, 2000, 11500, 26), // 3-5 → 3-6
    (25, 18500, 11500, 27), // 3-5 → 3-7
    (25, 10500, 6750, 404), // 3-5 → Experiment Zone 2-3
    (26, 2000, 2000, 25), // 3-6 → 3-5
    (26, 18500, 11500, 28), // 3-6 → 3-8
    (27, 2000, 11500, 25), // 3-7 → 3-5
    (27, 18500, 11500, 28), // 3-7 → 3-8
    (28, 2000, 2000, 27), // 3-8 → 3-7
    (28, 2000, 11500, 26), // 3-8 → 3-6
    (28, 11084, 11084, 308), // 3-8 → 3-BL
    (29, 7000, 13500, 17), // 4-5 → 1-5
    (29, 28000, 1376, 21), // 4-5 → 2-5
    (29, 28000, 25624, 25), // 4-5 → 3-5
    (29, 12200, 13300, 91), // 4-5 → 5-1
    (29, 25000, 6300, 91), // 4-5 → 5-1
    (29, 25000, 20700, 91), // 4-5 → 5-1
    (91, 5200, 6800, 92), // 5-1 → 5-2
    (91, 2900, 13500, 92), // 5-1 → 5-2
    (91, 5200, 20600, 92), // 5-1 → 5-2
    (92, 2800, 3600, 93), // 5-2 → 5-3
    (92, 1300, 6750, 93), // 5-2 → 5-3
    (92, 2800, 10900, 93), // 5-2 → 5-3
    (92, 19300, 1400, 94), // 5-2 → 5-4
    (92, 19300, 3400, 94), // 5-2 → 5-4
    (92, 19300, 5400, 94), // 5-2 → 5-4
    (93, 2000, 9500, 16), // 5-3 → 4-4
    (93, 2000, 13500, 16), // 5-3 → 4-4
    (93, 2000, 17500, 16), // 5-3 → 4-4
    (94, 3000, 2000, 92), // 5-4 → 5-2
    (94, 3000, 3500, 92), // 5-4 → 5-2
    (94, 3000, 5000, 92), // 5-4 → 5-2
    (306, 786, 11458, 20), // 1-BL → 1-8
    (306, 7589, 1456, 307), // 1-BL → 2-BL
    (306, 20072, 11732, 308), // 1-BL → 3-BL
    (307, 9893, 862, 306), // 2-BL → 1-BL
    (307, 593, 5884, 24), // 2-BL → 2-8
    (307, 20377, 7996, 308), // 2-BL → 3-BL
    (308, 1545, 12210, 306), // 3-BL → 1-BL
    (308, 19400, 11854, 307), // 3-BL → 2-BL
    (308, 14027, 3181, 28), // 3-BL → 3-8
];

/// Galaxy gates and other instances: no logging out there, no fleeing into them.
pub const GG_MAPS: [u32; 127] = [
    30, 31, 51, 52, 53, 54, 55, 56, 57, 58, 61, 62, 63, 64, 65, 66, 67, 68, 69, 70, 71, 72, 73, 74,
    75, 76, 77, 78, 200, 203, 223, 225, 226, 227, 228, 229, 230, 231, 232, 233, 234, 235, 236, 300,
    301, 302, 303, 304, 305, 330, 331, 332, 333, 334, 335, 336, 401, 402, 403, 404, 410, 411, 412,
    413, 414, 415, 430, 431, 432, 433, 434, 435, 436, 437, 438, 450, 451, 452, 453, 454, 455, 460,
    461, 462, 463, 464, 465, 466, 467, 468, 469, 470, 471, 472, 473, 474, 475, 476, 477, 478, 479,
    480, 481, 482, 483, 494, 495, 496, 497, 498, 499, 500, 501, 502, 503, 504, 505, 506, 507, 508,
    509, 520, 521, 522, 523, 524, 525,
];

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq, Default)]
pub struct Atlas {
    pub gates: Vec<Gate>,
}

/// Where the known gate on `map` near `x`/`y` leads, by the known table alone.
pub fn known_leads_to(map: u32, x: i32, y: i32) -> Option<u32> {
    (KNOWN.iter())
        .find(|&&(m, gx, gy, _)| m == map && same_gate((gx, gy), (x, y)))
        .map(|&(.., to)| to)
}

/// A scale 1 map's width and height (the server never says).
pub const NORMAL_MAP: (i32, i32) = (21000, 13500);
/// The client's half size maps' (Fiesta Gate, Kristallon Apotheosis, some event and gate maps).
pub const SMALL_MAP: (i32, i32) = (10500, 6750);
/// The client's double size maps' (4-4, 4-5, 5-1, 5-3, 5-4 and some event maps).
pub const LARGE_MAP: (i32, i32) = (42000, 27000);

/// The maps the client draws at another scale than 1, by id, from its `maps-config.xml`
/// (`pnpm proto:update` writes them). Bundled, as the client ships it in its install.
static MAP_SCALES: std::sync::LazyLock<std::collections::HashMap<u32, f64>> =
    std::sync::LazyLock::new(|| {
        serde_json::from_str(include_str!("data/map_scales.json")).expect("the bundled map scales")
    });

/// A map's width and height by its id: the normal size times the client's scale for it.
pub fn map_size(map: u32) -> (i32, i32) {
    let scale = MAP_SCALES.get(&map).copied().unwrap_or(1.0);
    let at = |side: i32| (f64::from(side) * scale).round() as i32;
    (at(NORMAL_MAP.0), at(NORMAL_MAP.1))
}

impl Atlas {
    /// The gate table, and nothing learned yet.
    pub fn known() -> Self {
        Self {
            gates: (KNOWN.iter())
                .map(|&(map, x, y, to)| Gate { map, x, y, to })
                .collect(),
        }
    }

    /// The gates learned by jumping, apart from the known table: what's saved.
    pub fn learned(&self) -> Self {
        let known = Self::known();
        Self {
            gates: (self.gates.iter())
                .filter(|g| !known.gates.contains(g))
                .cloned()
                .collect(),
        }
    }

    /// Notes a gate; `true` if it's news. A gate in the known table stays as the table has it:
    /// learning only adds gates the table lacks.
    pub fn learn(&mut self, gate: Gate) -> bool {
        let same = |g: &Gate| g.map == gate.map && same_gate((g.x, g.y), (gate.x, gate.y));
        let known = |&(map, x, y, _): &(u32, i32, i32, u32)| {
            same(&Gate {
                map,
                x,
                y,
                to: gate.to,
            })
        };
        if KNOWN.iter().any(known) {
            return false;
        }
        match self.gates.iter_mut().find(|g| same(g)) {
            Some(known) if *known == gate => false,
            Some(known) => {
                *known = gate;
                true
            }
            None => {
                self.gates.push(gate);
                true
            }
        }
    }

    /// Whether the portals of `map` are known.
    pub fn knows(&self, map: u32) -> bool {
        self.gates.iter().any(|g| g.map == map)
    }

    /// Where a known gate on `map` near `x`/`y` leads.
    pub fn leads_to(&self, map: u32, x: i32, y: i32) -> Option<u32> {
        self.gates
            .iter()
            .find(|g| g.map == map && same_gate((g.x, g.y), (x, y)))
            .map(|g| g.to)
    }

    /// The gate on `from` that starts the fewest-jumps way to `to`, if one is known.
    #[cfg(test)]
    pub fn next_gate(&self, from: u32, to: u32) -> Option<&Gate> {
        self.route(from, to, None, |_| true)
    }

    /// How many jumps the fewest-jumps way from `from` to `to` takes, through maps `allowed`.
    pub fn jumps_through(
        &self,
        from: u32,
        to: u32,
        allowed: impl Fn(u32) -> bool,
    ) -> Option<usize> {
        self.jumps_by(from, to, |g| allowed(g.to))
    }

    /// As [`Atlas::jumps_through`], through gates `usable`.
    pub fn jumps_by(&self, from: u32, to: u32, usable: impl Fn(&Gate) -> bool) -> Option<usize> {
        let mut jumps = BTreeMap::from([(from, 0)]);
        let mut queue = VecDeque::from([from]);
        while let Some(map) = queue.pop_front() {
            if map == to {
                return Some(jumps[&map]);
            }
            for gate in self.gates.iter().filter(|g| g.map == map) {
                if !jumps.contains_key(&gate.to) && usable(gate) {
                    jumps.insert(gate.to, jumps[&map] + 1);
                    queue.push_back(gate.to);
                }
            }
        }
        None
    }

    /// The gate on `from` that starts the way to `to`, through gates `usable` (its map level and portal filter): the fewest jumps, the one
    /// whose first gate is nearest the hero at `here` among as many; the pirate and lower maps
    /// by way of 4-4 and two fixed ways (see [`via`]), unless the hero is nearer the gate
    /// straight there.
    pub fn route(
        &self,
        from: u32,
        to: u32,
        here: Option<(i32, i32)>,
        usable: impl Fn(&Gate) -> bool,
    ) -> Option<&Gate> {
        if from == to {
            return None;
        }
        if let Some(via) = via(from, to).filter(|&v| v != from && v != to)
            && !self.straight_nearer(from, via, to, here)
            && self.shortest(via, to, None, &usable).is_some()
            && let Some(first) = self.shortest(from, via, here, &usable)
        {
            return Some(first);
        }
        self.shortest(from, to, here, &usable)
    }

    /// Whether a gate on `from` straight to `to` is nearer the hero than any to `via`.
    fn straight_nearer(&self, from: u32, via: u32, to: u32, here: Option<(i32, i32)>) -> bool {
        let Some(here) = here else { return false };
        let nearest = |dest: u32| {
            (self.gates.iter())
                .filter(|g| g.map == from && g.to == dest)
                .map(|g| distance((g.x, g.y), here))
                .fold(f64::INFINITY, f64::min)
        };
        nearest(to) < nearest(via)
    }

    /// The first gate of the cheapest way: a jump costs 1, the first
    /// a little more the farther its gate from the hero (under 1, so it only settles ties);
    /// never through a galaxy gate or the like on the way, only into one asked for or out of
    /// the one the hero is in.
    fn shortest(
        &self,
        from: u32,
        to: u32,
        here: Option<(i32, i32)>,
        usable: impl Fn(&Gate) -> bool,
    ) -> Option<&Gate> {
        let in_gg = GG_MAPS.contains(&from);
        let usable = |g: &Gate| (g.to == to || in_gg || !GG_MAPS.contains(&g.to)) && usable(g);
        let far = |g: &Gate| {
            here.map_or(0.0, |(x, y)| {
                let (dx, dy) = (f64::from(g.x - x), f64::from(g.y - y));
                ((dx * dx + dy * dy) / FIRST_GATE_FAR).min(0.99)
            })
        };
        (self.gates.iter())
            .filter(|g| g.map == from && g.to != from && usable(g))
            .filter_map(|g| {
                let rest = if g.to == to {
                    0
                } else {
                    self.jumps_by(g.to, to, |n| n.to != from && usable(n))?
                };
                Some((g, rest as f64 + 1.0 + far(g)))
            })
            .min_by(|a, b| a.1.total_cmp(&b.1))
            .map(|(g, _)| g)
    }
}

/// The squared distance to the first gate that adds a whole jump.
const FIRST_GATE_FAR: f64 = 6e8;

/// The map the way from `from` to `to` goes by: two fixed ways (1-5 to 1-BL by 1-7, 2-8 to 4-4
/// by 2-6), and 4-4 from x-1 or x-2 to the
/// pirate maps (x-5 to x-8, the BLs) and between 4-1, 4-2 and 4-3.
fn via(from: u32, to: u32) -> Option<u32> {
    let low = |m: u32| matches!(m, 1 | 2 | 5 | 6 | 9 | 10);
    let pirate = |m: u32| matches!(m, 17..=28) || is_bl_map(m);
    let inner = |m: u32| matches!(m, 13..=15);
    match (from, to) {
        (17, 306) => Some(19),
        (24, 16) => Some(22),
        _ if low(from) && pirate(to) => Some(16),
        _ if inner(from) && inner(to) && from != to => Some(16),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn gate(map: u32, x: i32, to: u32) -> Gate {
        Gate { map, x, y: 0, to }
    }

    #[test]
    fn maps_are_sized_by_id() {
        for fiesta in 494..=498 {
            assert_eq!(map_size(fiesta), SMALL_MAP);
        }
        // Kristallon Apotheosis, half size as the client's map config has it.
        for apotheosis in 510..=519 {
            assert_eq!(map_size(apotheosis), SMALL_MAP);
        }
        for small in [81, 101, 121, 229, 455] {
            assert_eq!(map_size(small), SMALL_MAP);
        }
        for large in [16, 29, 91, 93, 94, 430, 445] {
            assert_eq!(map_size(large), LARGE_MAP);
        }
        // 1-1, 5-2, 1-BL, a Galaxy Gate, and 112 (scale 1 in the client).
        for normal in [1, 92, 306, 51, 112] {
            assert_eq!(map_size(normal), NORMAL_MAP);
        }
        // Every known gate lies on its map.
        for &(map, x, y, _) in KNOWN {
            let (w, h) = map_size(map);
            assert!(x <= w && y <= h, "gate at {x}/{y} off map {map}");
        }
    }

    #[test]
    fn knows_the_gate_table() {
        let atlas = Atlas::known();
        // 2-3's gates as the server sends them: to 1-3, 2-4 and 2-2.
        assert_eq!(atlas.leads_to(7, 2000, 11500), Some(3));
        assert_eq!(atlas.leads_to(7, 18500, 11500), Some(8));
        assert_eq!(atlas.leads_to(7, 18500, 2000), Some(6));
        // From 2-3 to 1-1: through 1-3, then 1-2.
        let first = atlas.next_gate(7, 1).unwrap();
        assert_eq!((first.x, first.y, first.to), (2000, 11500, 3));
        // Every gate to a regular map has a way back (the experiment zones are left by their own
        // gates, not in the table).
        let regular = |map: u32| atlas.gates.iter().any(|g| g.map == map);
        for gate in atlas.gates.iter().filter(|g| regular(g.to)) {
            assert!(
                atlas.next_gate(gate.to, gate.map).is_some(),
                "no way back from {} to {}",
                gate.to,
                gate.map
            );
        }
        // Nothing of it is saved as learned, and nothing learned overrides it.
        assert!(atlas.learned().gates.is_empty());
        let mut atlas = atlas;
        let wrong = Gate {
            map: 7,
            x: 2100,
            y: 11400,
            to: 1,
        };
        assert!(!atlas.learn(wrong));
        assert_eq!(atlas.leads_to(7, 2000, 11500), Some(3));
    }

    #[test]
    fn routes_by_the_fewest_jumps() {
        let mut atlas = Atlas::default();
        for g in [
            gate(1, 100, 2),
            gate(2, 100, 1),
            gate(2, 900, 3),
            gate(3, 100, 4),
            gate(1, 5000, 4),
        ] {
            assert!(atlas.learn(g));
        }
        // 1 to 4: one jump through the far gate, not three.
        assert_eq!(atlas.next_gate(1, 4).map(|g| g.x), Some(5000));
        // 2 to 3: the gate there, not back through 1.
        assert_eq!(atlas.next_gate(2, 3).map(|g| g.x), Some(900));
        assert_eq!(atlas.next_gate(4, 1), None);
        assert_eq!(atlas.next_gate(1, 1), None);
        // The same gate again is no news; a different destination replaces it.
        assert!(!atlas.learn(gate(1, 100, 2)));
        assert!(atlas.learn(gate(1, 120, 3)));
        assert_eq!(atlas.leads_to(1, 100, 0), Some(3));
    }

    #[test]
    fn among_as_many_jumps_the_gate_nearest_the_hero() {
        let atlas = Atlas::known();
        // 1-5 to 1-8: by 1-6 (gate at 2000,2000) or 1-7 (2000,11500), two jumps either way.
        let first = |here| atlas.route(17, 20, Some(here), |_| true).map(|g| g.to);
        assert_eq!(first((2500, 10000)), Some(19));
        assert_eq!(first((2500, 3000)), Some(18));
        // Never an extra jump for a nearer gate: 2-2 to 2-1 straight, from beside the 2-3 gate.
        let far = atlas.route(6, 5, Some((2000, 11500)), |_| true);
        assert_eq!(far.map(|g| g.to), Some(5));
    }

    #[test]
    fn by_4_4_and_the_fixed_ways() {
        let atlas = Atlas::known();
        let first = |from, to, here| atlas.route(from, to, Some(here), |_| true).map(|g| g.to);
        // 4-1 to 4-2: through 4-4 from the middle, straight on near the gate there.
        assert_eq!(first(13, 14, (10000, 7000)), Some(16));
        assert_eq!(first(13, 14, (18000, 2500)), Some(14));
        // 1-5 to 1-BL by 1-7, even right at the 1-6 gate; 2-8 to 4-4 by 2-6.
        assert_eq!(first(17, 306, (2000, 2000)), Some(19));
        assert_eq!(first(24, 16, (18500, 11500)), Some(22));
        // 4-4 closed (its level): straight on after all.
        let no_4_4 = |g: &Gate| g.to != 16;
        assert_eq!(
            atlas
                .route(13, 14, Some((10000, 7000)), no_4_4)
                .map(|g| g.to),
            Some(14)
        );
    }

    #[test]
    fn never_through_a_galaxy_gate_on_the_way() {
        let mut atlas = Atlas::default();
        // 1 to 3: through gate map 51 in two jumps, or 2 and 4 in three.
        for g in [
            gate(1, 100, 51),
            gate(51, 100, 3),
            gate(1, 900, 2),
            gate(2, 100, 4),
            gate(4, 100, 3),
        ] {
            atlas.learn(g);
        }
        assert_eq!(atlas.next_gate(1, 3).map(|g| g.to), Some(2));
        // Into it when asked for, and out of it from inside.
        assert_eq!(atlas.next_gate(1, 51).map(|g| g.to), Some(51));
        assert_eq!(atlas.next_gate(51, 3).map(|g| g.to), Some(3));
    }
}
