//! Anti Push: a player who kills the hero again and again (5
//! times in 180 minutes by default), or draw fire, and the bot reacts: ignores it, stops firing,
//! flees to a safe place, pauses, or logs out for a while, or flees and then pauses or logs out.

use std::collections::{BTreeMap, VecDeque};

use super::{safety, shared_danger};
use crate::api::{AntiPushSettings, Profile, Response, ShipKind};
use crate::game::bot::{FleetAsk, Orders};
use crate::game::fleet::{News, Player, Scope};
use crate::game::geometry::{along, distance};
use crate::game::world::{Ms, Unix, World, mins, secs};

/// Arrived where it fled to this near…
const ARRIVED: f64 = 400.0;
/// …or with no safe place, this far straight from the offender.
const BLIND_RUN: f64 = 4000.0;
/// The draw-fire target modifier: a ship lured by a Citadel's draw fire (effect 39).
const DRAW_FIRE_TARGET: i16 = 12;

/// What to do and why, with its logout minutes.
#[derive(Clone)]
struct Trigger {
    why: String,
    response: Response,
    offender: Option<i32>,
    minutes: u32,
}

struct Flee {
    to: (i32, i32),
    map: Option<u32>,
    since: Ms,
    then: Trigger,
}

#[derive(Default)]
pub struct AntiPush {
    /// Deaths by killer name (trimmed, lower case), when.
    deaths: BTreeMap<String, VecDeque<Ms>>,
    seen_death: Option<Ms>,
    /// A death trigger, acted on once the hero is back.
    pending: Option<Trigger>,
    /// Lurers not acted on again until then.
    lurers: BTreeMap<i32, Ms>,
    flee: Option<Flee>,
    /// The pause or logout a flee owed when it was cut short (the hero died mid-flee): the
    /// flight is best-effort, what comes after it isn't.
    owed: Option<Trigger>,
}

impl AntiPush {
    /// `true` while it flees, the ship its; may ask the fleet to pause or log out.
    pub fn tick(
        &mut self,
        world: &mut World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
        ask: &mut Vec<FleetAsk>,
    ) -> bool {
        let settings = &profile.behaviours.anti_push;
        world.blacklisted.retain(|_, until| now < *until);
        if world.death.is_some() {
            self.cut_short();
            return false;
        }
        if !settings.enabled {
            self.cut_short();
        }
        if let Some(owed) = self.owed.take() {
            tracing::info!("anti-push: {}, flee cut short", owed.why);
            ask.extend(after(&owed));
        }
        if !settings.enabled {
            return false;
        }
        if let Some(flee) = &self.flee {
            let Some(hero) = &world.hero else { return true };
            let here = hero.motion.at(now);
            let timeout = secs(settings.flee_timeout_s);
            let over = world.map_id != flee.map
                || distance(here, flee.to) <= ARRIVED
                || hero.near_gate
                || now.saturating_sub(flee.since) > timeout;
            if !over {
                orders.move_to = Some(flee.to);
                orders.stop_firing = world.attacking.is_some();
                return true;
            }
            let then = self.flee.take().map(|f| f.then);
            if let Some(then) = then {
                ask.extend(after(&then));
            }
            return false;
        }
        let trigger = self
            .pending
            .take()
            .or_else(|| self.draw_fire(world, settings, now));
        let Some(trigger) = trigger else { return false };
        tracing::warn!("anti-push: {} -> {:?}", trigger.why, trigger.response);
        if trigger.response != Response::Ignore {
            // The offender blacklisted for the draw-fire ignore time, whatever
            // the response, so nothing picks it again meanwhile.
            orders.stop_firing = world.attacking.is_some();
            if let Some(id) = trigger.offender.filter(|id| world.ships.contains_key(id)) {
                let ignore = secs(settings.ignore_lurer_s);
                world.blacklisted.insert(id, now + ignore);
            }
        }
        let world = &*world;
        match trigger.response {
            Response::Ignore => false,
            Response::Disengage => false,
            Response::Pause | Response::LogOut => {
                ask.extend(after(&trigger));
                false
            }
            Response::Flee | Response::FleeThenPause | Response::FleeThenLogOut => {
                let Some(hero) = &world.hero else {
                    return false;
                };
                let here = hero.motion.at(now);
                let away = trigger
                    .offender
                    .and_then(|id| world.ships.get(&id))
                    .map(|s| along(here, s.motion.at(now), -BLIND_RUN));
                let Some(to) = safety::flee_to(world, profile, here).or(away) else {
                    // Nowhere to flee: what comes after, at once.
                    ask.extend(after(&trigger));
                    return false;
                };
                self.flee = Some(Flee {
                    to,
                    map: world.map_id,
                    since: now,
                    then: trigger,
                });
                orders.move_to = Some(to);
                orders.stop_firing = true;
                true
            }
        }
    }

