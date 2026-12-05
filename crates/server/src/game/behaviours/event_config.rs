//! Event Config Changer: when the NPC event, the Agatus
//! event or the world boss starts or ends, the account runs on that entry's profile for it, not
//! saved: only on the change, only when it's safe (alive, not in a galaxy gate, not firing, not
//! repairing). Several changes at once: the last of NPC, Agatus, world boss wins.

use crate::api::{EventEntry, Profile, named};
use crate::game::bot::{FleetAsk, Orders};
use crate::game::requests;
use crate::game::world::{Ms, World, due};

/// The world boss's info asked for this often until it comes.
const BOSS_ASK_GAP: Ms = 30_000;
const BOSS_WINDOW: &str = "publicWorldBoss";

/// What a running Auto Rotation plan asks of it.
#[derive(Clone, Copy, Debug, Default)]
pub struct RotationHold {
    /// A rule is on: this does nothing.
    pub quiet: bool,
    /// A world boss rule is on: the boss's info is asked for all the same.
    pub boss: bool,
}

#[derive(Default)]
pub struct EventConfigChanger {
    was_npc: bool,
    was_agatus: bool,
    was_boss: bool,
    boss_asked_at: Option<Ms>,
    /// The world boss window opened on this connection (its button toggles it).
    boss_window: bool,
    /// Quiet for a running Auto Rotation plan.
    quiet: bool,
}

impl EventConfigChanger {
    /// A new connection: the world boss asked for afresh (what it knew of the events stays).
    pub fn joined(&mut self) {
        (self.boss_asked_at, self.boss_window) = (None, false);
    }

    /// `repairing`: the safety has the ship. Turning quiet, a profile it switched to goes.
    #[allow(clippy::too_many_arguments)]
    pub fn tick(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        repairing: bool,
        RotationHold { quiet, boss }: RotationHold,
        orders: &mut Orders,
        ask: &mut Vec<FleetAsk>,
    ) {
        if quiet && !self.quiet {
            ask.push(FleetAsk::ProfileBack);
        }
        self.quiet = quiet;
        let s = &profile.behaviours.event_config;
        let on = s.enabled && !quiet;
        if !on && !boss {
            return;
        }
        let in_gate = world.in_galaxy_gate();
        if world.hero.is_none()
            || world.death.is_some()
            || in_gate
            || world.attacking.is_some()
            || repairing
        {
            return;
        }
        if (on && s.world_boss.enabled || boss)
            && !world.boss.raid_info
            && world.features.get(BOSS_WINDOW) == Some(&true)
            && due(self.boss_asked_at, BOSS_ASK_GAP, now)
        {
            self.boss_asked_at = Some(now);
            if !self.boss_window {
                self.boss_window = true;
                orders.windows.push(BOSS_WINDOW);
            }
            orders.request(requests::boss_info());
        }
        if !on {
            return;
        }
        let mut chosen = None;
        let mut edge = |entry: &EventEntry, on: bool, was: &mut bool| {
            if entry.enabled && on != *was {
                *was = on;
                let to = if on {
                    &entry.profile_active
                } else {
                    &entry.profile_inactive
                };
                if let Some(to) = named(to) {
                    chosen = Some(to.to_owned());
                }
            }
        };
        // An event the server hasn't said anything about yet on this connection is no change.
        if world.npc_event.is_some() {
            edge(&s.npc, World::event_on(world.npc_event), &mut self.was_npc);
        }
        if world.agatus_event.is_some() {
            let on = World::event_on(world.agatus_event);
            edge(&s.agatus, on, &mut self.was_agatus);
        }
        if world.features.contains_key(BOSS_WINDOW) {
            edge(&s.world_boss, world.boss_on(now), &mut self.was_boss);
        }
        if let Some(to) = chosen {
            tracing::info!("event config changer: switching to profile {to}");
            ask.push(FleetAsk::Profile(to));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;
    use orbiter_protocol::{ShipInitializationCommand, WindowType};

    #[test]
    fn switches_when_an_event_starts_and_ends_but_not_while_firing() {
        let mut profile = Profile::default();
        let s = &mut profile.behaviours.event_config;
        s.enabled = true;
        s.npc = EventEntry {
            enabled: true,
            profile_active: Some("event".into()),
            profile_inactive: Some("farm".into()),
        };
        let mut world = with_hero(ShipInitializationCommand {
            userId: 1,
            ..Default::default()
        });
        let mut changer = EventConfigChanger::default();
        let mut tick = |world: &World, now| {
            let (mut orders, mut ask) = (Orders::default(), Vec::new());
            changer.tick(
                world,
                &profile,
                now,
                false,
                RotationHold::default(),
                &mut orders,
                &mut ask,
            );
            ask.pop()
        };
        // Nothing on at the start: no switch.
        assert_eq!(tick(&world, 0), None);
        // The event starts while firing: the switch waits.
        world.npc_event = Some((WindowType::STANDARD, 600));
        world.attacking = Some(9);
        assert_eq!(tick(&world, 1000), None);
        world.attacking = None;
        assert_eq!(tick(&world, 2000), Some(FleetAsk::Profile("event".into())));
        assert_eq!(tick(&world, 3000), None);
        // It ends: back.
        world.npc_event = Some((WindowType::STANDARD, 0));
        assert_eq!(tick(&world, 4000), Some(FleetAsk::Profile("farm".into())));
        // A running Auto Rotation plan with a rule on: quiet.
        world.npc_event = Some((WindowType::STANDARD, 600));
        let (mut orders, mut ask) = (Orders::default(), Vec::new());
        changer.tick(
            &world,
            &profile,
            5000,
            false,
            RotationHold {
                quiet: true,
                boss: false,
            },
            &mut orders,
            &mut ask,
        );
        assert_eq!(ask, vec![FleetAsk::ProfileBack]);
        ask.clear();
        changer.tick(
            &world,
            &profile,
            6000,
            false,
            RotationHold {
                quiet: true,
                boss: false,
            },
            &mut orders,
            &mut ask,
        );
        assert_eq!(ask, vec![]);
    }
}
