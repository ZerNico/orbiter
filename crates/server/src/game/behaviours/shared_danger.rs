//! Shared Danger: what one account meets, the others on its game server know of, through the
//! fleet ([`crate::game::fleet`]). Every account tells who killed it and which enemy players fire
//! at it; with the behaviour on, its Safety runs from the players who did that to the others on
//! sight for a while, it keeps off a map where one player killed ours again and again, and Anti
//! Push counts the others' deaths by a killer too ([`their_deaths`]). All of it on the account's
//! own game server only: player ids and names, and maps, mean nothing on another.

use std::collections::{BTreeSet, HashMap};
use std::sync::Arc;

use super::safety::{self, Safety};
use crate::api::{Profile, SharedDangerSettings};
use crate::game::company::home_map;
use crate::game::fleet::{ATTACKED_KEPT, News, Player, Scope, View, name_key};
use crate::game::world::{Ms, Unix, World, map_name, mins};

/// An enemy player still firing at the hero is told again after this long: often enough to
/// renew it, not every tick (each telling changes the server's view).
const TELL_AGAIN: Ms = 30_000;

#[derive(Default)]
pub struct SharedDanger {
    /// Enemy players that fired at the hero, when last told.
    told: HashMap<i32, Ms>,
    /// The fleet's danger as of its last view.
    danger: Danger,
    /// The map last kept off, to log it once.
    kept_off: Option<u32>,
}

/// What the fleet's view says, read once per view.
#[derive(Default)]
struct Danger {
    view: Arc<View>,
    /// When the other accounts were last attacked or killed by a player, by its id and by its
    /// name key.
    by_id: HashMap<i32, Unix>,
    by_key: HashMap<String, Unix>,
    /// When ours were killed, by map and killer's name key.
    kills: HashMap<(u32, String), Vec<Unix>>,
    /// The maps kept off: as of which settings (kills, minutes), and until when that holds
    /// (none: to be worked out).
    deadly: BTreeSet<u32>,
    deadly_for: (u32, u32),
    deadly_until: Option<Unix>,
}

impl Danger {
    fn of(view: &Arc<View>) -> Self {
        let mut danger = Danger {
            view: Arc::clone(view),
            ..Danger::default()
        };
        for told in view.others_news(Scope::Server) {
            let by = match &told.news {
                News::Attacked(by) | News::Killed(by) => by,
                News::Pushed(_) => continue,
            };
            if let Some(id) = by.id {
                let at = danger.by_id.entry(id).or_default();
                *at = (*at).max(told.at);
            }
            let at = danger.by_key.entry(by.key().to_owned()).or_default();
            *at = (*at).max(told.at);
        }
        // Its own deaths too: a map deadly to it is to the others.
        for told in view.news(Scope::Server) {
            if let (News::Killed(by), Some(map)) = (&told.news, told.map) {
                let key = (map, by.key().to_owned());
                danger.kills.entry(key).or_default().push(told.at);
            }
        }
        danger
    }

    /// The maps where one player killed ours `keep_off_kills` times within the last
    /// `keep_off_min`, worked out again only when a kill ages out of that or the settings
    /// change.
    fn deadly(&mut self, settings: &SharedDangerSettings, wall: Unix) {
        let set = (settings.keep_off_kills.max(1), settings.keep_off_min);
        if set == self.deadly_for && self.deadly_until.is_some_and(|until| wall < until) {
            return;
        }
        let window = mins(set.1) as Unix;
        self.deadly.clear();
        self.deadly_until = Some(Unix::MAX);
        for ((map, _), times) in &self.kills {
            let live: Vec<Unix> = times
                .iter()
                .copied()
                .filter(|&at| at + window > wall)
                .collect();
            if live.len() >= set.0 as usize {
                self.deadly.insert(*map);
            }
            // The set changes no sooner than the first of these ages out.
            if let Some(first) = live.iter().map(|at| at + window).min() {
                self.deadly_until = self.deadly_until.map(|u| u.min(first));
            }
        }
        self.deadly_for = set;
    }
}

