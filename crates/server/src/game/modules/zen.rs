//! The Zen module: the parked module. It stays connected and does nothing, the hero put where it is
//! (no travel), the behaviours ticking beside it; its status a koan, the next every 5 minutes
//! (logged).

use crate::api::Profile;
use crate::game::atlas::Atlas;
use crate::game::bot::{Module, Orders};
use crate::game::world::{Ms, World};

/// A new koan this often.
const KOAN_EVERY: Ms = 300_000;

const KOANS: [&str; 10] = [
    "The ship that does not move cannot be ganked.",
    "Zero credits earned. Zero credits lost. Balance.",
    "The pathfinder found no path, because none was sought.",
    "To orbit nothing is still to orbit.",
    "A bot at rest tends to stay logged in.",
    "The NPC you do not shoot cannot respawn.",
    "Uptime is the only stat that needs no effort.",
    "Somewhere, a rocket is not being fired.",
    "The cargo hold is empty. The cargo hold is at peace.",
    "You have arrived. You were always here.",
];

#[derive(Default)]
pub struct Zen {
    /// When the next koan is due, and which.
    next_at: Ms,
    index: usize,
    status: &'static str,
}

impl Zen {
    pub fn new() -> Self {
        Self {
            status: "Doing nothing.",
            ..Self::default()
        }
    }
}

impl Module for Zen {
    fn tick(&mut self, _world: &World, _profile: &Profile, now: Ms, _orders: &mut Orders) {
        if now >= self.next_at {
            self.next_at = now + KOAN_EVERY;
            self.status = KOANS[self.index];
            tracing::info!("zen: {}", self.status);
            self.index = (self.index + 1) % KOANS.len();
        }
    }

    /// Where it is: no travel to the working map.
    fn travel(&mut self, _: &World, _: &Profile, _: &Atlas, _: Ms) -> Option<u32> {
        None
    }

    fn status(&self, _profile: &Profile) -> Option<String> {
        Some(self.status.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_does_nothing_and_says_a_koan_every_5_minutes() {
        let (world, profile) = (World::default(), Profile::default());
        let mut zen = Zen::new();
        assert_eq!(zen.status(&profile).as_deref(), Some("Doing nothing."));
        let mut orders = Orders::default();
        zen.tick(&world, &profile, 1_000, &mut orders);
        assert_eq!(zen.status(&profile).as_deref(), Some(KOANS[0]));
        zen.tick(&world, &profile, 1_000 + KOAN_EVERY - 1, &mut orders);
        assert_eq!(zen.status(&profile).as_deref(), Some(KOANS[0]));
        zen.tick(&world, &profile, 1_000 + KOAN_EVERY, &mut orders);
        assert_eq!(zen.status(&profile).as_deref(), Some(KOANS[1]));
        assert_eq!(orders, Orders::default());
        let atlas = Atlas::default();
        assert_eq!(zen.travel(&world, &profile, &atlas, 0), None);
    }
}
