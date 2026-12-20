//! Locating for the master: an account hunting a mission's NPCs and seeing none posts which it
//! wants ([`Wanted`]); a follower of it whose P.E.T. has the Enemy Locator, with "Locate the
//! master's mission NPCs with the P.E.T." on, puts it on one of them and tells each ping
//! ([`Ping`]); the hunter flies to a fresh one as to its own. Through the hub, so on the game
//! server and map of both only.

use std::time::Duration;

use crate::api::{ModuleKind, Profile};
use crate::game::hub::{Event, Foe, Notes, Post};
use crate::game::world::{Ms, World};

use super::pet::gear::ENEMY_LOCATOR;

/// A ping told is fresh this long (the locator pings every few seconds while it finds the NPC).
pub const PING_FRESH: Duration = Duration::from_secs(20);
/// No ping of the NPC located this long: the next of the master's wanted ones.
const ABSENT: Ms = 8000;

/// The NPCs (by `game.xml` id) a hunter wants and sees none of now.
#[derive(Clone, Debug, PartialEq)]
pub struct Wanted {
    pub npcs: Vec<i32>,
}

impl Post for Wanted {}

/// Where a P.E.T.'s Enemy Locator put an NPC (by `game.xml` id).
#[derive(Clone, Debug, PartialEq)]
pub struct Ping {
    pub npc: i32,
    pub at: (i32, i32),
}

impl Event for Ping {
    const KEEP: Duration = Duration::from_secs(60);
    const MAX: usize = 200;

    fn about(&self) -> Option<&Foe> {
        None
    }

    /// The same account's next ping replaces its last.
    fn renews(&self, _earlier: &Self) -> bool {
        true
    }
}

/// The hunter's side: what it wants posted, or withdrawn.
pub fn post_wanted(npcs: Vec<i32>, notes: &mut Notes) {
    if npcs.is_empty() {
        notes.withdraw::<Wanted>();
    } else {
        notes.post(Wanted { npcs });
    }
}

/// The freshest ping on this map of one of `npcs` another account told.
pub fn fresh_ping(world: &World, npcs: &[i32]) -> Option<(i32, i32)> {
    let view = &world.hub;
    let now = view.now();
    (view.on_map().events::<Ping>())
        .rev()
        .find(|p| npcs.contains(&p.value.npc) && now.since(p.at) < PING_FRESH)
        .map(|p| p.value.at)
}

/// The follower's side.
#[derive(Default)]
pub struct FleetLocator {
    /// The NPC it locates for the master, since when, which of the wanted ones (they're taken in
    /// turn while none is found), and the last ping told (by its time).
    target: Option<i32>,
    since: Ms,
    turn: usize,
    told: Option<Ms>,
}

impl FleetLocator {
    /// The NPC to put the Enemy Locator on for the master: of the master's wanted ones on this
    /// map the locator can find (its list not come yet: any), one in turn, the next once the one
    /// located gave no ping for 8 s.
    pub fn pick(&mut self, world: &World, profile: &Profile, now: Ms) -> Option<i32> {
        let f = &profile.follow;
        if profile.module != ModuleKind::Follow || !f.locate_for_master {
            self.target = None;
            return None;
        }
        let master = if f.follow_group_leader {
            world.group.as_ref().map(|g| g.leader)?
        } else {
            i32::try_from(f.master_id).ok().filter(|&id| id > 0)?
        };
        let Some(wanted) = (world.hub.on_map().others::<Wanted>()).find(|p| p.by.user_id == master)
        else {
            self.target = None;
            return None;
        };
        let can = world.pet.locator_targets.get(&ENEMY_LOCATOR);
        let npcs: Vec<i32> = (wanted.value.npcs.iter())
            .filter(|id| can.is_none_or(|t| t.contains(id)))
            .copied()
            .collect();
        if npcs.is_empty() {
            self.target = None;
            return None;
        }
        let pinged = world.locator.is_some_and(|(_, _, at)| at >= self.since);
        let stale = self.target.is_some_and(|t| !npcs.contains(&t));
        if self.target.is_none() || stale || (!pinged && now >= self.since + ABSENT) {
            if self.target.is_some() && !stale {
                self.turn += 1;
            }
            self.target = Some(npcs[self.turn % npcs.len()]);
            self.since = now;
        }
        self.target
    }