impl SharedDanger {
    /// What the account tells the fleet, whatever its settings: the player who killed it (once
    /// per death, the kill screen keeping it), and the enemy players firing at it (again every
    /// [`TELL_AGAIN`] while they go on).
    pub fn tell(&mut self, world: &mut World, profile: &Profile, now: Ms, news: &mut Vec<News>) {
        // Once the kill screen says who: the hero's destruction comes first, nameless.
        if let Some(death) = &mut world.death
            && !death.options.is_empty()
            && !death.told
        {
            death.told = true;
            let name = death.killer.trim();
            if !name.is_empty() && matches!(death.cause.as_str(), "PLAYER" | "MISC") {
                let key = name_key(name);
                let id = (world.ships.values())
                    .find(|s| !s.npc && name_key(&s.name) == key)
                    .map(|s| s.user_id);
                news.push(News::Killed(Player::new(id, name)));
            }
        }
        let Some(hero) = world.hero_id() else { return };
        (self.told).retain(|_, at| now.saturating_sub(*at) < TELL_AGAIN);
        for id in safety::enemies(world, profile) {
            let Some(ship) = world.ships.get(&id) else {
                continue;
            };
            if !ship.fires_at(hero) || self.told.contains_key(&id) {
                continue;
            }
            self.told.insert(id, now);
            news.push(News::Attacked(Player::new(Some(id), &ship.name)));
        }
    }

    /// Reads the fleet's view again once it changed, and the maps kept off as they age: once a
    /// tick, before the rest. On another game server, the safety forgets every enemy it
    /// remembered: those ids are other players there.
    pub fn update(&mut self, world: &World, profile: &Profile, wall: Unix, safety: &mut Safety) {
        if !Arc::ptr_eq(&self.danger.view, &world.fleet) {
            if self.danger.view.server() != world.fleet.server() {
                safety.forget();
            }
            self.danger = Danger::of(&world.fleet);
        }
        let settings = &profile.behaviours.shared_danger;
        if settings.enabled && settings.keep_off {
            self.danger.deadly(settings, wall);
        }
    }

    /// The enemy players in sight who fired at or killed another of ours on this game server
    /// within the last `remember_min` are remembered by the safety as if they'd fired at us, as
    /// long as that. Its own attackers are the safety's own. `wall`: now, on the fleet's clock.
    pub fn warn(&self, world: &World, profile: &Profile, wall: Unix, now: Ms, safety: &mut Safety) {
        let settings = &profile.behaviours.shared_danger;
        let danger = &self.danger;
        if !settings.enabled || danger.by_id.is_empty() && danger.by_key.is_empty() {
            return;
        }
        let remember = mins(settings.remember_min).min(ATTACKED_KEPT as Ms) as Unix;
        for id in safety::enemies(world, profile) {
            let Some(ship) = world.ships.get(&id) else {
                continue;
            };
            let by_name = || (!danger.by_key.is_empty()).then(|| name_key(&ship.name));
            let at = (danger.by_id.get(&id).copied())
                .max(by_name().and_then(|key| danger.by_key.get(&key).copied()));
            if let Some(until) = at.map(|at| at + remember)
                && until > wall
            {
                safety.remember(id, now + (until - wall) as Ms);
            }
        }
    }

    /// The map to travel to: `target`, unless it's kept off ([`Self::keeps_off`]); then the
    /// company's home map, or none (where the hero is) if that's kept off too.
    pub fn steer(&mut self, world: &World, profile: &Profile, target: Option<u32>) -> Option<u32> {
        let Some(map) = target.filter(|&m| self.keeps_off(profile, m)) else {
            self.kept_off = None;
            return target;
        };
        let home = home_map(world.faction()).filter(|&h| !self.keeps_off(profile, h));
        if self.kept_off != Some(map) {
            self.kept_off = Some(map);
            tracing::warn!("shared danger: keeping off {}", map_name(map));
        }
        home
    }

    /// With "Keep off deadly maps", whether one player killed ours on `map` (of this game
    /// server) `keep_off_kills` times within the last `keep_off_min`, as of the last
    /// [`Self::update`].
    pub fn keeps_off(&self, profile: &Profile, map: u32) -> bool {
        let settings = &profile.behaviours.shared_danger;
        settings.enabled && settings.keep_off && self.danger.deadly.contains(&map)
    }
}

