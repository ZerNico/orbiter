//! Behemoth's drag and kite: an Attend near Behemoth or in a crowd walked out of it, followers
//! kited round a ring.

use super::field::Clearing;
use super::{ATTEND, Blacklight, Boss, RING_STEP, on_map};
use crate::api::BlSettings;
use crate::game::bot::Orders;
use crate::game::geometry::{Nearest, along, bearing, distance, point};
use crate::game::modules::quest::bare;
use crate::game::world::{Ms, Ship, World};

/// Behemoth's drag: NPCs this near an Attend make its crowd; the drag's place picked again this
/// often, tried at these bearings off straight out; a kite ring's place reached this near, then on
/// by this much of the ring.
const CROWD_REACH: f64 = 500.0;
const DRAG_REPICK: Ms = 8000;
const BEARINGS: [f64; 7] = [0.0, 30.0, -30.0, 60.0, -60.0, 90.0, -90.0];
const KITE_REACH: f64 = 200.0;

/// Behemoth's drag: the place walked to, since; the kite ring's centre and angle.
#[derive(Debug, Default)]
pub(super) struct Drag {
    to: Option<((i32, i32), Ms)>,
    kite: Option<((i32, i32), f64)>,
}

impl Blacklight {
    /// Behemoth's drag and kite over the killer's orbit, fighting an Attend: one near Behemoth or
    /// in a crowd, while the field is cleared of Attend, is dragged out: walked off Behemoth to the
    /// drag distance, held while the gap to it is past the follow radius; a crowd nothing follows
    /// yet approached to the pull standoff off its nearest NPC; followers kited round a ring of the
    /// kite radius (0: held at the drag distance). Off a clearing, a crowd following the ship is
    /// kited too.
    pub(super) fn drag(
        &mut self,
        world: &World,
        s: &BlSettings,
        target: Option<i32>,
        now: Ms,
        orders: &mut Orders,
    ) {
        let b = &s.behemoth;
        let (Some(hero), Some(beh)) = (&world.hero, self.boss_ship(world, now)) else {
            self.dragging = Drag::default();
            return;
        };
        let attend = target
            .and_then(|id| world.ships.get(&id))
            .filter(|n| bare(&n.name) == ATTEND);
        let Some(attend) = attend.filter(|_| self.boss == Boss::Behemoth) else {
            self.dragging = Drag::default();
            return;
        };
        let here = hero.motion.at(now);
        let boss = beh.motion.at(now);
        let at = attend.motion.at(now);
        let danger = f64::from(b.behemoth_danger_radius);
        let crowd = |p: (i32, i32), but: i32| {
            (world.ships.values())
                .filter(|n| n.npc && n.user_id != but)
                .filter(|n| distance(n.motion.at(now), p) <= CROWD_REACH)
                .count()
                >= b.crowd_size as usize
        };
        let followers: Vec<&Ship> = (world.ships.values())
            .filter(|n| n.npc && n.fires_at(hero.user_id))
            .collect();
        let near = |list: &[&Ship]| {
            (list.iter())
                .map(|n| distance(here, n.motion.at(now)))
                .fold(f64::INFINITY, f64::min)
        };
        let follow = f64::from(b.attend_follow_radius);
        let dragging = self.field.clearing == Some(Clearing::Attend)
            && (distance(at, boss) < danger || crowd(at, attend.user_id));
        let in_danger = distance(here, boss) < danger || crowd(here, hero.user_id);
        if dragging {
            if in_danger || !followers.is_empty() {
                // Too far ahead: held for it to catch up.
                if distance(here, at).min(near(&followers)) >= follow {
                    orders.move_to = None;
                    self.status = format!("Dragging {} - waiting for it", attend.name);
                    return;
                }
                if !in_danger && b.kite_radius > 0 {
                    self.kite_step(world, s, boss, here, orders);
                    self.status = format!("Kiting {} follower(s)", followers.len());
                    return;
                }
                self.dragging.kite = None;
                orders.move_to = self
                    .drag_place(world, s, boss, here, now)
                    .or(orders.move_to);
                self.status = format!("Dragging {} off Behemoth", attend.name);
                return;
            }
            // Nothing follows yet: up to the crowd's edge, not into it.
            self.dragging.kite = None;
            let edge = (world.ships.values())
                .filter(|n| n.npc && distance(n.motion.at(now), at) <= CROWD_REACH)
                .map(|n| n.motion.at(now))
                .nearest(here, |&p| p)
                .unwrap_or(at);
            orders.move_to = Some(along(edge, here, f64::from(b.pull_standoff)));
            self.status = format!("Pulling {} from the crowd", attend.name);
            return;
        }
        if !in_danger && followers.len() >= b.crowd_size as usize && b.kite_radius > 0 {
            self.kite_step(world, s, boss, here, orders);
            self.status = format!("Kiting {} follower(s)", followers.len());
            return;
        }
        self.dragging = Drag::default();
    }

