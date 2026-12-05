//! The Cubikon module, a Kill & Collect: on an x-6 map it waits at the Cubikon spawn corners, in
//! order or where a Cubikon was seen longest ago, and kills the Cubikons, whoever else fights them;
//! while none is up, the NPCs the table kills that come near the corner too. It picks up the
//! Bifenon whatever the box table says, and the table's boxes if asked, near the ship or the
//! corner. The maps, the names and the radii are guesses. Pure, like every module.

use super::KillCollect;
use crate::api::{
    BoxSettings, CubikonCorner, CubikonMap, CubikonRotation, CubikonSettings, NpcFlag, NpcRow,
    Profile,
};
use crate::game::atlas::Atlas;
use crate::game::bot::{Module, Orders};
use crate::game::geometry::distance;
use crate::game::pathfinder;
use crate::game::world::{Ms, Ship, World, map_name};

/// The x-6 maps, by company: 1-6, 2-6, 3-6.
const MAPS: [u32; 3] = [18, 22, 26];
/// A Cubikon's name has this…
const BOSS: &str = "Cubikon";
/// …and the Bifenon it drops this, any case.
const BIFENON: &str = "bifenon";
/// The Bifenon's row in the box table.
const BIFENON_ROW: &str = "Bifenon";
/// At the corner within this.
const AT_CORNER: f64 = 200.0;
/// A Cubikon this near a corner spawned there.
const SPAWN_MATCH: f64 = 1500.0;
/// The table row of a Cubikon the table doesn't have (its priority and range).
const SEED_PRIORITY: i32 = 0;
const SEED_RADIUS: u32 = 600;

const CORNERS: [CubikonCorner; 4] = [
    CubikonCorner::TopLeft,
    CubikonCorner::TopRight,
    CubikonCorner::BottomRight,
    CubikonCorner::BottomLeft,
];

fn is_cubikon(ship: &Ship) -> bool {
    ship.npc && ship.name.contains(BOSS)
}

fn index(corner: CubikonCorner) -> usize {
    CORNERS.iter().position(|&c| c == corner).unwrap_or(0)
}

/// "top left", as the status says it.
fn label(corner: Option<CubikonCorner>) -> &'static str {
    match corner {
        None => "no corner",
        Some(CubikonCorner::TopLeft) => "top left",
        Some(CubikonCorner::TopRight) => "top right",
        Some(CubikonCorner::BottomRight) => "bottom right",
        Some(CubikonCorner::BottomLeft) => "bottom left",
    }
}

fn position(s: &CubikonSettings, corner: CubikonCorner) -> (i32, i32) {
    let c = &s.corners;
    match corner {
        CubikonCorner::TopLeft => (c.top_left_x, c.top_left_y),
        CubikonCorner::TopRight => (c.top_right_x, c.top_right_y),
        CubikonCorner::BottomRight => (c.bottom_right_x, c.bottom_right_y),
        CubikonCorner::BottomLeft => (c.bottom_left_x, c.bottom_left_y),
    }
}

/// The corners in their slots, each once, none skipped (`order`).
fn order(s: &CubikonSettings) -> Vec<CubikonCorner> {
    let mut list = Vec::new();
    for c in [
        s.first_corner,
        s.second_corner,
        s.third_corner,
        s.fourth_corner,
    ]
    .into_iter()
    .flatten()
    {
        if !list.contains(&c) {
            list.push(c);
        }
    }
    list
}

/// The corner a Cubikon at `at` spawned at: the nearest within the match radius, of all four.
fn nearest_corner(s: &CubikonSettings, at: (i32, i32)) -> Option<CubikonCorner> {
    CORNERS
        .into_iter()
        .map(|c| (c, distance(position(s, c), at)))
        .filter(|&(_, d)| d <= SPAWN_MATCH)
        .min_by(|a, b| a.1.total_cmp(&b.1))
        .map(|(c, _)| c)
}

/// The map to hunt on: the company's x-6 or the one chosen; none for the working map (or a company
/// not known yet).
fn wanted_map(s: &CubikonSettings, faction: i32) -> Option<u32> {
    let faction = match s.map {
        CubikonMap::WorkingMap => return None,
        CubikonMap::OwnFaction => faction,
        CubikonMap::Map1_6 => 1,
        CubikonMap::Map2_6 => 2,
        CubikonMap::Map3_6 => 3,
    };
    usize::try_from(faction - 1)
        .ok()
        .and_then(|i| MAPS.get(i).copied())
}