    /// A new death by a player: counted against its name in the window, with Shared Danger's
    /// "Count for Anti Push" the other accounts' deaths by it too (`wall`: now, on the fleet's
    /// clock); enough of them, and a trigger waits for the hero to be back. Ticked before the
    /// revive, which has the ship while it's dead and clears the death once back.
    /// A trigger is told to the fleet (`news`, [`News::Pushed`]): the other accounts' deaths by
    /// that killer count only once told after it, whatever bot runs then.
    pub fn note_death(
        &mut self,
        world: &World,
        profile: &Profile,
        wall: Unix,
        now: Ms,
        news: &mut Vec<News>,
    ) {
        let settings = &profile.behaviours.anti_push;
        if !settings.enabled {
            return;
        }
        // Once the kill screen says who: the hero's destruction comes first, nameless.
        let Some(death) = &world.death else { return };
        if death.options.is_empty() || self.seen_death == Some(death.at) {
            return;
        }
        self.seen_death = Some(death.at);
        self.cut_short();
        let name = death.killer.trim().to_lowercase();
        if !settings.track_killers
            || name.is_empty()
            || !matches!(death.cause.as_str(), "PLAYER" | "MISC")
        {
            return;
        }
        let window = mins(settings.window_min);
        let times = self.deaths.entry(name.clone()).or_default();
        times.push_back(now);
        while times
            .front()
            .is_some_and(|&at| now.saturating_sub(at) > window)
        {
            times.pop_front();
        }
        let shared = &profile.behaviours.shared_danger;
        let theirs = if shared.enabled && shared.anti_push {
            let pushed = (world.fleet.own_news(Scope::Server))
                .filter(|t| matches!(&t.news, News::Pushed(p) if p.key() == name))
                .map(|t| t.at)
                .max();
            let since = (wall - window as Unix).max(pushed.unwrap_or(Unix::MIN));
            shared_danger::their_deaths(&world.fleet, &name, since)
        } else {
            0
        };
        let count = times.len() + theirs;
        tracing::info!(
            "anti-push: killed by {} ({count}/{} within {}m, {theirs} of the other accounts)",
            death.killer,
            settings.max_deaths,
            settings.window_min
        );
        if count < settings.max_deaths as usize {
            return;
        }
        times.clear();
        let offender = (world.ships.values())
            .find(|s| !s.npc && s.name.trim().to_lowercase() == name)
            .map(|s| s.user_id);
        news.push(News::Pushed(Player::new(offender, &death.killer)));
        self.pending = Some(Trigger {
            why: format!("killed {} times by {}", settings.max_deaths, death.killer),
            response: settings.death_action,
            offender,
            minutes: settings.death_logout_min,
        });
    }

    /// A flee ends early (died, turned off): its pause or logout is still owed.
    fn cut_short(&mut self) {
        if let Some(flee) = self.flee.take() {
            self.owed = Some(flee.then);
        }
    }