    /// Each new ping of the NPC it locates told.
    pub fn tell(&mut self, world: &World, notes: &mut Notes) {
        let (Some(npc), Some((x, y, at))) = (self.target, world.locator) else {
            return;
        };
        // Only a ping since it was set to this one.
        if at >= self.since && self.told != Some(at) {
            self.told = Some(at);
            notes.tell(Ping { npc, at: (x, y) });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::hub::testing::who;
    use crate::game::hub::{Hub, Stamp};

    const HUNTER: i32 = 1;
    const FOLLOWER: i32 = 2;

    fn follower_profile(on: bool) -> Profile {
        let mut p = Profile {
            module: ModuleKind::Follow,
            ..Profile::default()
        };
        p.follow.follow_group_leader = false;
        p.follow.master_id = HUNTER as u32;
        p.follow.locate_for_master = on;
        p
    }

    /// A world with the hub's view of it.
    fn seeing(hub: crate::game::hub::View) -> World {
        World {
            hub,
            ..World::default()
        }
    }

    #[test]
    fn a_follower_locates_its_masters_wanted_npc_and_the_master_reads_the_ping() {
        let mut hub = Hub::default();
        // The hunter wants Boss Mordon (id 16) or UberMordon (90), sees none.
        let mut notes = Notes::default();
        post_wanted(vec![16, 90], &mut notes);
        hub.exchange(&who("h", "de2", HUNTER, 15), notes, Stamp(0));
        let mut follower =
            seeing(hub.exchange(&who("f", "de2", FOLLOWER, 15), Notes::default(), Stamp(0)));
        // Off, or the locator's list without either: nothing.
        let mut loc = FleetLocator::default();
        assert_eq!(loc.pick(&follower, &follower_profile(false), 0), None);
        let p = follower_profile(true);
        follower
            .pet
            .locator_targets
            .insert(ENEMY_LOCATOR, vec![90, 7]);
        assert_eq!(loc.pick(&follower, &p, 0), Some(90));
        // A ping: told once, not again for the same one.
        follower.locator = Some((5000, 6000, 1000));
        let mut notes = Notes::default();
        loc.tell(&follower, &mut notes);
        loc.tell(&follower, &mut notes);
        assert_eq!(notes.len(), 1);
        hub.exchange(&who("f", "de2", FOLLOWER, 15), notes, Stamp(1000));
        // The hunter: fresh for 20 s, for the NPCs it wants only.
        let mut hunter =
            seeing(hub.exchange(&who("h", "de2", HUNTER, 15), Notes::default(), Stamp(5000)));
        assert_eq!(fresh_ping(&hunter, &[16, 90]), Some((5000, 6000)));
        assert_eq!(fresh_ping(&hunter, &[16]), None);
        hunter.hub = hub.exchange(
            &who("h", "de2", HUNTER, 15),
            Notes::default(),
            Stamp(30_000),
        );
        assert_eq!(fresh_ping(&hunter, &[16, 90]), None);
    }

    #[test]
    fn the_wanted_npcs_are_taken_in_turn_while_none_is_found() {
        let mut hub = Hub::default();
        let mut notes = Notes::default();
        post_wanted(vec![16, 30], &mut notes);
        hub.exchange(&who("h", "de2", HUNTER, 15), notes, Stamp(0));
        let mut world =
            seeing(hub.exchange(&who("f", "de2", FOLLOWER, 15), Notes::default(), Stamp(0)));
        let p = follower_profile(true);
        let mut loc = FleetLocator::default();
        assert_eq!(loc.pick(&world, &p, 0), Some(16));
        assert_eq!(loc.pick(&world, &p, 7000), Some(16));
        // No ping for 8 s: the next, then back to the first.
        assert_eq!(loc.pick(&world, &p, 8000), Some(30));
        assert_eq!(loc.pick(&world, &p, 16_000), Some(16));
        // A ping of the one located: kept, and only that ping told.
        world.locator = Some((100, 200, 17_000));
        assert_eq!(loc.pick(&world, &p, 30_000), Some(16));
        let mut notes = Notes::default();
        loc.tell(&world, &mut notes);
        assert_eq!(notes.len(), 1);
    }

    #[test]
    fn nothing_wanted_by_another_map_or_another_master() {
        let mut hub = Hub::default();
        let mut notes = Notes::default();
        post_wanted(vec![16], &mut notes);
        hub.exchange(&who("h", "de2", HUNTER, 17), notes, Stamp(0));
        let mut world =
            seeing(hub.exchange(&who("f", "de2", FOLLOWER, 15), Notes::default(), Stamp(0)));
        let mut loc = FleetLocator::default();
        assert_eq!(
            loc.pick(&world, &follower_profile(true), 0),
            None,
            "another map"
        );
        let mut p = follower_profile(true);
        p.follow.master_id = 99;
        world.hub = hub.exchange(&who("f", "de2", FOLLOWER, 17), Notes::default(), Stamp(0));
        assert_eq!(loc.pick(&world, &p, 0), None, "not its master");
        assert_eq!(loc.pick(&world, &follower_profile(true), 0), Some(16));
    }
}
