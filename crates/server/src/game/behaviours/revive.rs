//! Coming back after the ship is destroyed: the kill screen's way back the profile chooses (or the
//! next best), once its cooldown allows; at the base instead after dying again and again elsewhere;
//! a wait before going on; and, if asked, an instant repair at the base's repair dock. Pure, like
//! the module: the world and the time in, orders out.

use orbiter_protocol::OptionType;

use crate::api::{Profile, ReviveLocation};
use crate::game::bot::Orders;
use crate::game::world::{Ms, World, secs};

/// The kill screen is answered this long after the death at the soonest…
const REVIVE_DELAY: Ms = 5000;
/// …or this long when it offered nothing yet…
const OPTIONS_WAIT: Ms = 8000;
/// …and asked again at most this often.
const REVIVE_RETRY: Ms = 10_000;
/// A cooldown this short is waited out; a longer one takes the basic repair.
const MAX_COOLDOWN_WAIT: Ms = 120_000;
/// Deaths after a revive away from the base count as in a row within this.
const TRAP_WINDOW: Ms = 180_000;
/// Still no hull this long after the death, it starts over.
const REVIVE_GIVE_UP: Ms = 60_000;
/// An instant repair is for a revive within this…
const INSTANT_REPAIR_WINDOW: Ms = 30_000;
/// …and a hull below this share.
const INSTANT_REPAIR_MAX_HP: f64 = 0.25;

#[derive(Default)]
pub struct Revive {
    /// Destroyed, since then.
    dead_since: Option<Ms>,
    last_try: Option<Ms>,
    /// Deaths in a row since a revive away from the base.
    deaths: u32,
    /// The last way back asked for, and when.
    last_sent: Option<(ReviveLocation, Ms)>,
    /// Revived: nothing goes on before then.
    resume_at: Option<Ms>,
    /// An instant repair to do, and since when the ship is back.
    instant_repair: Option<Option<Ms>>,
    map: Option<u32>,
    /// The death whose override wait was logged.
    last_wait_logged: Option<Ms>,
    /// In the Vortex of Greed with time left: back by its own way (the module's
    /// override), when the kill screen offers it.
    pub strike_and_exit: bool,
}

impl Revive {
    /// One tick, `in_gate` in a gate whose module revives there; whether the ship is the bot's
    /// (alive, and not waiting after a revive).
    pub fn tick(
        &mut self,
        world: &World,
        profile: &Profile,
        in_gate: bool,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if world.map_id != self.map {
            self.map = world.map_id;
            self.deaths = 0;
        }
        let hp = world.hero.as_ref().map_or(0, |h| h.hitpoints);
        if world.death.is_some() && self.dead_since.is_none() {
            self.dead_since = Some(now);
            self.instant_repair = Some(None);
            self.deaths = match self.last_sent {
                Some((location, at))
                    if location != ReviveLocation::Base
                        && now.saturating_sub(at) <= TRAP_WINDOW =>
                {
                    self.deaths + 1
                }
                _ => 0,
            };
        }
        if let Some(since) = self.dead_since {
            if world.death.is_none() && hp > 0 {
                // Back.
                self.dead_since = None;
                let wait = secs(profile.safety.wait_after_revive_s);
                self.resume_at = (wait > 0).then_some(now + wait);
                self.instant_repair = Some(Some(now));
            } else if now.saturating_sub(since) > REVIVE_GIVE_UP && hp == 0 && world.death.is_none()
            {
                self.dead_since = None;
                self.instant_repair = None;
            } else {
                self.answer(world, profile, in_gate, since, now, orders);
                return false;
            }
        }
        self.instant_repair(world, profile, now, orders);
        if self.resume_at.is_some_and(|at| now < at) {
            return false;
        }
        self.resume_at = None;
        true
    }