/// How many times `killer` killed the other accounts on this game server since `since` (unix
/// ms), as they told it.
pub fn their_deaths(view: &View, killer: &str, since: Unix) -> usize {
    let killer = name_key(killer);
    (view.others_news(Scope::Server))
        .filter(|t| t.at > since)
        .filter(|t| matches!(&t.news, News::Killed(by) if by.key() == killer))
        .count()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::bot::Orders;
    use crate::game::fleet::{Hub, Presence, Report};
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{
        AttackLaserRunCommand, DestructionCause, DestructionTypeModule, JumpgateCreateCommand,
        KillScreenOptionModule, KillScreenOptionTypeModule, KillScreenPostCommand, Message,
        OptionType, ShipCreateCommand, ShipInitializationCommand,
    };

    /// A hero of faction 1 with user id `id` at 1000/1000, a portal at 2000/1000.
    fn world(id: i32) -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: id,
            userName: format!("hero{id}"),
            factionId: 1,
            x: 1000,
            y: 1000,
            speed: 300,
            hitPoints: 1000,
            hitMax: 1000,
            ..Default::default()
        });
        world.apply(
            &Message::JumpgateCreateCommand(JumpgateCreateCommand {
                gateId: 1,
                x: 2000,
                y: 1000,
                ..Default::default()
            }),
            0,
        );
        world
    }

    fn ship(world: &mut World, id: i32, name: &str, faction: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: name.into(),
                factionId: faction,
                x: 1800,
                y: 1000,
                ..Default::default()
            },
        );
    }

    fn enemy(world: &mut World, id: i32, name: &str) {
        ship(world, id, name, 2);
    }

    fn fire(world: &mut World, from: i32, at: i32) {
        world.apply(
            &Message::AttackLaserRunCommand(AttackLaserRunCommand {
                attackerId: from,
                targetId: at,
                ..Default::default()
            }),
            0,
        );
    }

    fn die(world: &mut World, killer: &str, now: Ms) {
        world.apply(
            &Message::KillScreenPostCommand(KillScreenPostCommand {
                killerName: killer.into(),
                cause: Some(Box::new(DestructionTypeModule {
                    cause: DestructionCause::PLAYER,
                })),
                options: vec![Some(Box::new(KillScreenOptionModule {
                    repairType: Some(Box::new(KillScreenOptionTypeModule {
                        repairTypeValue: OptionType::BASIC_REPAIR,
                    })),
                    affordableForPlayer: true,
                    ..Default::default()
                }))],
                ..Default::default()
            }),
            now,
        );
    }

    /// The world's account on `map`, telling `news`.
    fn report(world: &World, map: u32, news: Vec<News>) -> Report {
        let hero = world.hero.as_ref().unwrap();
        Report {
            presence: Some(Presence {
                name: hero.name.clone(),
                user_id: hero.user_id,
                map: Some(map),
                group_leader: None,
                gate: None,
                running: true,
            }),
            news,
        }
    }

    fn killed(by: &str) -> News {
        News::Killed(Player::new(None, by))
    }

    /// Whether the safety, told by the fleet, flies off at `now` (`wall` on the fleet's clock).
    fn flees(world: &World, profile: &Profile, wall: Unix, now: Ms) -> bool {
        let mut safety = Safety::new(1);
        let mut danger = SharedDanger::default();
        danger.update(world, profile, wall, &mut safety);
        danger.warn(world, profile, wall, now, &mut safety);
        !safety.tick(world, profile, now, &mut Orders::default())
    }

    /// One account tells, through the hub, of an enemy firing at it; another account's Safety
    /// runs from that enemy on sight, though it never fired at that one, and for
    /// `remember_min` only.
    #[test]
    fn an_enemy_firing_at_one_account_is_fled_by_another() {
        let profile = Profile::default();
        let mut hub = Hub::default();
        let mut a = world(1);
        enemy(&mut a, 9, "Pusher");
        fire(&mut a, 9, 1);
        let mut news = Vec::new();
        let mut danger = SharedDanger::default();
        danger.tell(&mut a, &profile, 0, &mut news);
        // Told once, not again every tick.
        danger.tell(&mut a, &profile, 100, &mut news);
        assert_eq!(news.len(), 1);
        hub.exchange("a", "de2", report(&a, 15, news), 0);

        let mut b = world(2);
        enemy(&mut b, 9, "Pusher");
        b.fleet = hub.exchange("b", "de2", report(&b, 16, vec![]), 0);
        // Nothing fires at b: alone, it would stay.
        assert!(Safety::new(1).tick(&b, &profile, 0, &mut Orders::default()));
        assert!(flees(&b, &profile, 0, 0));
        // Past the remember time, no more.
        let late = mins(profile.behaviours.shared_danger.remember_min);
        assert!(!flees(&b, &profile, late as Unix, late));
        // Off: not run from.
        let mut off = profile.clone();
        off.behaviours.shared_danger.enabled = false;
        assert!(!flees(&b, &off, 0, 0));
        // Its own news doesn't feed its own safety: that's the safety's own memory.
        a.ships.get_mut(&9).unwrap().laser_target = None;
        a.fleet = hub.exchange("a", "de2", report(&a, 15, vec![]), 0);
        assert!(!flees(&a, &profile, 0, 0));
    }

    /// The same map id and player id on another game server is another universe: nothing.
    #[test]
    fn nothing_crosses_to_another_game_server() {
        let mut profile = Profile::default();
        profile.behaviours.shared_danger.keep_off = true;
        profile.behaviours.shared_danger.keep_off_kills = 1;
        let mut hub = Hub::default();
        let mut a = world(1);
        enemy(&mut a, 9, "Pusher");
        fire(&mut a, 9, 1);
        let mut news = vec![killed("Pusher")];
        SharedDanger::default().tell(&mut a, &profile, 0, &mut news);
        hub.exchange("a", "de2", report(&a, 15, news), 0);

        let mut b = world(2);
        enemy(&mut b, 9, "Pusher");
        b.fleet = hub.exchange("b", "de1", report(&b, 15, vec![]), 0);
        assert!(!flees(&b, &profile, 0, 0));
        let mut danger = SharedDanger::default();
        danger.update(&b, &profile, 0, &mut Safety::new(1));
        assert_eq!(danger.steer(&b, &profile, Some(15)), Some(15));
        assert_eq!(their_deaths(&b.fleet, "Pusher", -1), 0);
        // On a's own server, all three.
        b.fleet = hub.exchange("b", "de2", report(&b, 15, vec![]), 0);
        assert!(flees(&b, &profile, 0, 0));
        danger.update(&b, &profile, 0, &mut Safety::new(1));
        assert_eq!(danger.steer(&b, &profile, Some(15)), Some(1));
        assert_eq!(their_deaths(&b.fleet, "Pusher", -1), 1);
    }

    /// The kill screen only names the killer: it's known by name when it comes in sight, by
    /// another account and on another map too; an ally of that name isn't fled.
    #[test]
    fn a_killer_is_known_by_name() {
        let profile = Profile::default();
        let mut a = world(1);
        die(&mut a, " Pusher ", 1000);
        let mut news = Vec::new();
        let mut danger = SharedDanger::default();
        danger.tell(&mut a, &profile, 1000, &mut news);
        danger.tell(&mut a, &profile, 1100, &mut news);
        assert_eq!(news, [killed("Pusher")]);
        let mut hub = Hub::default();
        hub.exchange("a", "de2", report(&a, 15, news), 0);
        let mut b = world(2);
        enemy(&mut b, 9, "pusher");
        enemy(&mut b, 10, "Bystander");
        b.fleet = hub.exchange("b", "de2", report(&b, 16, vec![]), 0);
        assert!(flees(&b, &profile, 0, 0));
        // The bystander alone isn't run from.
        b.ships.remove(&9);
        assert!(!flees(&b, &profile, 0, 0));
        // Nor an ally that goes by the killer's name.
        ship(&mut b, 9, "Pusher", 1);
        assert!(!flees(&b, &profile, 0, 0));
    }

    /// A bot started again (a new Crew) while the kill screen is still up doesn't tell the
    /// death again; a death on the next life is told.
    #[test]
    fn a_death_is_told_once_across_bot_restarts() {
        let profile = Profile::default();
        let mut world = world(1);
        die(&mut world, "Pusher", 1000);
        let mut news = Vec::new();
        SharedDanger::default().tell(&mut world, &profile, 1000, &mut news);
        SharedDanger::default().tell(&mut world, &profile, 1100, &mut news);
        // The server sends the kill screen again: the same death.
        die(&mut world, "Pusher", 1200);
        SharedDanger::default().tell(&mut world, &profile, 1200, &mut news);
        assert_eq!(news.len(), 1);
        world.death = None;
        die(&mut world, "Pusher", 9000);
        SharedDanger::default().tell(&mut world, &profile, 9000, &mut news);
        assert_eq!(news.len(), 2);
    }

    /// A reconnect while dead (a fresh world, the kill screen sent again) is the same death:
    /// not told again. Back alive, the next death is.
    #[test]
    fn a_death_is_told_once_across_a_reconnect() {
        let profile = Profile::default();
        let mut old = world(1);
        die(&mut old, "Pusher", 1000);
        let mut news = Vec::new();
        SharedDanger::default().tell(&mut old, &profile, 1000, &mut news);
        let mut new = World::default();
        new.carry_on(old.carried());
        die(&mut new, "Pusher", 5000);
        SharedDanger::default().tell(&mut new, &profile, 5000, &mut news);
        assert_eq!(news.len(), 1);
        new.apply(
            &Message::ShipInitializationCommand(ShipInitializationCommand {
                userId: 1,
                hitPoints: 1000,
                hitMax: 1000,
                ..Default::default()
            }),
            6000,
        );
        die(&mut new, "Pusher", 9000);
        SharedDanger::default().tell(&mut new, &profile, 9000, &mut news);
        assert_eq!(news.len(), 2);
    }

    /// One of ours on another side, firing at another of ours, isn't fled.
    #[test]
    fn our_own_accounts_arent_fled() {
        let profile = Profile::default();
        let mut hub = Hub::default();
        let mut a = world(1);
        enemy(&mut a, 2, "hero2");
        fire(&mut a, 2, 1);
        let mut news = Vec::new();
        SharedDanger::default().tell(&mut a, &profile, 0, &mut news);
        assert_eq!(news.len(), 1);
        hub.exchange("a", "de2", report(&a, 15, news), 0);
        hub.exchange("b", "de2", report(&world(2), 15, vec![]), 0);
        let mut c = world(3);
        enemy(&mut c, 2, "hero2");
        // Long after b's presence lapsed, b's hero is still ours.
        c.fleet = hub.exchange("c", "de2", report(&c, 15, vec![]), 60_000);
        assert!(!flees(&c, &profile, 60_000, 60_000));
    }

    /// A map where one player killed ours 3 times within 30 minutes is kept off: the home map
    /// instead, until the kills are that old; Safety doesn't fly back into it either.
    #[test]
    fn a_map_with_repeat_kills_by_one_player_is_kept_off() {
        let mut profile = Profile::default();
        profile.behaviours.shared_danger.keep_off = true;
        let mut world = world(1);
        let mut hub = Hub::default();
        let news = vec![killed("Pusher"), killed("Other"), killed("pusher")];
        hub.exchange("a", "de2", report(&world, 15, news), 0);
        world.fleet = hub.exchange("b", "de2", Report::default(), 0);
        let mut danger = SharedDanger::default();
        let mut safety = Safety::new(1);
        danger.update(&world, &profile, 0, &mut safety);
        assert_eq!(danger.steer(&world, &profile, Some(15)), Some(15));
        let third = vec![killed("PUSHER")];
        hub.exchange("c", "de2", report(&world, 15, third), 60_000);
        world.fleet = hub.exchange("b", "de2", Report::default(), 60_000);
        danger.update(&world, &profile, 60_000, &mut safety);
        assert_eq!(danger.steer(&world, &profile, Some(15)), Some(1));
        assert_eq!(danger.steer(&world, &profile, Some(16)), Some(16));
        assert_eq!(danger.steer(&world, &profile, None), None);
        assert!(danger.keeps_off(&profile, 15));
        // Off: travelled to.
        let mut off = profile.clone();
        off.behaviours.shared_danger.keep_off = false;
        assert_eq!(danger.steer(&world, &off, Some(15)), Some(15));
        // Still within the window, nothing's worked out again; then the first two age out: one
        // left.
        danger.update(&world, &profile, 60_001, &mut safety);
        assert!(danger.keeps_off(&profile, 15));
        let later = mins(30u32) as Unix;
        danger.update(&world, &profile, later, &mut safety);
        assert_eq!(danger.steer(&world, &profile, Some(15)), Some(15));
        // Fewer kills needed: worked out again at once.
        profile.behaviours.shared_danger.keep_off_kills = 1;
        danger.update(&world, &profile, later, &mut safety);
        assert!(danger.keeps_off(&profile, 15));
    }

    /// On another game server, the safety forgets the enemies it remembered: those ids are
    /// other players there.
    #[test]
    fn another_game_server_forgets_the_enemies_remembered() {
        let profile = Profile::default();
        let mut hub = Hub::default();
        let mut world = world(1);
        enemy(&mut world, 9, "Pusher");
        world.fleet = hub.exchange("a", "de2", report(&world, 15, vec![]), 0);
        let remembered = |server: &str, hub: &mut Hub, world: &mut World| {
            let mut danger = SharedDanger::default();
            let mut safety = Safety::new(1);
            danger.update(world, &profile, 0, &mut safety);
            safety.remember(9, 60_000);
            world.fleet = hub.exchange("a", server, report(world, 15, vec![]), 0);
            danger.update(world, &profile, 0, &mut safety);
            !safety.tick(world, &profile, 100, &mut Orders::default())
        };
        assert!(remembered("de2", &mut hub, &mut world));
        assert!(!remembered("de1", &mut hub, &mut world));
    }

    #[test]
    fn their_deaths_are_the_others_kills_by_that_player_since() {
        let mut hub = Hub::default();
        let others = vec![killed("Pusher"), killed("Other")];
        hub.exchange("a", "de2", report(&world(1), 15, others), 1000);
        let mine = vec![killed("Pusher")];
        hub.exchange("b", "de2", report(&world(2), 15, mine), 2000);
        let view = hub.exchange("b", "de2", Report::default(), 3000);
        assert_eq!(their_deaths(&view, " pusher", 0), 1);
        assert_eq!(their_deaths(&view, "pusher", 1000), 0);
    }
}