/// The rows it works with: a Cubikon row as made for one seen kills, with its maps; every Cubikon
/// is fought whoever else does (a row the user changed lacking that is made to kill it).
fn cubikon_row(_: &Profile, ship: &Ship, table: Option<&NpcRow>) -> NpcRow {
    let mut row = table.cloned().unwrap_or_default();
    if !is_cubikon(ship) {
        return row;
    }
    let untouched = NpcRow {
        maps: row.maps.clone(),
        ..NpcRow::default()
    };
    if row == untouched {
        row.kill = true;
        row.radius = SEED_RADIUS;
        row.priority = SEED_PRIORITY;
    }
    let flags = [NpcFlag::IgnoreOwnership, NpcFlag::IgnoreAttacked];
    if flags.iter().any(|f| !row.flags.contains(f)) {
        row.kill = true;
        row.flags.retain(|f| !flags.contains(f));
        row.flags.extend(flags);
    }
    for map in MAPS {
        if !row.maps.contains(&map) {
            row.maps.push(map);
        }
    }
    row.maps.sort_unstable();
    row
}

/// The box rows it works with: the Bifenon collected whatever the box table says.
fn cubikon_box(profile: &Profile, kind: &str, table: Option<&BoxSettings>) -> Option<BoxSettings> {
    let row = table.copied();
    if kind != BIFENON_ROW || !profile.cubikon.collect_bifenon {
        return row;
    }
    Some(BoxSettings {
        collect: true,
        ..row.unwrap_or_default()
    })
}

pub struct Cubikon {
    kill: KillCollect,
    /// On the map it hunts on, the corner waited at, and whether a Cubikon is up.
    on_map: bool,
    corner: Option<CubikonCorner>,
    cubikon_up: bool,
    /// Where it is in the order, and when a Cubikon was last seen at each corner.
    order_pos: usize,
    last_seen: [Ms; 4],
    /// The last Cubikon it went for.
    last_cubikon: Option<i32>,
    status: String,
}

impl Cubikon {
    pub fn new(seed: u64) -> Self {
        Self {
            kill: {
                let mut kill = KillCollect::new(seed);
                kill.host(Some(Box::new(cubikon_row)), Some(Box::new(cubikon_box)));
                kill
            },
            on_map: false,
            corner: None,
            cubikon_up: false,
            order_pos: 0,
            last_seen: [0; 4],
            last_cubikon: None,
            status: "Starting".into(),
        }
    }

    /// The corner to wait at.
    fn current_corner(&self, s: &CubikonSettings) -> Option<CubikonCorner> {
        let order = order(s);
        if order.is_empty() {
            return None;
        }
        if s.rotation == CubikonRotation::LongestUnseen {
            let mut best: Option<CubikonCorner> = None;
            for c in order {
                if best.is_none_or(|b| self.last_seen[index(c)] < self.last_seen[index(b)]) {
                    best = Some(c);
                }
            }
            return best;
        }
        Some(order[self.order_pos % order.len()])
    }

    /// On to the corner after `from`, or after the current one.
    fn move_on_from(&mut self, s: &CubikonSettings, from: Option<CubikonCorner>) {
        let order = order(s);
        if order.is_empty() {
            return;
        }
        let at = from
            .and_then(|c| order.iter().position(|&o| o == c))
            .unwrap_or(self.order_pos % order.len());
        self.order_pos = (at + 1) % order.len();
    }

    /// How far `at` is from the corner waited at.
    fn off_corner(&self, s: &CubikonSettings, at: (i32, i32)) -> f64 {
        self.corner
            .map_or(f64::INFINITY, |c| distance(position(s, c), at))
    }

    /// Not to fight: everything off the map; never a Cubikon; the rest while a Cubikon is up,
    /// without "Kill NPCs near the corner", or farther than `radius` from the corner.
    fn vetoed(&self, s: &CubikonSettings, ship: &Ship, radius: f64, now: Ms) -> bool {
        if !self.on_map {
            return true;
        }
        if is_cubikon(ship) {
            return false;
        }
        self.cubikon_up || !s.kill_near_corner || self.off_corner(s, ship.motion.at(now)) > radius
    }