    /// Answers the kill screen.
    fn answer(
        &mut self,
        world: &World,
        profile: &Profile,
        in_gate: bool,
        since: Ms,
        now: Ms,
        orders: &mut Orders,
    ) {
        let options = world.death.as_ref().map_or(&[][..], |d| &d.options[..]);
        let dead_for = now.saturating_sub(since);
        if dead_for < REVIVE_DELAY || (options.is_empty() && dead_for < OPTIONS_WAIT) {
            return;
        }
        if self
            .last_try
            .is_some_and(|at| now.saturating_sub(at) <= REVIVE_RETRY)
        {
            return;
        }
        let safety = &profile.safety;
        // In such a gate: back where it died, still in the gate.
        let location = if in_gate {
            ReviveLocation::Local
        } else {
            safety.revive_location
        };
        // Never home from a gate after so many deaths: the gate's lives decide.
        let threshold = if safety.revive_at_base && !in_gate {
            safety.revive_at_base_deaths
        } else {
            0
        };
        let escape = threshold > 0 && location != ReviveLocation::Base && self.deaths >= threshold;
        // The module's own way back offered, affordable and cooling down at most 2 min: waited
        // for ("Waiting Ns for the X revive").
        let override_wait = (options.iter())
            .find(|o| in_gate && self.strike_and_exit && o.kind == OptionType::STRIKE_AND_EXIT)
            .filter(|o| o.affordable && o.ready_at > now)
            .map(|o| o.ready_at - now)
            .filter(|&wait| wait <= MAX_COOLDOWN_WAIT);
        if let Some(wait) = override_wait {
            if self.last_wait_logged != Some(since) {
                self.last_wait_logged = Some(since);
                tracing::info!(
                    "revive: waiting {}s for the STRIKE_AND_EXIT revive",
                    wait.div_ceil(1000)
                );
            }
            return;
        }
        let mut usable: Vec<OptionType> = (options.iter())
            .filter(|o| o.affordable && (o.kind == OptionType::BASIC_REPAIR || o.ready_at <= now))
            .map(|o| o.kind)
            .collect();
        if usable.is_empty() {
            let soonest = (options.iter())
                .filter(|o| o.affordable && o.ready_at > now)
                .map(|o| o.ready_at - now)
                .min();
            if soonest.is_some_and(|wait| wait <= MAX_COOLDOWN_WAIT) {
                return;
            }
            usable.push(OptionType::BASIC_REPAIR);
        }
        let location = if escape {
            ReviveLocation::Base
        } else {
            location
        };
        let wanted = match location {
            ReviveLocation::Base => OptionType::BASIC_REPAIR,
            ReviveLocation::Portal => OptionType::AT_JUMPGATE_REPAIR,
            ReviveLocation::Local => OptionType::AT_DEATHLOCATION_REPAIR,
        };
        let preferred = [
            OptionType::BASIC_REPAIR,
            OptionType::AT_JUMPGATE_REPAIR,
            OptionType::AT_DEATHLOCATION_REPAIR,
            OptionType::BASIC_FULL_REPAIR,
        ];
        let wanted =
            if in_gate && self.strike_and_exit && usable.contains(&OptionType::STRIKE_AND_EXIT) {
                OptionType::STRIKE_AND_EXIT
            } else {
                wanted
            };
        let pick = Some(wanted)
            .filter(|w| usable.contains(w))
            .or_else(|| preferred.into_iter().find(|p| usable.contains(p)))
            .or_else(|| {
                usable
                    .iter()
                    .copied()
                    .find(|&o| o != OptionType::FREE_PHOENIX)
            })
            .unwrap_or(usable[0]);
        tracing::info!("revive: reviving {pick:?}");
        orders.revive = Some(pick);
        let to = match pick {
            OptionType::AT_JUMPGATE_REPAIR => ReviveLocation::Portal,
            OptionType::AT_DEATHLOCATION_REPAIR => ReviveLocation::Local,
            _ => ReviveLocation::Base,
        };
        self.last_sent = Some((to, now));
        if escape {
            self.deaths = 0;
        }
        self.last_try = Some(now);
    }

