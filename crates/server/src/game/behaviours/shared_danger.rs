//! Shared Danger: what one account meets, the others on its game server know of, through the
//! hub ([`crate::game::hub`]). Every account tells who killed it ([`Killed`]) and which enemy
//! players fire at it ([`Attacked`]); with the behaviour on, its Safety runs from the players who
//! did that to the others on sight for a while, and it keeps off a map where one player killed
//! ours again and again. Anti Push counts the deaths too. All of it on the account's own game
//! server only: player ids and names, and maps, mean nothing on another.

use std::collections::{BTreeSet, HashMap};
use std::time::Duration;

use super::safety::{self, Safety};
use crate::api::{Profile, SharedDangerSettings};
use crate::game::company::home_map;
use crate::game::hub::{Event, Foe, NameKey, Notes, Peer, Stamp, View};
use crate::game::world::{Ms, World, map_name, mins};

/// An enemy player still firing at the hero is told again after this long: often enough to
/// renew it, not every tick (each telling changes the server's view).
const TELL_AGAIN: Ms = 30_000;

/// An enemy player fired at one of ours: told again while it goes on, which renews the one told
/// before.
#[derive(Clone, Debug, PartialEq)]
pub struct Attacked {
    pub foe: Foe,
}

impl Event for Attacked {
    /// The longest "Flee attackers for".
    const KEEP: Duration = Duration::from_secs(2 * 3600);

    fn renews(&self, earlier: &Self) -> bool {
        self.foe == earlier.foe
    }

    fn about(&self) -> Option<&Foe> {
        Some(&self.foe)
    }
}

/// A player killed one of ours, which `died` then (on that account's clock: one death, however
/// often a bot tells it, a reconnect while dead keeping that time). Anti Push counts the other
/// accounts' deaths from these, so they're told whatever Shared Danger's settings.
#[derive(Clone, Debug, PartialEq)]
pub struct Killed {
    pub foe: Foe,
    pub died: Ms,
}

impl Event for Killed {
    /// The longest Anti Push window.
    const KEEP: Duration = Duration::from_secs(24 * 3600);

    fn about(&self) -> Option<&Foe> {
        Some(&self.foe)
    }

    fn identity(&self) -> Option<u64> {
        Some(self.died)
    }
}

#[derive(Default)]
pub struct SharedDanger {
    /// Enemy players that fired at the hero, when last told.
    told: HashMap<i32, Ms>,
    /// The death last told, by its time.
    death_told: Option<Ms>,
    /// The hub's danger as of its last change.
    danger: Danger,
    /// The map last kept off, to log it once.
    kept_off: Option<u32>,
}

/// What the hub's view says, read once per change.
#[derive(Default)]
struct Danger {
    view: View,
    /// When the other accounts were last attacked or killed by a player, by its id and by its
    /// name.
    by_id: HashMap<i32, Stamp>,
    by_key: HashMap<NameKey, Stamp>,
    /// When ours were killed, by map and killer.
    kills: HashMap<(u32, NameKey), Vec<Stamp>>,
    /// The maps kept off: as of which settings (kills, minutes), and until when that holds
    /// (none: to be worked out).
    deadly: BTreeSet<u32>,
    deadly_for: (u32, u32),
    deadly_until: Option<Stamp>,
}

impl Danger {
    fn of(view: &View) -> Self {
        let mut danger = Danger {
            view: view.clone(),
            ..Danger::default()
        };
        let me = view.me().map(|m| &m.account);
        let theirs = |by: &Peer| Some(&by.account) != me;
        let mut note = |foe: &Foe, at: Stamp| {
            if let Some(id) = foe.user_id() {
                let last = danger.by_id.entry(id).or_default();
                *last = (*last).max(at);
            }
            let last = danger.by_key.entry(foe.key().clone()).or_default();
            *last = (*last).max(at);
        };
        let server = view.on_server();
        for told in server.events::<Attacked>().filter(|e| theirs(&e.by)) {
            note(&told.value.foe, told.at);
        }
        for told in server.events::<Killed>() {
            if theirs(&told.by) {
                note(&told.value.foe, told.at);
            }
            // Its own deaths too: a map deadly to it is to the others.
            if let Some(map) = told.map {
                let key = (map, told.value.foe.key().clone());
                danger.kills.entry(key).or_default().push(told.at);
            }
        }
        danger
    }