    /// Another player draw-fired: any player with the draw-fire target effect,
    /// or an enemy casting draw fire that the hero shoots at; not one acted on within the ignore
    /// time.
    fn draw_fire(
        &mut self,
        world: &World,
        settings: &AntiPushSettings,
        now: Ms,
    ) -> Option<Trigger> {
        if !settings.draw_fire {
            return None;
        }
        let hero = world.hero.as_ref()?;
        let me = hero.user_id;
        self.lurers.retain(|_, until| now < *until);
        let lurer = (world.ships.values()).find(|s| {
            !s.npc
                && s.user_id != me
                && !self.lurers.contains_key(&s.user_id)
                && (world.has_modifier(s.user_id, DRAW_FIRE_TARGET)
                    || (world.drawing_fire.contains(&s.user_id)
                        && s.kind(hero.faction) == ShipKind::Enemy
                        && world.attacking == Some(s.user_id)))
        })?;
        let ignore = secs(settings.ignore_lurer_s);
        self.lurers.insert(lurer.user_id, now + ignore);
        Some(Trigger {
            why: format!("draw fire from {}", lurer.name),
            response: settings.draw_fire_action,
            offender: Some(lurer.user_id),
            minutes: settings.draw_fire_logout_min,
        })
    }
}

/// What a response leaves to the fleet: a pause, or a logout for its minutes (0: until started
/// again by hand).
fn after(trigger: &Trigger) -> Option<FleetAsk> {
    match trigger.response {
        Response::Pause | Response::FleeThenPause => Some(FleetAsk::Pause(trigger.why.clone())),
        Response::LogOut | Response::FleeThenLogOut => Some(FleetAsk::LogOut {
            why: trigger.why.clone(),
            minutes: trigger.minutes,
        }),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::spawn;
    use orbiter_protocol::{
        DestructionCause, DestructionTypeModule, KillScreenPostCommand, Message, ShipCreateCommand,
        ShipInitializationCommand,
    };

    fn die(world: &mut World, killer: &str, now: Ms) {
        world.apply(
            &Message::KillScreenPostCommand(KillScreenPostCommand {
                killerName: killer.into(),
                cause: Some(Box::new(DestructionTypeModule {
                    cause: DestructionCause::PLAYER,
                })),
                options: vec![Some(Box::new(orbiter_protocol::KillScreenOptionModule {
                    repairType: Some(Box::new(orbiter_protocol::KillScreenOptionTypeModule {
                        repairTypeValue: orbiter_protocol::OptionType::BASIC_REPAIR,
                    })),
                    affordableForPlayer: true,
                    ..Default::default()
                }))],
                ..Default::default()
            }),
            now,
        );
    }

    fn revive(world: &mut World, now: Ms) {
        world.apply(
            &Message::ShipInitializationCommand(ShipInitializationCommand {
                mapId: 5,
                x: 1000,
                y: 1000,
                hitPoints: 1000,
                hitMax: 1000,
                ..Default::default()
            }),
            now,
        );
    }

    fn player(world: &mut World, id: i32, name: &str, faction: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: name.into(),
                factionId: faction,
                x: 2000,
                y: 1000,
                ..Default::default()
            },
        );
    }

    #[test]
    fn the_fifth_death_by_one_player_pauses_the_bot_once_back() {
        let mut world = World::default();
        revive(&mut world, 0);
        let mut profile = Profile::default();
        profile.behaviours.anti_push.enabled = true;
        profile.behaviours.anti_push.death_action = Response::Pause;
        let mut push = AntiPush::default();
        // As the bot: the death noted first, the rest once the hero is back.
        let mut tick = |world: &World, now| {
            let mut ask = Vec::new();
            push.note_death(world, &profile, 0, now, &mut Vec::new());
            if world.death.is_none() {
                push.tick(
                    &mut world.clone(),
                    &profile,
                    now,
                    &mut Orders::default(),
                    &mut ask,
                );
            }
            ask.pop()
        };
        for i in 1..=5 {
            die(&mut world, " Pusher ", i * 60_000);
            assert!(tick(&world, i * 60_000).is_none());
            revive(&mut world, i * 60_000 + 1000);
            let ask = tick(&world, i * 60_000 + 1000);
            assert_eq!(ask.is_some(), i == 5, "after death {i}");
        }
    }

    /// With Shared Danger, the other accounts' deaths by the killer count too: 4 of theirs and
    /// the hero's first make 5. The trigger is told to the fleet, so only theirs told after it
    /// count again, though the bot (and its Anti Push) starts over in between.
    #[test]
    fn the_fleets_deaths_by_one_player_count_toward_the_trigger() {
        use crate::game::fleet::{Hub, Report};
        let mut world = World::default();
        revive(&mut world, 0);
        let mut profile = Profile::default();
        profile.behaviours.anti_push.enabled = true;
        profile.behaviours.anti_push.death_action = Response::Pause;
        let mut hub = Hub::default();
        let killed = |by: &str| News::Killed(Player::new(None, by));
        let news = (0..4)
            .flat_map(|_| [killed("Pusher"), killed("Other")])
            .collect();
        let others = Report {
            presence: None,
            news,
        };
        hub.exchange("other", "de2", others, 1000);
        world.fleet = hub.exchange("me", "de2", Report::default(), 2000);
        // As the bot: the death noted (its news to the fleet), the rest once the hero is back;
        // a new Anti Push each time, as after a pause.
        let tick = |world: &mut World, hub: &mut Hub, wall| {
            let mut push = AntiPush::default();
            let mut news = Vec::new();
            world.fleet = hub.exchange("me", "de2", Report::default(), wall);
            push.note_death(world, &profile, wall, wall as Ms, &mut news);
            let report = Report {
                presence: None,
                news,
            };
            world.fleet = hub.exchange("me", "de2", report, wall);
            revive(world, wall as Ms + 1000);
            let mut ask = Vec::new();
            let now = wall as Ms + 1000;
            push.tick(world, &profile, now, &mut Orders::default(), &mut ask);
            ask.pop()
        };
        die(&mut world, "Pusher", 60_000);
        let ask = tick(&mut world, &mut hub, 60_000);
        assert!(matches!(ask, Some(FleetAsk::Pause(_))));
        // The same four again don't trigger it at the next death.
        die(&mut world, "Pusher", 120_000);
        assert!(tick(&mut world, &mut hub, 120_000).is_none());
        // Another killer's four still count: the trigger was Pusher's.
        die(&mut world, "Other", 150_000);
        let ask = tick(&mut world, &mut hub, 150_000);
        assert!(matches!(ask, Some(FleetAsk::Pause(_))));
        // Theirs told after the trigger count.
        let more = Report {
            presence: None,
            news: (0..4).map(|_| killed("Pusher")).collect(),
        };
        hub.exchange("other", "de2", more, 170_000);
        die(&mut world, "Pusher", 180_000);
        let ask = tick(&mut world, &mut hub, 180_000);
        assert!(matches!(ask, Some(FleetAsk::Pause(_))));
        // Shared Danger's count turned off: theirs don't count.
        profile.behaviours.shared_danger.anti_push = false;
        let mut push = AntiPush::default();
        die(&mut world, "Other", 200_000);
        push.note_death(&world, &profile, 200_000, 200_000, &mut Vec::new());
        revive(&mut world, 201_000);
        let mut ask = Vec::new();
        push.tick(
            &mut world,
            &profile,
            201_000,
            &mut Orders::default(),
            &mut ask,
        );
        assert!(ask.is_empty());
    }

    /// Died mid-flee, the flee's pause or logout is still owed and
    /// asked for once the hero is back.
    #[test]
    fn dying_mid_flee_still_pauses_once_back() {
        let mut world = World::default();
        revive(&mut world, 0);
        let mut profile = Profile::default();
        profile.behaviours.anti_push.enabled = true;
        profile.behaviours.anti_push.max_deaths = 1;
        profile.behaviours.anti_push.death_action = Response::FleeThenPause;
        player(&mut world, 9, "Pusher", 2);
        let mut push = AntiPush::default();
        let mut tick = |world: &World, now| {
            let mut ask = Vec::new();
            push.note_death(world, &profile, 0, now, &mut Vec::new());
            let fleeing = world.death.is_none()
                && push.tick(
                    &mut world.clone(),
                    &profile,
                    now,
                    &mut Orders::default(),
                    &mut ask,
                );
            (fleeing, ask.pop())
        };
        die(&mut world, "Pusher", 1000);
        tick(&world, 1000);
        revive(&mut world, 2000);
        player(&mut world, 9, "Pusher", 2);
        // Off to flee, nothing asked yet.
        assert!(matches!(tick(&world, 2000), (true, None)));
        die(&mut world, "Pusher", 3000);
        assert!(matches!(tick(&world, 3000), (false, None)));
        revive(&mut world, 4000);
        assert!(matches!(
            tick(&world, 4000),
            (false, Some(FleetAsk::Pause(_)))
        ));
        assert!(matches!(tick(&world, 5000), (false, None)));
    }

    /// Whatever the response, the offender is blacklisted for the ignore time,
    /// and PvP targeting passes it over meanwhile.
    #[test]
    fn a_lurer_disengaged_from_is_blacklisted_for_the_ignore_time() {
        let mut world = World::default();
        revive(&mut world, 0);
        player(&mut world, 9, "Lurer", 2);
        world.effects.entry(9).or_default().insert(DRAW_FIRE_TARGET);
        world.attacking = Some(9);
        let mut profile = Profile::default();
        profile.behaviours.anti_push.enabled = true;
        profile.behaviours.anti_push.draw_fire_action = Response::Disengage;
        let ignore = secs(profile.behaviours.anti_push.ignore_lurer_s);
        let mut push = AntiPush::default();
        let mut orders = Orders::default();
        assert!(!push.tick(&mut world, &profile, 0, &mut orders, &mut Vec::new()));
        assert!(orders.stop_firing);
        assert_eq!(world.blacklisted.get(&9), Some(&ignore));
        let pvp = crate::game::modules::pvp::skip_reason(&world, &profile, &world.ships[&9]);
        assert_eq!(pvp, Some("blacklisted"));
        // Over with the ignore time (the lure too).
        world.effects.clear();
        push.tick(
            &mut world,
            &profile,
            ignore,
            &mut Orders::default(),
            &mut Vec::new(),
        );
        assert!(world.blacklisted.is_empty());
    }

    /// An enemy casting draw fire counts once the hero shoots at it.
    #[test]
    fn an_enemy_casting_draw_fire_the_hero_shoots_at_triggers() {
        let mut world = World::default();
        revive(&mut world, 0);
        player(&mut world, 9, "Citadel", 2);
        world.apply(
            &Message::AbilityStartCommand(orbiter_protocol::AbilityStartCommand {
                selectedAbilityId: 102,
                activatorId: 9,
                ..Default::default()
            }),
            0,
        );
        let mut profile = Profile::default();
        profile.behaviours.anti_push.enabled = true;
        profile.behaviours.anti_push.draw_fire_action = Response::Pause;
        let mut push = AntiPush::default();
        let mut tick = |world: &mut World, now| {
            let mut ask = Vec::new();
            push.tick(world, &profile, now, &mut Orders::default(), &mut ask);
            ask.pop()
        };
        assert!(tick(&mut world, 0).is_none());
        world.attacking = Some(9);
        assert!(matches!(tick(&mut world, 1000), Some(FleetAsk::Pause(_))));
    }
}