    /// The instant repair at the base's repair dock after a revive.
    fn instant_repair(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let Some(armed) = self.instant_repair else {
            return;
        };
        let Some(hero) = &world.hero else { return };
        let safety = &profile.safety;
        let min = if safety.instant_repair {
            safety.instant_repair_min
        } else {
            0
        };
        if min == 0 || hero.hull_share() >= INSTANT_REPAIR_MAX_HP {
            self.instant_repair = None;
            return;
        }
        let Some(back_at) = armed.filter(|_| hero.hitpoints_max > 0) else {
            return;
        };
        if now.saturating_sub(back_at) > INSTANT_REPAIR_WINDOW {
            self.instant_repair = None;
            return;
        }
        let Some((&id, left)) = (world.stations.iter())
            .filter(|(_, s)| s.repair_dock() && s.available)
            .find_map(|(id, s)| Some((id, s.instant_repairs?)))
        else {
            return;
        };
        self.instant_repair = None;
        if u32::try_from(left).unwrap_or(0) >= min {
            orders.instant_repair = Some(id);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;
    use orbiter_protocol::*;

    /// A hero of 1000 hull; destroyed at `now` with these (kind, cooldown s) options.
    fn killed(options: &[(OptionType, i32)], now: Ms) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            hitPoints: 1000,
            hitMax: 1000,
            mapId: 7,
            ..Default::default()
        });
        let options = (options.iter())
            .map(|&(kind, cooldown)| {
                Some(Box::new(KillScreenOptionModule {
                    repairType: Some(Box::new(KillScreenOptionTypeModule {
                        repairTypeValue: kind,
                    })),
                    affordableForPlayer: true,
                    cooldownTime: cooldown,
                    ..Default::default()
                }))
            })
            .collect();
        world.apply(
            &Message::KillScreenPostCommand(KillScreenPostCommand {
                options,
                ..Default::default()
            }),
            now,
        );
        world
    }

    fn tick(revive: &mut Revive, world: &World, profile: &Profile, now: Ms) -> (bool, Orders) {
        let mut orders = Orders::default();
        let free = revive.tick(world, profile, false, now, &mut orders);
        (free, orders)
    }

    #[test]
    fn it_revives_where_asked_after_5_s_then_waits_before_going_on() {
        let mut profile = Profile::default();
        profile.safety.revive_location = ReviveLocation::Portal;
        let both = [
            (OptionType::BASIC_REPAIR, 0),
            (OptionType::AT_JUMPGATE_REPAIR, 0),
        ];
        let mut world = killed(&both, 1000);
        let mut revive = Revive::default();
        assert!(!tick(&mut revive, &world, &profile, 1000).0);
        assert_eq!(tick(&mut revive, &world, &profile, 5999).1.revive, None);
        let (free, orders) = tick(&mut revive, &world, &profile, 6000);
        assert!(!free);
        assert_eq!(orders.revive, Some(OptionType::AT_JUMPGATE_REPAIR));
        // Not again for 10 s.
        assert_eq!(tick(&mut revive, &world, &profile, 15_000).1.revive, None);

        // Back: 3 s before the bot goes on.
        world.apply(
            &Message::ShipInitializationCommand(ShipInitializationCommand {
                userId: 7,
                hitPoints: 500,
                hitMax: 1000,
                mapId: 7,
                ..Default::default()
            }),
            16_000,
        );
        assert!(!tick(&mut revive, &world, &profile, 16_000).0);
        assert!(!tick(&mut revive, &world, &profile, 18_999).0);
        assert!(tick(&mut revive, &world, &profile, 19_000).0);
    }

    #[test]
    fn in_the_vortex_of_greed_it_revives_by_strike_and_exit_when_offered() {
        let profile = Profile::default();
        let world = killed(
            &[
                (OptionType::BASIC_REPAIR, 0),
                (OptionType::STRIKE_AND_EXIT, 0),
            ],
            0,
        );
        let answer = |strike: bool, in_gate: bool| {
            let mut revive = Revive {
                strike_and_exit: strike,
                ..Revive::default()
            };
            let mut orders = Orders::default();
            revive.tick(&world, &profile, in_gate, 0, &mut orders);
            revive.tick(&world, &profile, in_gate, 6000, &mut orders);
            orders.revive
        };
        assert_eq!(answer(true, true), Some(OptionType::STRIKE_AND_EXIT));
        // Not asked for, or out of the gate: the usual way.
        assert_eq!(answer(false, true), Some(OptionType::BASIC_REPAIR));
        assert_eq!(answer(true, false), Some(OptionType::BASIC_REPAIR));
    }

    #[test]
    fn strike_and_exit_cooling_down_up_to_2_min_is_waited_for() {
        let profile = Profile::default();
        let answer = |cooldown: i32, now: Ms| {
            let world = killed(
                &[
                    (OptionType::BASIC_REPAIR, 0),
                    (OptionType::STRIKE_AND_EXIT, cooldown),
                ],
                0,
            );
            let mut revive = Revive {
                strike_and_exit: true,
                ..Revive::default()
            };
            let mut orders = Orders::default();
            revive.tick(&world, &profile, true, 0, &mut orders);
            revive.tick(&world, &profile, true, now, &mut orders);
            orders.revive
        };
        assert_eq!(answer(60, 6000), None);
        assert_eq!(answer(60, 60_000), Some(OptionType::STRIKE_AND_EXIT));
        // Longer: the usual way.
        assert_eq!(answer(300, 6000), Some(OptionType::BASIC_REPAIR));
    }

    #[test]
    fn a_short_cooldown_is_waited_out_and_dying_in_a_row_revives_at_the_base() {
        let mut profile = Profile::default();
        profile.safety.revive_location = ReviveLocation::Local;
        // Its spot cools down 20 s, the base is only offered unaffordable: it waits.
        let world = killed(&[(OptionType::AT_DEATHLOCATION_REPAIR, 20)], 0);
        let mut revive = Revive::default();
        assert_eq!(tick(&mut revive, &world, &profile, 6000).1.revive, None);
        assert_eq!(
            tick(&mut revive, &world, &profile, 20_000).1.revive,
            Some(OptionType::AT_DEATHLOCATION_REPAIR)
        );

        // Three deaths in a row after reviving there: the base.
        let both = [
            (OptionType::BASIC_REPAIR, 0),
            (OptionType::AT_DEATHLOCATION_REPAIR, 0),
        ];
        let mut revive = Revive::default();
        let mut now = 0;
        for death in 0..4 {
            let world = killed(&both, now);
            tick(&mut revive, &world, &profile, now);
            let want = if death == 3 {
                OptionType::BASIC_REPAIR
            } else {
                OptionType::AT_DEATHLOCATION_REPAIR
            };
            assert_eq!(
                tick(&mut revive, &world, &profile, now + 6000).1.revive,
                Some(want)
            );
            // Back, then destroyed again soon.
            let mut back = world.clone();
            back.death = None;
            back.hero.as_mut().unwrap().hitpoints = 1000;
            tick(&mut revive, &back, &profile, now + 7000);
            now += 20_000;
        }
    }

    #[test]
    fn an_instant_repair_at_the_dock_after_a_revive_if_asked() {
        let mut profile = Profile::default();
        profile.safety.instant_repair = true;
        profile.safety.instant_repair_min = 100;
        let mut world = killed(&[(OptionType::BASIC_REPAIR, 0)], 0);
        world.apply(
            &Message::AssetCreateCommand(AssetCreateCommand {
                assetId: 53,
                r#type: Some(Box::new(AssetTypeModule {
                    typeValue: AssetType::INSTANT_REPAIR_HOME,
                })),
                ..Default::default()
            }),
            0,
        );
        world.apply(
            &Message::MapAssetActionAvailableCommand(MapAssetActionAvailableCommand {
                mapAssetId: 53,
                state: AvailabilityState::ON,
                activatable: true,
                additionalInformation: Some(Box::new(
                    AnyAssetInformationModule::InstantRepairAssetInformationModule(Box::new(
                        InstantRepairAssetInformationModule {
                            instantRepairCount: 400,
                        },
                    )),
                )),
                ..Default::default()
            }),
            0,
        );
        let mut revive = Revive::default();
        tick(&mut revive, &world, &profile, 0);
        world.death = None;
        world.hero.as_mut().unwrap().hitpoints = 100;
        assert_eq!(
            tick(&mut revive, &world, &profile, 7000).1.instant_repair,
            Some(53)
        );
        // Once.
        assert_eq!(
            tick(&mut revive, &world, &profile, 7100).1.instant_repair,
            None
        );
    }
}