    /// The maps where one player killed ours `keep_off_kills` times within the last
    /// `keep_off_min`, worked out again only when a kill ages out of that or the settings
    /// change.
    fn deadly(&mut self, settings: &SharedDangerSettings, now: Stamp) {
        let set = (settings.keep_off_kills.max(1), settings.keep_off_min);
        if set == self.deadly_for && self.deadly_until.is_some_and(|until| now < until) {
            return;
        }
        let window = Duration::from_millis(mins(set.1));
        self.deadly.clear();
        self.deadly_until = Some(Stamp(u64::MAX));
        for ((map, _), times) in &self.kills {
            let live: Vec<Stamp> = (times.iter())
                .map(|at| at.after(window))
                .filter(|&until| until > now)
                .collect();
            if live.len() >= set.0 as usize {
                self.deadly.insert(*map);
            }
            // The set changes no sooner than the first of these ages out.
            if let Some(first) = live.iter().min() {
                self.deadly_until = self.deadly_until.map(|u| u.min(*first));
            }
        }
        self.deadly_for = set;
    }
}

impl SharedDanger {
    /// What the account tells the others, whatever its settings (Anti Push counts the other
    /// accounts' deaths from it, Shared Danger on or off): the player who killed it (once per
    /// death), and the enemy players firing at it (again every [`TELL_AGAIN`] while they go on).
    /// Never one of ours.
    pub fn tell(&mut self, world: &World, profile: &Profile, now: Ms, notes: &mut Notes) {
        // Once the kill screen says who: the hero's destruction comes first, nameless.
        if let Some(death) = &world.death
            && !death.options.is_empty()
            && self.death_told != Some(death.at)
        {
            self.death_told = Some(death.at);
            let name = death.killer.trim();
            if !name.is_empty() && matches!(death.cause.as_str(), "PLAYER" | "MISC") {
                let key = NameKey::of(name);
                let id = (world.ships.values())
                    .find(|s| !s.npc && NameKey::of(&s.name) == key)
                    .map(|s| s.user_id);
                if let Some(foe) = world.hub.foe(id, name) {
                    notes.tell(Killed {
                        foe,
                        died: death.at,
                    });
                }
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
            if let Some(foe) = world.hub.foe(Some(id), &ship.name) {
                notes.tell(Attacked { foe });
            }
        }
    }

    /// Reads the hub's view again once it changed, and the maps kept off as they age: once a
    /// tick, before the rest. On another game server, the safety forgets every enemy it
    /// remembered: those ids are other players there.
    pub fn update(&mut self, world: &World, profile: &Profile, safety: &mut Safety) {
        if !self.danger.view.same(&world.hub) {
            if self.danger.view.server() != world.hub.server() {
                safety.forget();
            }
            self.danger = Danger::of(&world.hub);
        }
        let settings = &profile.behaviours.shared_danger;
        if settings.enabled && settings.keep_off {
            self.danger.deadly(settings, world.hub.now());
        }
    }

    /// The enemy players in sight who fired at or killed another of ours on this game server
    /// within the last `remember_min` are remembered by the safety as if they'd fired at us, as
    /// long as that. Its own attackers are the safety's own.
    pub fn warn(&self, world: &World, profile: &Profile, now: Ms, safety: &mut Safety) {
        let settings = &profile.behaviours.shared_danger;
        let danger = &self.danger;
        if !settings.enabled || danger.by_id.is_empty() && danger.by_key.is_empty() {
            return;
        }
        let remember = Duration::from_millis(mins(settings.remember_min)).min(Attacked::KEEP);
        let wall = world.hub.now();
        for id in safety::enemies(world, profile) {
            let Some(ship) = world.ships.get(&id) else {
                continue;
            };
            let by_name = || (!danger.by_key.is_empty()).then(|| NameKey::of(&ship.name));
            let at = (danger.by_id.get(&id).copied())
                .max(by_name().and_then(|key| danger.by_key.get(&key).copied()));
            if let Some(until) = at.map(|at| at.after(remember))
                && until > wall
            {
                safety.remember(id, now + until.since(wall).as_millis() as Ms);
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::bot::Orders;
    use crate::game::hub::Hub;
    use crate::game::testing::{exchange, spawn, with_hero};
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

    /// `world`'s account `account` on de2's `map`: its notes in, its view out, at `now` ms on the
    /// fleet's clock.
    fn on_de2(hub: &mut Hub, account: &str, map: u32, world: &mut World, notes: Notes, now: u64) {
        exchange(hub, (account, "de2", map), world, notes, now);
    }

    /// A kill of one of ours by `by`, as told from `world`'s view (the `n`th death).
    fn killed(world: &World, by: &str, n: Ms) -> Killed {
        let foe = world.hub.foe(None, by).unwrap();
        Killed { foe, died: n }
    }

    fn telling(events: impl IntoIterator<Item = Killed>) -> Notes {
        let mut notes = Notes::default();
        events.into_iter().for_each(|e| notes.tell(e));
        notes
    }

    /// The deaths of ours that `world`'s view holds.
    fn deaths(world: &World) -> usize {
        world.hub.on_server().events::<Killed>().count()
    }

    /// Whether the safety, told by the hub, flies off at `now`.
    fn flees(world: &World, profile: &Profile, now: Ms) -> bool {
        let mut safety = Safety::new(1);
        let mut danger = SharedDanger::default();
        danger.update(world, profile, &mut safety);
        danger.warn(world, profile, now, &mut safety);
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
        on_de2(&mut hub, "a", 15, &mut a, Notes::default(), 0);
        enemy(&mut a, 9, "Pusher");
        fire(&mut a, 9, 1);
        let mut notes = Notes::default();
        let mut danger = SharedDanger::default();
        danger.tell(&a, &profile, 0, &mut notes);
        // Told once, not again every tick.
        danger.tell(&a, &profile, 100, &mut notes);
        assert_eq!(notes.len(), 1);
        on_de2(&mut hub, "a", 15, &mut a, notes, 0);

        let mut b = world(2);
        enemy(&mut b, 9, "Pusher");
        on_de2(&mut hub, "b", 16, &mut b, Notes::default(), 0);
        // Nothing fires at b: alone, it would stay.
        assert!(Safety::new(1).tick(&b, &profile, 0, &mut Orders::default()));
        assert!(flees(&b, &profile, 0));
        // Past the remember time, no more.
        let late = mins(profile.behaviours.shared_danger.remember_min);
        on_de2(&mut hub, "b", 16, &mut b, Notes::default(), late);
        assert!(!flees(&b, &profile, late));
        // Off: not run from.
        on_de2(&mut hub, "b", 16, &mut b, Notes::default(), 0);
        let mut off = profile.clone();
        off.behaviours.shared_danger.enabled = false;
        assert!(!flees(&b, &off, 0));
        // Its own news doesn't feed its own safety: that's the safety's own memory.
        a.ships.get_mut(&9).unwrap().laser_target = None;
        on_de2(&mut hub, "a", 15, &mut a, Notes::default(), 0);
        assert!(!flees(&a, &profile, 0));
    }

    /// The same map id and player id on another game server is another universe: nothing.
    #[test]
    fn nothing_crosses_to_another_game_server() {
        let mut profile = Profile::default();
        profile.behaviours.shared_danger.keep_off = true;
        profile.behaviours.shared_danger.keep_off_kills = 1;
        let mut hub = Hub::default();
        let mut a = world(1);
        on_de2(&mut hub, "a", 15, &mut a, Notes::default(), 0);
        enemy(&mut a, 9, "Pusher");
        fire(&mut a, 9, 1);
        let mut notes = telling([killed(&a, "Pusher", 1)]);
        SharedDanger::default().tell(&a, &profile, 0, &mut notes);
        on_de2(&mut hub, "a", 15, &mut a, notes, 0);

        let mut b = world(2);
        enemy(&mut b, 9, "Pusher");
        exchange(&mut hub, ("b", "de1", 15), &mut b, Notes::default(), 0);
        assert!(!flees(&b, &profile, 0));
        let mut danger = SharedDanger::default();
        danger.update(&b, &profile, &mut Safety::new(1));
        assert_eq!(danger.steer(&b, &profile, Some(15)), Some(15));
        assert_eq!(deaths(&b), 0);
        // On a's own server, all three.
        on_de2(&mut hub, "b", 15, &mut b, Notes::default(), 0);
        assert!(flees(&b, &profile, 0));
        danger.update(&b, &profile, &mut Safety::new(1));
        assert_eq!(danger.steer(&b, &profile, Some(15)), Some(1));
        assert_eq!(deaths(&b), 1);
    }

    /// The kill screen only names the killer: it's known by name when it comes in sight, by
    /// another account and on another map too; an ally of that name isn't fled.
    #[test]
    fn a_killer_is_known_by_name() {
        let profile = Profile::default();
        let mut hub = Hub::default();
        let mut a = world(1);
        on_de2(&mut hub, "a", 15, &mut a, Notes::default(), 0);
        die(&mut a, " Pusher ", 1000);
        let mut notes = Notes::default();
        let mut danger = SharedDanger::default();
        danger.tell(&a, &profile, 1000, &mut notes);
        danger.tell(&a, &profile, 1100, &mut notes);
        assert_eq!(notes.len(), 1);
        on_de2(&mut hub, "a", 15, &mut a, notes, 0);
        let told: Vec<_> = (a.hub.on_server().events::<Killed>())
            .map(|e| (e.value.foe.name(), e.value.died))
            .collect();
        assert_eq!(told, [("Pusher", 1000)]);
        let mut b = world(2);
        enemy(&mut b, 9, "pusher");
        enemy(&mut b, 10, "Bystander");
        on_de2(&mut hub, "b", 16, &mut b, Notes::default(), 0);
        assert!(flees(&b, &profile, 0));
        // The bystander alone isn't run from.
        b.ships.remove(&9);
        assert!(!flees(&b, &profile, 0));
        // Nor an ally that goes by the killer's name.
        ship(&mut b, 9, "Pusher", 1);
        assert!(!flees(&b, &profile, 0));
    }

    /// A bot started again (a new Shared Danger) while the kill screen is still up tells the
    /// death again, and the hub keeps it once; a death on the next life is another.
    #[test]
    fn a_death_is_told_once_across_bot_restarts() {
        let profile = Profile::default();
        let mut hub = Hub::default();
        let mut world = world(1);
        on_de2(&mut hub, "a", 15, &mut world, Notes::default(), 0);
        let mut tick = |world: &mut World, now| {
            let mut notes = Notes::default();
            SharedDanger::default().tell(world, &profile, now, &mut notes);
            on_de2(&mut hub, "a", 15, world, notes, now);
            deaths(world)
        };
        die(&mut world, "Pusher", 1000);
        tick(&mut world, 1000);
        assert_eq!(tick(&mut world, 1100), 1);
        // The server sends the kill screen again: the same death.
        die(&mut world, "Pusher", 1200);
        assert_eq!(tick(&mut world, 1200), 1);
        world.death = None;
        die(&mut world, "Pusher", 9000);
        assert_eq!(tick(&mut world, 9000), 2);
    }

    /// A reconnect while dead (a fresh world, the kill screen sent again) is the same death:
    /// kept once. Back alive, the next death is another.
    #[test]
    fn a_death_is_told_once_across_a_reconnect() {
        let profile = Profile::default();
        let mut hub = Hub::default();
        let mut tick = |world: &mut World, now| {
            let mut notes = Notes::default();
            SharedDanger::default().tell(world, &profile, now, &mut notes);
            on_de2(&mut hub, "a", 15, world, notes, now);
            deaths(world)
        };
        let mut old = world(1);
        tick(&mut old, 0);
        die(&mut old, "Pusher", 1000);
        tick(&mut old, 1000);
        let mut new = World::default();
        new.carry_on(old.carried());
        new.hero = old.hero.clone();
        die(&mut new, "Pusher", 5000);
        assert_eq!(tick(&mut new, 5000), 1);
        new.apply(
            &Message::ShipInitializationCommand(ShipInitializationCommand {
                userId: 1,
                userName: "hero1".into(),
                hitPoints: 1000,
                hitMax: 1000,
                ..Default::default()
            }),
            6000,
        );
        die(&mut new, "Pusher", 9000);
        assert_eq!(tick(&mut new, 9000), 2);
    }

    /// One of ours on another side, firing at another of ours, isn't fled, though it was told
    /// before it was known as ours.
    #[test]
    fn our_own_accounts_arent_fled() {
        let profile = Profile::default();
        let mut hub = Hub::default();
        let mut a = world(1);
        on_de2(&mut hub, "a", 15, &mut a, Notes::default(), 0);
        enemy(&mut a, 2, "hero2");
        fire(&mut a, 2, 1);
        let mut notes = Notes::default();
        SharedDanger::default().tell(&a, &profile, 0, &mut notes);
        assert_eq!(notes.len(), 1);
        on_de2(&mut hub, "a", 15, &mut a, notes, 0);
        on_de2(&mut hub, "b", 15, &mut world(2), Notes::default(), 0);
        hub.leave("b");
        let mut c = world(3);
        enemy(&mut c, 2, "hero2");
        // Long after b stopped, b's hero is still ours.
        on_de2(&mut hub, "c", 15, &mut c, Notes::default(), 60_000);
        assert!(!flees(&c, &profile, 60_000));
        // And not told again, once known.
        on_de2(&mut hub, "a", 15, &mut a, Notes::default(), 0);
        let mut notes = Notes::default();
        SharedDanger::default().tell(&a, &profile, 0, &mut notes);
        assert!(notes.is_empty());
    }

    /// A map where one player killed ours 3 times within 30 minutes is kept off: the home map
    /// instead, until the kills are that old; Safety doesn't fly back into it either.
    #[test]
    fn a_map_with_repeat_kills_by_one_player_is_kept_off() {
        let mut profile = Profile::default();
        profile.behaviours.shared_danger.keep_off = true;
        let mut world = world(1);
        let mut hub = Hub::default();
        on_de2(&mut hub, "a", 15, &mut world, Notes::default(), 0);
        let notes = telling([
            killed(&world, "Pusher", 1),
            killed(&world, "Other", 2),
            killed(&world, "pusher", 3),
        ]);
        on_de2(&mut hub, "a", 15, &mut world, notes, 0);
        on_de2(&mut hub, "b", 15, &mut world, Notes::default(), 0);
        let mut danger = SharedDanger::default();
        let mut safety = Safety::new(1);
        danger.update(&world, &profile, &mut safety);
        assert_eq!(danger.steer(&world, &profile, Some(15)), Some(15));
        on_de2(&mut hub, "c", 15, &mut world, Notes::default(), 60_000);
        let third = telling([killed(&world, "PUSHER", 4)]);
        on_de2(&mut hub, "c", 15, &mut world, third, 60_000);
        on_de2(&mut hub, "b", 15, &mut world, Notes::default(), 60_000);
        danger.update(&world, &profile, &mut safety);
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
        on_de2(&mut hub, "b", 15, &mut world, Notes::default(), 60_001);
        danger.update(&world, &profile, &mut safety);
        assert!(danger.keeps_off(&profile, 15));
        let later = mins(30u32);
        on_de2(&mut hub, "b", 15, &mut world, Notes::default(), later);
        danger.update(&world, &profile, &mut safety);
        assert_eq!(danger.steer(&world, &profile, Some(15)), Some(15));
        // Fewer kills needed: worked out again at once.
        profile.behaviours.shared_danger.keep_off_kills = 1;
        danger.update(&world, &profile, &mut safety);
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
        on_de2(&mut hub, "a", 15, &mut world, Notes::default(), 0);
        let remembered = |server: &str, hub: &mut Hub, world: &mut World| {
            let mut danger = SharedDanger::default();
            let mut safety = Safety::new(1);
            danger.update(world, &profile, &mut safety);
            safety.remember(9, 60_000);
            exchange(hub, ("a", server, 15), world, Notes::default(), 0);
            danger.update(world, &profile, &mut safety);
            !safety.tick(world, &profile, 100, &mut Orders::default())
        };
        assert!(remembered("de2", &mut hub, &mut world));
        assert!(!remembered("de1", &mut hub, &mut world));
    }
}
