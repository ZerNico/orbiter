//! Invoke's map planner: on by its queued respawns, or from a home map with excursions that are
//! back before its spawn; with one map it hunts.

use super::{Blacklight, Boss, IMPULSE};
use crate::api::BlSettings;
use crate::game::company::{BL_MAPS, bl_map};
use crate::game::world::{Ms, World, secs};

impl Blacklight {
    /// Invoke's planner, with no Invoke up and the field fit to leave (Impulse down to the clear
    /// target and enough players staying): without a home, on once enough respawns are queued here
    /// and none is due soon, to the map whose spawn comes first and can be reached; with one, home
    /// when its spawn is due, and from home an excursion whose round trip ends before it.
    pub(super) fn plan_invoke(&mut self, world: &World, s: &BlSettings, map: u32, now: Ms) {
        if self.boss_id.is_some() || self.field.clearing.is_some() {
            return;
        }
        let i = &s.invoke;
        // The learnt trip and kill, else Assumed travel time and Time budget.
        let fallback = secs(i.fallback_travel_s);
        let travel = |from: u32, to: u32| {
            if from == to {
                0
            } else {
                self.learnt
                    .travel
                    .get(&(from, to))
                    .copied()
                    .unwrap_or(fallback)
            }
        };
        let budget =
            |m: u32| (self.learnt.kill.get(&m).copied()).unwrap_or(secs(i.engage_budget_s));
        let margin = secs(i.arrival_margin_s);
        let impulse = self.in_field(world, s, map, &[IMPULSE], now).len();
        let fit = impulse <= i.impulse_clear_target as usize
            && self.players(world, s, map, now) >= i.players_to_leave_behind;
        let visit = s.map.maps_to_visit.clone();
        let reachable = |m: u32, due: Ms| due == 0 || due >= now + travel(map, m) + margin;
        if !i.use_home_map {
            let queued = self.learnt.respawns.get(&map).map_or(0, Vec::len);
            let soonest = self.due(map);
            let later = soonest == 0 || soonest.saturating_sub(now) > secs(i.min_to_next_spawn_s);
            if !(fit && queued >= i.kills_before_map_change as usize && later) {
                return;
            }
            let to = (visit.iter().copied())
                .filter(|&m| m != map && reachable(m, self.due(m)))
                .min_by_key(|&m| self.due(m));
            if let Some(to) = to {
                self.change_map_cloaked(s, to, "rotation", now);
            }
            return;
        }
        let faction = world.faction();
        let Some(home) = self.home(s, faction) else {
            return;
        };
        if map != home {
            let due = self.due(home);
            if due == 0 || now + travel(map, home) + margin >= due {
                self.change_map_cloaked(s, home, "home spawn due", now);
            }
            return;
        }
        let home_due = self.due(home);
        if !fit || home_due == 0 {
            return;
        }
        let fits = |m: u32| {
            let fight = (now + travel(home, m)).max(self.due(m));
            fight + budget(m) + travel(m, home) + margin <= home_due
        };
        let to = (visit.iter().copied())
            .filter(|&m| m != home && fits(m))
            .min_by_key(|&m| self.due(m));
        if let Some(to) = to {
            self.change_map_cloaked(s, to, "round trip fits", now);
        }
    }

    /// Invoke's home map: the company's or the one set, if it's visited, else the first visited.
    pub(super) fn home(&self, s: &BlSettings, faction: i32) -> Option<u32> {
        let visit = &s.map.maps_to_visit;
        let home = if s.invoke.home_map_from_company {
            bl_map(faction)?
        } else {
            s.invoke.home_map
        };
        Some(if visit.contains(&home) {
            home
        } else {
            (BL_MAPS.into_iter().find(|m| visit.contains(m))).unwrap_or(home)
        })
    }

    /// Invoke with "Rotate maps" off or one map to visit hunts: what attacks the ship is fought
    /// too.
    pub(super) fn hunting(&self, s: &BlSettings) -> bool {
        self.boss == Boss::Invoke && (!s.map.rotation || s.map.maps_to_visit.len() <= 1)
    }
}

#[cfg(test)]
mod tests {
    use super::super::testing::*;
    use super::super::*;
    use crate::game::testing::orders_of;