    /// The NPCs not to fight now: a new one past the attack radius, the one fought past the drop
    /// radius (at least the attack radius).
    fn skip(&self, world: &World, s: &CubikonSettings, now: Ms) -> Vec<i32> {
        let current = self.kill.target();
        let attack = f64::from(s.attack_radius);
        let drop = f64::from(s.drop_radius.max(s.attack_radius));
        (world.ships.values())
            .filter(|ship| ship.npc)
            .filter(|ship| {
                let radius = if Some(ship.user_id) == current {
                    drop
                } else {
                    attack
                };
                self.vetoed(s, ship, radius, now)
            })
            .map(|ship| ship.user_id)
            .collect()
    }

    /// The boxes not to collect now: all off the map; else those it doesn't want (the Bifenon, the
    /// table's with "Collect other boxes") or that are neither near the ship nor near the corner.
    fn skip_boxes(&self, world: &World, s: &CubikonSettings, now: Ms) -> Vec<String> {
        let here = world.hero_at(now);
        let radius = f64::from(s.collect_radius);
        (world.entities.values())
            .filter(|e| {
                let at = (e.x, e.y);
                let bifenon = e.detail.to_lowercase().contains(BIFENON);
                let wanted = s.collect_boxes || (s.collect_bifenon && bifenon);
                let near = here.is_some_and(|h| distance(h, at) <= radius)
                    || self.off_corner(s, at) <= radius;
                !(self.on_map && wanted && near)
            })
            .map(|e| e.hash.clone())
            .collect()
    }

    /// Nothing to fight or collect: to the corner, and wait there.
    fn idle(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let Some(corner) = self.corner else {
            self.status = "No corner selected".into();
            return;
        };
        let Some(hero) = &world.hero else { return };
        orders.mode = Some(profile.configs.roam);
        let at = position(&profile.cubikon, corner);
        if distance(hero.motion.at(now), at) > AT_CORNER {
            orders.move_to = Some(at);
            self.status = format!("Moving to {}", label(Some(corner)));
        } else {
            self.status = format!("Waiting for a Cubikon at {}", label(Some(corner)));
        }
    }
}

impl Module for Cubikon {
    /// The x-6 to hunt on, else the working map.
    fn travel(&mut self, world: &World, profile: &Profile, _: &Atlas, _: Ms) -> Option<u32> {
        let faction = world.faction();
        wanted_map(&profile.cubikon, faction).or(profile.working_map)
    }

    fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let s = &profile.cubikon;
        let (Some(map), Some(hero)) = (world.map_id, &world.hero) else {
            self.status = "Waiting for the map".into();
            return;
        };
        let wanted = wanted_map(s, hero.faction);
        self.on_map = MAPS.contains(&map) && wanted.is_none_or(|w| w == map);
        if !self.on_map {
            self.cubikon_up = false;
            // Nothing fought or collected, but on the move (a ship standing still is kicked).
            self.kill.skip(self.skip(world, s, now));
            self.kill.skip_boxes(self.skip_boxes(world, s, now));
            self.kill.tick(world, profile, now, orders);
            self.status = match wanted {
                Some(w) => format!("Travelling to {}", map_name(w)),
                None => format!(
                    "Not on an x-6 map - the working map is {}",
                    profile.working_map.map_or("unset".into(), map_name)
                ),
            };
            return;
        }
        // Where Cubikons are seen.
        for ship in world.ships.values().filter(|s| is_cubikon(s)) {
            if let Some(c) = nearest_corner(s, ship.motion.at(now)) {
                self.last_seen[index(c)] = now;
            }
        }
        self.corner = self.current_corner(s);
        // A Cubikon up: one the NPC killer fights or would.
        let current = self.kill.target();
        let areas = pathfinder::obstacles(world, profile);
        self.cubikon_up = (world.ships.values()).any(|ship| {
            is_cubikon(ship)
                && (Some(ship.user_id) == current
                    || self.kill.eligible(world, profile, ship, &areas, now))
        });
        self.kill.skip(self.skip(world, s, now));
        self.kill.skip_boxes(self.skip_boxes(world, s, now));
        let idle = !self.kill.busy(world, profile, &areas, now);
        if idle {
            self.idle(world, profile, now, orders);
        } else {
            self.kill.step(world, profile, &areas, now, orders);
        }
        // A new Cubikon fought: on to the corner after its own.
        let target = (self.kill.target()).and_then(|id| world.ships.get(&id));
        if let Some(npc) = target.filter(|t| is_cubikon(t))
            && self.last_cubikon != Some(npc.user_id)
        {
            self.last_cubikon = Some(npc.user_id);
            let from = nearest_corner(s, npc.motion.at(now));
            self.move_on_from(s, from);
        }
        if let Some(npc) = target {
            self.status = if is_cubikon(npc) {
                let hp = npc.hp_note();
                format!("Killing {}{hp}", npc.name)
            } else {
                format!("Killing {} near {}", npc.name, label(self.corner))
            };
        } else if !idle {
            self.status = "Collecting".into();
        }
    }

    fn status(&self, _: &Profile) -> Option<String> {
        Some(self.status.clone())
    }

    fn joined(&mut self) {
        self.last_cubikon = None;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{self, orders_of, with_hero};
    use orbiter_protocol::{
        AddOreCommand, Message, OreType, OreTypeModule, ShipInitializationCommand,
    };

    fn world(map: i32, x: i32, y: i32) -> World {
        with_hero(ShipInitializationCommand {
            userId: 1,
            mapId: map,
            factionId: 1,
            x,
            y,
            speed: 500,
            ..Default::default()
        })
    }

    fn npc(world: &mut World, id: i32, name: &str, x: i32, y: i32) {
        testing::npc(world, id, name, (x, y));
    }

    #[test]
    fn hunts_on_the_companys_x_6_or_the_working_map() {
        let mut profile = Profile::default();
        let mut module = Cubikon::new(1);
        let w = world(1, 5000, 5000);
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), Some(18));
        // Off its map (one travel can't reach), it roams, fighting nothing.
        let o = orders_of(&mut module, &w, &profile, 0);
        assert!(o.move_to.is_some() && o.select.is_none() && o.collect.is_none());
        assert_eq!(module.status, "Travelling to 1-6");
        profile.cubikon.map = CubikonMap::Map3_6;
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), Some(26));
        // The working map: any x-6 counts, none other.
        profile.cubikon.map = CubikonMap::WorkingMap;
        profile.working_map = Some(22);
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), Some(22));
        profile.working_map = None;
        orders_of(&mut module, &w, &profile, 0);
        assert_eq!(
            module.status,
            "Not on an x-6 map - the working map is unset"
        );
        let w = world(26, 7500, 4000);
        orders_of(&mut module, &w, &profile, 0);
        assert!(module.on_map);
    }

    #[test]
    fn waits_at_the_corner_and_moves_on_after_each_cubikon() {
        let profile = Profile::default();
        let mut module = Cubikon::new(1);
        // Away from the first corner: to it.
        let mut w = world(18, 5000, 5000);
        let orders = orders_of(&mut module, &w, &profile, 0);
        assert_eq!(orders.move_to, Some((7500, 4000)));
        assert_eq!(module.status, "Moving to top left");
        let mut at = world(18, 7500, 4000);
        orders_of(&mut module, &at, &profile, 0);
        assert_eq!(module.status, "Waiting for a Cubikon at top left");
        // A Cubikon at the top left, fought: the top right next.
        npc(&mut at, 9, "-=[ Cubikon ]=-", 7600, 4100);
        let orders = orders_of(&mut module, &at, &profile, 0);
        assert_eq!(orders.fire.map(|f| f.target), Some(9));
        assert!(module.status.starts_with("Killing -=[ Cubikon ]=-"));
        assert_eq!(
            module.current_corner(&profile.cubikon),
            Some(CubikonCorner::TopRight)
        );
        // The same Cubikon again doesn't move it on.
        orders_of(&mut module, &at, &profile, 1000);
        assert_eq!(
            module.current_corner(&profile.cubikon),
            Some(CubikonCorner::TopRight)
        );
        // Gone: to the top right.
        w.ships.clear();
        assert_eq!(
            orders_of(&mut module, &w, &profile, 2000).move_to,
            Some((13500, 4000))
        );
    }

    #[test]
    fn order_skips_none_and_repeats_and_longest_unseen_picks_the_oldest() {
        let mut s = CubikonSettings {
            second_corner: None,
            third_corner: Some(CubikonCorner::TopLeft),
            ..CubikonSettings::default()
        };
        assert_eq!(
            order(&s),
            [CubikonCorner::TopLeft, CubikonCorner::BottomLeft]
        );
        let mut module = Cubikon::new(1);
        module.move_on_from(&s, Some(CubikonCorner::BottomLeft));
        assert_eq!(module.current_corner(&s), Some(CubikonCorner::TopLeft));
        // A corner not in the order: the one after the current.
        module.move_on_from(&s, Some(CubikonCorner::TopRight));
        assert_eq!(module.current_corner(&s), Some(CubikonCorner::BottomLeft));
        s.rotation = CubikonRotation::LongestUnseen;
        module.last_seen = [5, 0, 0, 9];
        assert_eq!(module.current_corner(&s), Some(CubikonCorner::TopLeft));
        assert_eq!(
            nearest_corner(&s, (13000, 7500)),
            Some(CubikonCorner::BottomRight)
        );
        assert_eq!(nearest_corner(&s, (10500, 6000)), None);
        s.first_corner = None;
        s.third_corner = None;
        s.fourth_corner = None;
        let mut module = Cubikon::new(1);
        let w = world(18, 5000, 5000);
        let profile = Profile {
            cubikon: s,
            ..Profile::default()
        };
        assert!(orders_of(&mut module, &w, &profile, 0).move_to.is_none());
        assert_eq!(module.status, "No corner selected");
    }

    #[test]
    fn kills_npcs_near_the_corner_only_while_no_cubikon_is_up() {
        let mut profile = Profile::default();
        profile.npc_killer.npcs.insert(
            "Protegit".into(),
            NpcRow {
                kill: true,
                ..NpcRow::default()
            },
        );
        let mut module = Cubikon::new(1);
        let mut w = world(18, 7500, 4000);
        // One 400 from the corner is fought, one 900 away isn't.
        npc(&mut w, 5, "Protegit", 7900, 4000);
        npc(&mut w, 6, "Protegit", 8400, 4000);
        orders_of(&mut module, &w, &profile, 0);
        assert_eq!(module.kill.target(), Some(5));
        assert_eq!(module.status, "Killing Protegit near top left");
        assert!(module.skip(&w, &profile.cubikon, 0).contains(&6));
        // Drifting to 600: kept (drop radius 700); a new one there wouldn't be picked.
        npc(&mut w, 5, "Protegit", 8100, 4000);
        let skip = module.skip(&w, &profile.cubikon, 0);
        assert!(!skip.contains(&5));
        // A Cubikon up: the Protegit given up, the Cubikon picked at once.
        npc(&mut w, 9, "-=[ Cubikon ]=-", 7600, 4100);
        orders_of(&mut module, &w, &profile, 10_000);
        assert!(module.cubikon_up);
        assert_eq!(module.kill.target(), Some(9));
        // Without "Kill NPCs near the corner", the others are left.
        w.ships.remove(&9);
        profile.cubikon.kill_near_corner = false;
        module.cubikon_up = false;
        assert!(module.skip(&w, &profile.cubikon, 20_000).contains(&5));
    }

    #[test]
    fn collects_the_bifenon_near_the_ship_or_the_corner() {
        let mut profile = Profile::default();
        let mut module = Cubikon::new(1);
        let mut w = world(18, 7500, 4000);
        let ore = |w: &mut World, hash: &str, x: i32, kind| {
            w.apply(
                &Message::AddOreCommand(AddOreCommand {
                    hash: hash.into(),
                    x,
                    y: 4000,
                    oreType: Some(Box::new(OreTypeModule { typeValue: kind })),
                }),
                0,
            )
        };
        ore(&mut w, "near", 8000, OreType::BIFENON);
        ore(&mut w, "far", 12000, OreType::BIFENON);
        ore(&mut w, "prom", 8000, OreType::PROMETIUM);
        orders_of(&mut module, &w, &profile, 0);
        let skip = module.skip_boxes(&w, &profile.cubikon, 0);
        assert!(!skip.contains(&"near".to_string()));
        assert!(skip.contains(&"far".to_string()));
        assert!(skip.contains(&"prom".to_string()));
        let bifenon = profile.collect.boxes.get(BIFENON_ROW);
        assert!(cubikon_box(&profile, BIFENON_ROW, bifenon).is_some_and(|b| b.collect));
        profile.cubikon.collect_boxes = true;
        assert!(
            !module
                .skip_boxes(&w, &profile.cubikon, 0)
                .contains(&"prom".to_string())
        );
        profile.cubikon.collect_bifenon = false;
        profile.cubikon.collect_boxes = false;
        assert!(
            module
                .skip_boxes(&w, &profile.cubikon, 0)
                .contains(&"near".to_string())
        );
    }
}
