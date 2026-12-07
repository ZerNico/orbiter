//! Anti Push: a player who kills the hero again and again (5
//! times in 180 minutes by default), or draw fire, and the bot reacts: ignores it, stops firing,
//! flees to a safe place, pauses, or logs out for a while, or flees and then pauses or logs out.

use std::collections::BTreeMap;
use std::time::Duration;

use super::safety;
use super::shared_danger::Killed;
use crate::api::{AntiPushSettings, Profile, Response, ShipKind};
use crate::game::bot::{FleetAsk, Orders};
use crate::game::geometry::{along, distance};
use crate::game::hub::{Event, Foe, NameKey, Notes, View};
use crate::game::world::{Ms, World, mins, secs};

/// Arrived where it fled to this near…
const ARRIVED: f64 = 400.0;
/// …or with no safe place, this far straight from the offender.
const BLIND_RUN: f64 = 4000.0;
/// The draw-fire target modifier: a ship lured by a Citadel's draw fire (effect 39).
const DRAW_FIRE_TARGET: i16 = 12;

/// The account's death by `foe` that its Anti Push counts (it was on, tracking killers), which
/// `died` then on its clock: kept in the hub, so a bot started again counts it once.
#[derive(Clone, Debug)]
struct Counted {
    foe: Foe,
    died: Ms,
}

impl Event for Counted {
    const KEEP: Duration = Killed::KEEP;

    fn about(&self) -> Option<&Foe> {
        Some(&self.foe)
    }

    fn identity(&self) -> Option<u64> {
        Some(self.died)
    }
}

/// The account's Anti Push acted on `foe`: the deaths by it told before this count no more for
/// this account, whatever bot runs then. Each account acts for itself.
#[derive(Clone, Debug)]
struct Acted {
    foe: Foe,
}

impl Event for Acted {
    const KEEP: Duration = Killed::KEEP;