    #[test]
    fn invoke_rotates_on_after_a_kill_and_hunts_with_rotation_off() {
        let mut profile = Profile::default();
        let i = &mut profile.blacklight.invoke;
        (i.use_home_map, i.kills_before_map_change) = (false, 5);
        let mut module = Blacklight::new(Boss::Invoke, 1);
        let mut w = world(308, 3, 9000, 6000);
        module.travel(&w, &profile, &Atlas::known(), 0);
        ship(&mut w, 50, "-=[ Invoke XVI ]=-", true, 9300, 6000);
        orders_of(&mut module, &w, &profile, 0);
        destroy(&mut w, 50);
        orders_of(&mut module, &w, &profile, 1000);
        orders_of(&mut module, &w, &profile, 2000);
        assert_eq!(module.work, Some(308));
        orders_of(&mut module, &w, &profile, 4000);
        assert_eq!(module.work, Some(307));
        let s = &mut profile.blacklight;
        assert!(!module.hunting(s));
        s.map.rotation = false;
        assert!(module.hunting(s));
    }

    #[test]
    fn invoke_plans_with_the_learnt_trip() {
        let mut profile = Profile::default();
        profile.blacklight.invoke.players_to_leave_behind = 0;
        let mut module = Blacklight::new(Boss::Invoke, 1);
        let w = world(307, 3, 9000, 6000);
        module.travel(&w, &profile, &Atlas::known(), 0);
        module.work = Some(307);
        // Home due in 100 s: the assumed 45 s and 20 s margin aren't up yet; a learnt 90 s is.
        module.learnt.respawns.insert(308, vec![100_000]);
        orders_of(&mut module, &w, &profile, 0);
        assert_eq!(module.work, Some(307));
        module.learnt.travel.insert((307, 308), 90_000);
        orders_of(&mut module, &w, &profile, 1000);
        assert_eq!(module.work, Some(308));
    }

    #[test]
    fn invoke_goes_home_and_takes_excursions_that_fit() {
        let mut profile = Profile::default();
        profile.blacklight.invoke.players_to_leave_behind = 0;
        let mut module = Blacklight::new(Boss::Invoke, 1);
        // VRU's home is 3-BL: there first.
        let w = world(307, 3, 9000, 6000);
        assert_eq!(module.travel(&w, &profile, &Atlas::known(), 0), Some(308));
        // Away with no home spawn known: home.
        module.work = Some(307);
        orders_of(&mut module, &w, &profile, 0);
        assert_eq!(module.work, Some(308));
        // At home with its Invoke due in 10 min: 1-BL's due in 2 fits (45 s there, 90 s, 45 s
        // back, 20 s margin).
        let w = world(308, 3, 9000, 6000);
        module.learnt.respawns.insert(308, vec![600_000]);
        module.learnt.respawns.insert(306, vec![120_000]);
        module.learnt.respawns.insert(307, vec![550_000]);
        orders_of(&mut module, &w, &profile, 0);
        assert_eq!(module.work, Some(306));
    }

    #[test]
    fn invoke_without_a_home_waits_for_its_queued_kills() {
        let mut profile = Profile::default();
        let i = &mut profile.blacklight.invoke;
        i.use_home_map = false;
        i.players_to_leave_behind = 0;
        i.kills_before_map_change = 2;
        let mut module = Blacklight::new(Boss::Invoke, 1);
        let w = world(306, 1, 9000, 6000);
        module.travel(&w, &profile, &Atlas::known(), 0);
        module.learnt.respawns.insert(306, vec![200_000]);
        orders_of(&mut module, &w, &profile, 0);
        assert_eq!(module.work, Some(306));
        module.learnt.respawns.insert(306, vec![200_000, 250_000]);
        module.learnt.respawns.insert(308, vec![100_000]);
        orders_of(&mut module, &w, &profile, 0);
        assert_eq!(module.work, Some(307));
    }

    #[test]
    fn invoke_waits_still_in_the_middle_of_its_zone() {
        let mut profile = Profile::default();
        profile.blacklight.map.maps_to_visit = vec![306];
        let mut module = Blacklight::new(Boss::Invoke, 1);
        let w = world(306, 1, CENTRE.0, CENTRE.1);
        module.travel(&w, &profile, &Atlas::known(), 0);
        // On the spot with no zone painted: it stays.
        let moves = (0..40).filter_map(|k| orders_of(&mut module, &w, &profile, k * 2500).move_to);
        assert_eq!(moves.count(), 0);
        // A zone painted on the map: to its middle, and nowhere else.
        let mut zone = crate::api::ZoneGrid::new(10);
        zone.paint((1, 1), (2, 1), true);
        let middle = zone.middle(w.size()).unwrap();
        profile.preferred.insert(306, zone);
        let moves: Vec<_> = (40..80)
            .filter_map(|k| orders_of(&mut module, &w, &profile, k * 2500).move_to)
            .collect();
        assert!(!moves.is_empty() && moves.iter().all(|&at| at == middle));
    }
}
