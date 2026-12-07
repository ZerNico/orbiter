//! Shared Danger: what one account meets, the others on its game server know of, through the
//! fleet ([`crate::game::fleet`]). Every account tells who killed it and which enemy players fire
//! at it; with the behaviour on, its Safety runs from those players on sight for a while, it keeps
//! off a map where one player killed ours again and again, and Anti Push counts the others' deaths
//! by a killer too ([`their_deaths`]). All of it on the account's own game server only: player
//! ids and names, and maps, mean nothing on another.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::safety::{self, Safety};
use crate::api::{Profile, SharedDangerSettings};
use crate::game::company::home_map;
use crate::game::fleet::{News, Player, Scope, View};
use crate::game::world::{Ms, Unix, World, map_name, mins};

/// An enemy player still firing at the hero is told again after this long.
const TELL_AGAIN: Ms = 30_000;

#[derive(Default)]
pub struct SharedDanger {
    /// Enemy players that fired at the hero, when last told.
    told: HashMap<i32, Ms>,
    /// The kill screen last told.
    seen_death: Option<Ms>,
    /// The map last kept off, to log it once.
    kept_off: Option<u32>,
}

impl SharedDanger {
    /// What the account tells the fleet, whatever its settings: the player who killed it, and the
    /// enemy players firing at it (again every [`TELL_AGAIN`] while they go on).
    pub fn tell(&mut self, world: &World, profile: &Profile, now: Ms, news: &mut Vec<News>) {
        // Once the kill screen says who: the hero's destruction comes first, nameless.
        if let Some(death) = &world.death
            && !death.options.is_empty()
            && self.seen_death != Some(death.at)
        {
            self.seen_death = Some(death.at);
            let name = death.killer.trim();
            if !name.is_empty() && matches!(death.cause.as_str(), "PLAYER" | "MISC") {
                let id = (world.ships.values())
                    .find(|s| !s.npc && key(&s.name) == key(name))
                    .map(|s| s.user_id);
                news.push(News::Killed(Player {
                    id,
                    name: name.to_owned(),
                }));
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
            news.push(News::Attacked(Player {
                id: Some(id),
                name: ship.name.trim().to_owned(),
            }));
        }
    }

    /// The players in sight who fired at or killed one of ours on this game server within the
    /// last `remember_min` are remembered by the safety as if they'd fired at us, as long as
    /// that. `wall`: now, on the fleet's clock.
    pub fn warn(&self, world: &World, profile: &Profile, wall: Unix, now: Ms, safety: &mut Safety) {
        let settings = &profile.behaviours.shared_danger;
        if !settings.enabled {
            return;
        }
        let fleet = &world.fleet;
        let remember = mins(settings.remember_min) as Unix;
        let mut by_id: HashMap<i32, Unix> = HashMap::new();
        let mut by_name: HashMap<String, Unix> = HashMap::new();
        for told in fleet.news(Scope::Server) {
            let until = told.at + remember;
            if until <= wall {
                continue;
            }
            let (News::Attacked(by) | News::Killed(by)) = &told.news;
            if let Some(id) = by.id {
                let at = by_id.entry(id).or_default();
                *at = (*at).max(until);
            }
            let at = by_name.entry(key(&by.name)).or_default();
            *at = (*at).max(until);
        }
        if by_id.is_empty() && by_name.is_empty() {
            return;
        }
        let ours = |id: i32| fleet.mates(Scope::Server).any(|m| m.presence.user_id == id);
        for ship in world.ships.values().filter(|s| !s.npc && !ours(s.user_id)) {
            let until =
                (by_id.get(&ship.user_id).copied()).max(by_name.get(&key(&ship.name)).copied());
            if let Some(until) = until {
                safety.remember(ship.user_id, now + (until - wall) as Ms);
            }
        }
    }

    /// The map to travel to: `target`, unless it's kept off ([`kept_off`]); then the company's
    /// home map, or none (where the hero is) if that's kept off too.
    pub fn steer(
        &mut self,
        world: &World,
        profile: &Profile,
        wall: Unix,
        target: Option<u32>,
    ) -> Option<u32> {
        let settings = &profile.behaviours.shared_danger;
        let off = if settings.enabled && settings.keep_off {
            kept_off(&world.fleet, settings, wall)
        } else {
            BTreeSet::new()
        };
        let Some(map) = target.filter(|m| off.contains(m)) else {
            self.kept_off = None;
            return target;
        };
        let home = home_map(world.faction()).filter(|h| !off.contains(h));
        if self.kept_off != Some(map) {
            self.kept_off = Some(map);
            tracing::warn!("shared danger: keeping off {}", map_name(map));
        }
        home
    }
}

/// The maps of this game server where one player killed our accounts `keep_off_kills` times
/// within the last `keep_off_min`.
fn kept_off(view: &View, settings: &SharedDangerSettings, wall: Unix) -> BTreeSet<u32> {
    let since = wall - mins(settings.keep_off_min) as Unix;
    let mut kills: BTreeMap<(u32, String), u32> = BTreeMap::new();
    for told in view.news(Scope::Server).filter(|t| t.at > since) {
        if let (News::Killed(by), Some(map)) = (&told.news, told.map) {
            *kills.entry((map, key(&by.name))).or_default() += 1;
        }
    }
    (kills.into_iter())
        .filter(|(_, n)| *n >= settings.keep_off_kills.max(1))
        .map(|((map, _), _)| map)
        .collect()
}

/// How many times `killer` killed the other accounts on this game server since `since` (unix
/// ms), as they told it.
pub fn their_deaths(view: &View, killer: &str, since: Unix) -> usize {
    let killer = key(killer);
    (view.theirs(Scope::Server))
        .filter(|t| t.at > since)
        .filter(|t| matches!(&t.news, News::Killed(by) if key(&by.name) == killer))
        .count()
}

/// A player's name as compared: trimmed, lower case.
fn key(name: &str) -> String {
    name.trim().to_lowercase()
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

    fn enemy(world: &mut World, id: i32, name: &str) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: name.into(),
                factionId: 2,
                x: 1800,
                y: 1000,
                ..Default::default()
            },
        );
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
                group_leader: 0,
                gate: None,
            }),
            news,
        }
    }

    fn killed(by: &str) -> News {
        News::Killed(Player {
            id: None,
            name: by.into(),
        })
    }

    /// Whether the safety, told by the fleet, flies off at `now` (`wall` on the fleet's clock).
    fn flees(world: &World, profile: &Profile, wall: Unix, now: Ms) -> bool {
        let mut safety = Safety::new(1);
        SharedDanger::default().warn(world, profile, wall, now, &mut safety);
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
        danger.tell(&a, &profile, 0, &mut news);
        // Told once, not again every tick.
        danger.tell(&a, &profile, 100, &mut news);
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
        SharedDanger::default().tell(&a, &profile, 0, &mut news);
        hub.exchange("a", "de2", report(&a, 15, news), 0);

        let mut b = world(2);
        enemy(&mut b, 9, "Pusher");
        b.fleet = hub.exchange("b", "de1", report(&b, 15, vec![]), 0);
        assert!(!flees(&b, &profile, 0, 0));
        let mut danger = SharedDanger::default();
        assert_eq!(danger.steer(&b, &profile, 0, Some(15)), Some(15));
        assert_eq!(their_deaths(&b.fleet, "Pusher", -1), 0);
        // On a's own server, all three.
        b.fleet = hub.exchange("b", "de2", report(&b, 15, vec![]), 0);
        assert!(flees(&b, &profile, 0, 0));
        assert_eq!(danger.steer(&b, &profile, 0, Some(15)), Some(1));
        assert_eq!(their_deaths(&b.fleet, "Pusher", -1), 1);
    }

    /// The kill screen only names the killer: it's known by name when it comes in sight, by
    /// another account and on another map too.
    #[test]
    fn a_killer_is_known_by_name() {
        let profile = Profile::default();
        let mut a = world(1);
        die(&mut a, " Pusher ", 1000);
        let mut news = Vec::new();
        let mut danger = SharedDanger::default();
        danger.tell(&a, &profile, 1000, &mut news);
        danger.tell(&a, &profile, 1100, &mut news);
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
        SharedDanger::default().tell(&a, &profile, 0, &mut news);
        assert_eq!(news.len(), 1);
        hub.exchange("a", "de2", report(&a, 15, news), 0);
        hub.exchange("b", "de2", report(&world(2), 15, vec![]), 0);
        let mut c = world(3);
        enemy(&mut c, 2, "hero2");
        c.fleet = hub.exchange("c", "de2", report(&c, 15, vec![]), 0);
        assert!(!flees(&c, &profile, 0, 0));
    }

    /// A map where one player killed ours 3 times within 30 minutes is kept off: the home map
    /// instead, until the kills are that old.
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
        assert_eq!(danger.steer(&world, &profile, 0, Some(15)), Some(15));
        let third = vec![killed("PUSHER")];
        hub.exchange("c", "de2", report(&world, 15, third), 60_000);
        world.fleet = hub.exchange("b", "de2", Report::default(), 60_000);
        assert_eq!(danger.steer(&world, &profile, 60_000, Some(15)), Some(1));
        assert_eq!(danger.steer(&world, &profile, 60_000, Some(16)), Some(16));
        assert_eq!(danger.steer(&world, &profile, 60_000, None), None);
        // Off: travelled to.
        let mut off = profile.clone();
        off.behaviours.shared_danger.keep_off = false;
        assert_eq!(danger.steer(&world, &off, 60_000, Some(15)), Some(15));
        // The first two aged out: one left.
        let later = mins(30u32) as Unix;
        assert_eq!(danger.steer(&world, &profile, later, Some(15)), Some(15));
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