    fn about(&self) -> Option<&Foe> {
        Some(&self.foe)
    }
}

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
    seen_death: Option<Ms>,
    /// The hero's death to count, by its time, once its [`Counted`] is in the hub.
    judging: Option<Ms>,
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

    /// A new death by a player, with Anti Push on and tracking killers, is counted ([`Counted`],
    /// in the hub, so a bot started again counts it once) with the account's earlier ones by that
    /// player in the window, and with Shared Danger's "Count for Anti Push" the other accounts'
    /// deaths by it too ([`Killed`], which Shared Danger tells whatever its settings): all since
    /// this account last acted on that player ([`Acted`]). Enough of them, and a trigger waits
    /// for the hero to be back. The count is made once the death is in the hub, a tick later.
    /// Ticked before the revive, which has the ship while it's dead and clears the death once
    /// back.
    pub fn note_death(&mut self, world: &World, profile: &Profile, notes: &mut Notes) {
        let settings = &profile.behaviours.anti_push;
        if !settings.enabled {
            return;
        }
        let hub = &world.hub;
        // Once the kill screen says who: the hero's destruction comes first, nameless.
        if let Some(death) = &world.death
            && !death.options.is_empty()
            && self.seen_death != Some(death.at)
        {
            self.seen_death = Some(death.at);
            self.cut_short();
            let by_player = matches!(death.cause.as_str(), "PLAYER" | "MISC");
            if settings.track_killers
                && by_player
                && let Some(foe) = hub.foe(None, &death.killer).filter(|f| !f.key().is_empty())
            {
                notes.tell(Counted {
                    foe,
                    died: death.at,
                });
                self.judging = Some(death.at);
            }
        }
        let Some(died) = self.judging else { return };
        let Some(me) = hub.me() else { return };
        let Some(mine) = (hub.on_server().events::<Counted>().rev())
            .find(|c| c.by.account == me.account && c.value.died == died)
        else {
            return;
        };
        self.judging = None;
        let shared = &profile.behaviours.shared_danger;
        let fleet = shared.enabled && shared.anti_push;
        let window = Duration::from_millis(mins(settings.window_min));
        let (own, theirs) = counted(hub, &mine.value.foe, window, fleet);
        let count = own + theirs;
        let killer = mine.value.foe.name();
        tracing::info!(
            "anti-push: killed by {killer} ({count}/{} within {}m, {theirs} of the other accounts)",
            settings.max_deaths,
            settings.window_min
        );
        if count < settings.max_deaths as usize {
            return;
        }
        let offender = (world.ships.values())
            .find(|s| !s.npc && NameKey::of(&s.name) == *mine.value.foe.key())
            .map(|s| s.user_id);
        notes.tell(Acted {
            foe: mine.value.foe.clone(),
        });
        self.pending = Some(Trigger {
            why: format!("killed {} times by {killer}", settings.max_deaths),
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

/// The deaths by `killer` that count for the account `hub` is of: told within `window` and
/// after it last acted on that killer; its own (those its Anti Push counted), and (with `fleet`)
/// the other accounts' on its game server.
fn counted(hub: &View, killer: &Foe, window: Duration, fleet: bool) -> (usize, usize) {
    let Some(me) = hub.me() else { return (0, 0) };
    let key = killer.key();
    let server = hub.on_server();
    let acted = (server.events::<Acted>().rev())
        .find(|a| a.by.account == me.account && a.value.foe.key() == key)
        .map_or(0, |a| a.seq);
    let since = hub.now().back(window);
    let counts = |seq: u64, at| acted < seq && since <= at;
    let own = (server.events::<Counted>())
        .filter(|c| c.by.account == me.account && c.value.foe.key() == key)
        .filter(|c| counts(c.seq, c.at))
        .count();
    let theirs = (server.events::<Killed>())
        .filter(|k| fleet && k.by.account != me.account && k.value.foe.key() == key)
        .filter(|k| counts(k.seq, k.at))
        .count();
    (own, theirs)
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
    use crate::game::behaviours::shared_danger::SharedDanger;
    use crate::game::hub::{Hub, Stamp, Who};
    use crate::game::testing::{exchange, spawn};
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

    /// An account's bot on de2's map 5, as the bot loop runs it: its notes to the hub and its
    /// view back, Shared Danger telling, the death noted, the rest once the hero is back.
    struct Bot {
        account: &'static str,
        danger: SharedDanger,
        push: AntiPush,
        notes: Notes,
    }

    impl Bot {
        fn new(account: &'static str) -> Self {
            Self {
                account,
                danger: SharedDanger::default(),
                push: AntiPush::default(),
                notes: Notes::default(),
            }
        }

        /// Started again (paused and resumed, say): a new Anti Push and Shared Danger.
        fn restart(&mut self) {
            (self.danger, self.push) = Default::default();
        }

        /// One tick at `now` (the fleet's clock too): `(fleeing, the last ask)`.
        fn tick(
            &mut self,
            hub: &mut Hub,
            world: &mut World,
            profile: &Profile,
            now: Ms,
        ) -> (bool, Option<FleetAsk>) {
            let notes = std::mem::take(&mut self.notes);
            exchange(hub, (self.account, "de2", 5), world, notes, now);
            self.danger.tell(world, profile, now, &mut self.notes);
            self.push.note_death(world, profile, &mut self.notes);
            let mut ask = Vec::new();
            let fleeing = world.death.is_none()
                && (self.push).tick(world, profile, now, &mut Orders::default(), &mut ask);
            (fleeing, ask.pop())
        }

        /// Dies by `killer` at `at`, and is back a second later: the ask then.
        fn dies(
            &mut self,
            hub: &mut Hub,
            world: &mut World,
            profile: &Profile,
            (killer, at): (&str, Ms),
        ) -> Option<FleetAsk> {
            die(world, killer, at);
            assert!(self.tick(hub, world, profile, at).1.is_none());
            revive(world, at + 1000);
            self.tick(hub, world, profile, at + 1000).1
        }
    }

    /// Another account `account` (user id `user_id`) on de2 killed by `killer` `n` times at `at`.
    fn they_die(hub: &mut Hub, (account, user_id): (&str, i32), killer: &str, n: Ms, at: Ms) {
        let name = format!("mate{user_id}");
        let who = |hub: &mut Hub, notes| {
            let who = Who {
                account,
                server: Some("de2"),
                user_id,
                name: &name,
                map: Some(5),
                running: true,
            };
            hub.exchange(&who, notes, Stamp(at))
        };
        let view = who(hub, Notes::default());
        let mut notes = Notes::default();
        for i in 0..n {
            let foe = view.foe(None, killer).unwrap();
            notes.tell(Killed { foe, died: at + i });
        }
        who(hub, notes);
    }

    fn on() -> Profile {
        let mut profile = Profile::default();
        profile.behaviours.anti_push.enabled = true;
        profile.behaviours.anti_push.death_action = Response::Pause;
        profile
    }

    #[test]
    fn the_fifth_death_by_one_player_pauses_the_bot_once_back() {
        let mut world = World::default();
        revive(&mut world, 0);
        let profile = on();
        let mut hub = Hub::default();
        let mut bot = Bot::new("me");
        for i in 1..=5 {
            let ask = bot.dies(&mut hub, &mut world, &profile, (" Pusher ", i * 60_000));
            assert_eq!(ask.is_some(), i == 5, "after death {i}");
        }
        // Counted from there again.
        let ask = bot.dies(&mut hub, &mut world, &profile, ("Pusher", 400_000));
        assert!(ask.is_none());
    }

    /// With Shared Danger, the other accounts' deaths by the killer count too: 4 of theirs and
    /// the hero's first make 5. Once acted on, those count no more, though the bot (and its
    /// Anti Push) starts over in between.
    #[test]
    fn the_fleets_deaths_by_one_player_count_toward_the_trigger() {
        let mut world = World::default();
        revive(&mut world, 0);
        let mut profile = on();
        let mut hub = Hub::default();
        they_die(&mut hub, ("other", 2), "Pusher", 4, 1000);
        they_die(&mut hub, ("other", 2), "Other", 4, 2000);
        let mut bot = Bot::new("me");
        let ask = bot.dies(&mut hub, &mut world, &profile, ("Pusher", 60_000));
        assert!(matches!(ask, Some(FleetAsk::Pause(_))));
        // The same four again don't trigger it at the next death.
        bot.restart();
        let ask = bot.dies(&mut hub, &mut world, &profile, ("Pusher", 120_000));
        assert!(ask.is_none());
        // Another killer's four still count: the trigger was Pusher's.
        bot.restart();
        let ask = bot.dies(&mut hub, &mut world, &profile, ("Other", 150_000));
        assert!(matches!(ask, Some(FleetAsk::Pause(_))));
        // Theirs told after the trigger count.
        they_die(&mut hub, ("other", 2), "Pusher", 4, 170_000);
        bot.restart();
        let ask = bot.dies(&mut hub, &mut world, &profile, ("Pusher", 180_000));
        assert!(matches!(ask, Some(FleetAsk::Pause(_))));
        // Shared Danger's count turned off: theirs don't count.
        they_die(&mut hub, ("other", 2), "Other", 4, 190_000);
        profile.behaviours.shared_danger.anti_push = false;
        bot.restart();
        let ask = bot.dies(&mut hub, &mut world, &profile, ("Other", 200_000));
        assert!(ask.is_none());
    }

    /// The deaths count within the window only.
    #[test]
    fn deaths_count_within_the_window() {
        let mut world = World::default();
        revive(&mut world, 0);
        let mut profile = on();
        profile.behaviours.anti_push.window_min = 10;
        profile.behaviours.anti_push.max_deaths = 2;
        let mut hub = Hub::default();
        they_die(&mut hub, ("other", 2), "Pusher", 1, 0);
        let mut bot = Bot::new("me");
        let late = mins(10u32) + 1000;
        assert!(
            bot.dies(&mut hub, &mut world, &profile, ("Pusher", late))
                .is_none()
        );
        let ask = bot.dies(&mut hub, &mut world, &profile, ("Pusher", late + 60_000));
        assert!(ask.is_some());
    }

    /// Each account acts for itself: once one acted on a killer, the next of ours he kills
    /// reacts at once (the fleet's count since its own last action is reached), and the one that
    /// acted counts from there.
    #[test]
    fn each_account_acts_on_the_fleets_deaths_for_itself() {
        let profile = on();
        let mut hub = Hub::default();
        they_die(&mut hub, ("third", 3), "Pusher", 3, 1000);
        let (mut a, mut b) = (World::default(), World::default());
        revive(&mut a, 0);
        revive(&mut b, 0);
        let (mut bot_a, mut bot_b) = (Bot::new("a"), Bot::new("b"));
        bot_a.tick(&mut hub, &mut a, &profile, 0);
        bot_b.tick(&mut hub, &mut b, &profile, 0);
        let b_dies = |bot: &mut Bot, hub: &mut Hub, b: &mut World, at| {
            bot.dies(hub, b, &profile, ("Pusher", at))
        };
        assert!(b_dies(&mut bot_b, &mut hub, &mut b, 10_000).is_none());
        let ask = bot_a.dies(&mut hub, &mut a, &profile, ("Pusher", 20_000));
        assert!(matches!(ask, Some(FleetAsk::Pause(_))));
        bot_a.tick(&mut hub, &mut a, &profile, 21_100);
        let ask = b_dies(&mut bot_b, &mut hub, &mut b, 30_000);
        assert!(matches!(ask, Some(FleetAsk::Pause(_))));
        // a counts from its own action: its next death and b's since make 2.
        let ask = bot_a.dies(&mut hub, &mut a, &profile, ("Pusher", 40_000));
        assert!(ask.is_none());
    }

    /// The hero's deaths while Anti Push was off don't count once it's on.
    #[test]
    fn deaths_while_off_dont_count() {
        let mut world = World::default();
        revive(&mut world, 0);
        let mut profile = on();
        profile.behaviours.anti_push.enabled = false;
        let mut hub = Hub::default();
        let mut bot = Bot::new("me");
        for i in 1..=4 {
            bot.dies(&mut hub, &mut world, &profile, ("Pusher", i * 60_000));
        }
        profile.behaviours.anti_push.enabled = true;
        let ask = bot.dies(&mut hub, &mut world, &profile, ("Pusher", 300_000));
        assert!(ask.is_none());
        assert_eq!(world.hub.on_server().events::<Killed>().count(), 5);
    }

    /// A bot started again on a kill screen still up judges the same death again: not counted
    /// twice, not acted on twice.
    #[test]
    fn a_restarted_bot_doesnt_count_its_death_again() {
        let mut world = World::default();
        revive(&mut world, 0);
        let mut profile = on();
        profile.behaviours.anti_push.max_deaths = 1;
        let mut hub = Hub::default();
        let mut bot = Bot::new("me");
        die(&mut world, "Pusher", 1000);
        bot.tick(&mut hub, &mut world, &profile, 1000);
        bot.tick(&mut hub, &mut world, &profile, 1100);
        assert!(bot.push.pending.is_some());
        bot.tick(&mut hub, &mut world, &profile, 1200);
        // Paused and resumed, still dead.
        bot.restart();
        for now in [1300, 1400, 1500] {
            bot.tick(&mut hub, &mut world, &profile, now);
        }
        assert!(bot.push.pending.is_none());
        assert_eq!(world.hub.on_server().events::<Killed>().count(), 1);
    }

    /// Died mid-flee, the flee's pause or logout is still owed and
    /// asked for once the hero is back.
    #[test]
    fn dying_mid_flee_still_pauses_once_back() {
        let mut world = World::default();
        revive(&mut world, 0);
        let mut profile = on();
        profile.behaviours.anti_push.max_deaths = 1;
        profile.behaviours.anti_push.death_action = Response::FleeThenPause;
        player(&mut world, 9, "Pusher", 2);
        let mut hub = Hub::default();
        let mut bot = Bot::new("me");
        die(&mut world, "Pusher", 1000);
        bot.tick(&mut hub, &mut world, &profile, 1000);
        revive(&mut world, 2000);
        player(&mut world, 9, "Pusher", 2);
        // Off to flee, nothing asked yet.
        let tick = |bot: &mut Bot, hub: &mut Hub, world: &mut World, now| {
            bot.tick(hub, world, &profile, now)
        };
        assert!(matches!(
            tick(&mut bot, &mut hub, &mut world, 2000),
            (true, None)
        ));
        die(&mut world, "Pusher", 3000);
        assert!(matches!(
            tick(&mut bot, &mut hub, &mut world, 3000),
            (false, None)
        ));
        revive(&mut world, 4000);
        assert!(matches!(
            tick(&mut bot, &mut hub, &mut world, 4000),
            (false, Some(FleetAsk::Pause(_)))
        ));
        assert!(matches!(
            tick(&mut bot, &mut hub, &mut world, 5000),
            (false, None)
        ));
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