    /// Where the drag walks to: the drag distance off Behemoth, straight out past the ship or the
    /// first bearing off it that's on the map; kept 8 s.
    fn drag_place(
        &mut self,
        world: &World,
        s: &BlSettings,
        boss: (i32, i32),
        here: (i32, i32),
        now: Ms,
    ) -> Option<(i32, i32)> {
        if let Some((at, since)) = self.dragging.to
            && now < since + DRAG_REPICK
        {
            return Some(at);
        }
        let out = bearing(boss, here);
        let reach = f64::from(s.behemoth.drag_distance);
        let at = (BEARINGS.iter())
            .map(|b| point(boss, out + b.to_radians(), reach))
            .find(|&p| on_map(world, p))?;
        self.dragging.to = Some((at, now));
        Some(at)
    }

    /// The kite ring: round a centre the drag distance and the kite radius off Behemoth, straight
    /// out past the ship, a place on it at a time.
    fn kite_step(
        &mut self,
        world: &World,
        s: &BlSettings,
        boss: (i32, i32),
        here: (i32, i32),
        orders: &mut Orders,
    ) {
        let radius = f64::from(s.behemoth.kite_radius);
        let (centre, mut angle) = *self.dragging.kite.get_or_insert_with(|| {
            let out = bearing(boss, here);
            let centre = point(boss, out, f64::from(s.behemoth.drag_distance) + radius);
            let angle = bearing(centre, here);
            (centre, angle)
        });
        let mut at = point(centre, angle, radius);
        if distance(here, at) <= KITE_REACH {
            angle += RING_STEP;
            at = point(centre, angle, radius);
        }
        self.dragging.kite = Some((centre, angle));
        if on_map(world, at) {
            orders.move_to = Some(at);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::super::*;
    use super::*;

    #[test]
    fn behemoth_drags_an_attend_out_holds_for_it_and_kites_followers() {
        let profile = Profile::default();
        let s = &profile.blacklight;
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        let boss = (10_000, 6_000);
        // The ship by Behemoth, the Attend near it shooting the ship.
        let mut w = world(306, 1, 10_300, 6_000);
        ship(
            &mut w,
            50,
            "-=[ Mindfire Behemoth ]=-",
            true,
            boss.0,
            boss.1,
        );
        ship(&mut w, 60, "-=[ Attend IX ]=-", true, 10_400, 6_000);
        w.ships.get_mut(&60).unwrap().laser_target = Some(1);
        module.field.clearing = Some(Clearing::Attend);
        let mut o = Orders::default();
        module.drag(&w, s, Some(60), 0, &mut o);
        let to = o.move_to.expect("drags");
        assert!((distance(to, boss) - 1400.0).abs() < 2.0);
        assert!(to.0 > boss.0, "straight out past the ship");
        // Too far ahead of it: held.
        let mut w2 = w.clone();
        w2.hero.as_mut().unwrap().motion = crate::game::world::Motion::still(10_000, 7_300);
        let mut o = Orders {
            move_to: Some((1, 1)),
            ..Orders::default()
        };
        module.drag(&w2, s, Some(60), 100, &mut o);
        assert_eq!(o.move_to, None);
        // Out of Behemoth's reach with it following: round the kite ring.
        let mut w3 = w.clone();
        w3.hero.as_mut().unwrap().motion = crate::game::world::Motion::still(11_000, 6_000);
        let mut o = Orders::default();
        module.drag(&w3, s, Some(60), 200, &mut o);
        let (centre, _) = module.dragging.kite.expect("kites");
        assert!((distance(o.move_to.expect("kites"), centre) - 1000.0).abs() < 2.0);
        // Nothing following, out of reach: up to the pull standoff.
        let mut module = Blacklight::new(Boss::Behemoth, 1);
        module.field.clearing = Some(Clearing::Attend);
        w3.ships.get_mut(&60).unwrap().laser_target = None;
        let mut o = Orders::default();
        module.drag(&w3, s, Some(60), 300, &mut o);
        let to = o.move_to.expect("pulls");
        assert!((distance(to, (10_400, 6_000)) - 900.0).abs() < 2.0);
    }
}
