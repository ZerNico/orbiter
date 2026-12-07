//! What our accounts on one game server share with each other while they run: posts (what an
//! account says about itself now) and events (what happened, and when). Each kind is a type of
//! the feature that owns it, implementing [`Post`] or [`Event`]; the hub keys kinds by type, so a
//! feature's private type stays its own (nobody else can read or forge it), and adding a kind
//! touches nothing here.
//!
//! The [`Hub`] lives in the fleet manager's state. Once a tick, under the lock its bot takes
//! anyway, an account hands it its [`Notes`] and gets back its [`View`]: its own game server
//! only, which the fleet picks from the account's session, never the bot. Every read names a
//! [`Scope`] ([`View::on_server`], [`View::on_map`]). Game servers are separate universes (the
//! same map ids, other players): nothing of one is in another's view, and a read across servers
//! needs a [`Fleetwide`] token, which only the fleet manager can make (for the UI).
//!
//! Two channels from a bot to the fleet, never crossed: a [`crate::game::bot::FleetAsk`] asks the
//! fleet manager to act on this account (pause it, log it out); [`Notes`] state facts for the
//! other accounts. The manager never acts on a note, and no bot reads an ask.
//!
//! Derived state (a leader, a count, maps to avoid) isn't kept here: readers work it out from the
//! posts (in user id order) and events (in the order told), so every account gets the same
//! answer and a bot that starts again loses nothing. The hub reads no clock: the fleet passes
//! [`Stamp`]s in.
//!
//! Adding a kind: a type in the feature's file with `impl Post` or `impl Event`; written with
//! [`Notes::post`] (every tick) or [`Notes::tell`] (once, when it happens); read with
//! `world.hub.on_server()` or `.on_map()`, then `.posts::<T>()` or `.events::<T>()`.

use std::any::{Any, TypeId};
use std::collections::{BTreeMap, HashMap, VecDeque};
use std::sync::Arc;
use std::time::Duration;

use crate::fleet::Fleetwide;
use crate::game::world::Ms;

/// A time on the fleet's clock: milliseconds since the fleet started. Every account shares it,
/// unlike its own [`Ms`]; a type of its own, so the two can't be mixed up.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Debug, Default)]
pub struct Stamp(pub u64);

impl Stamp {
    /// `d` before this, at least 0.
    pub fn back(self, d: Duration) -> Stamp {
        Stamp(self.0.saturating_sub(d.as_millis() as u64))
    }

    /// `d` after this.
    pub fn after(self, d: Duration) -> Stamp {
        Stamp(self.0.saturating_add(d.as_millis() as u64))
    }

    /// How long since `earlier` (none if it's later).
    pub fn since(self, earlier: Stamp) -> Duration {
        Duration::from_millis(self.0.saturating_sub(earlier.0))
    }
}

/// A player's name as compared: trimmed, lower case. Names are only ever compared this way.
#[derive(Clone, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct NameKey(Box<str>);

impl NameKey {
    pub fn of(name: &str) -> Self {
        Self(name.trim().to_lowercase().into())
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

/// What an account says about itself now: one per account and kind, kept until it says another,
/// withdraws it ([`Notes::withdraw`]) or the fleet takes the account off its game server (its bot
/// stopped, paused, logging out, disconnected, or on another game server now). Coarse state only
/// (nothing that changes every tick, such as a position): each change rebuilds that kind's view
/// of the server.
pub trait Post: Clone + PartialEq + Send + Sync + 'static {}

/// Something that happened, kept for [`Self::KEEP`] and at most the latest [`Self::MAX`] per game
/// server.
pub trait Event: Clone + Send + Sync + 'static {
    /// Kept this long: a setting that looks back further is capped to it.
    const KEEP: Duration;
    const MAX: usize = 1000;

    /// The occurrence it tells of, when a bot may tell the same one again (one started again on
    /// a kill screen still up): told again by the same account, it's dropped.
    fn occurrence(&self) -> Option<Ms> {
        None
    }

    /// Told again while it goes on: this one replaces the same account's `earlier` one, so
    /// repeats never pile up.
    fn renews(&self, _earlier: &Self) -> bool {
        false
    }

    /// The player it's about, if any: never one of ours, even one known as ours only later.
    fn about(&self) -> Option<&Foe> {
        None
    }

    /// A line for the Fleet page's feed, if it shows there.
    fn line(&self) -> Option<String> {
        None
    }
}

/// One of our accounts as the hub knows it: its fleet id, its hero's user id (from its session)
/// and name.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Peer {
    pub account: Arc<str>,
    pub user_id: i32,
    pub name: Arc<str>,
}

/// A post or event, with who said it, on which map and when (all filled in by the hub).
#[derive(Clone, Debug)]
pub struct Stamped<T> {
    pub by: Peer,
    /// A post: the account's map now. An event: the map it happened on.
    pub map: Option<u32>,
    /// A post: when it last changed. An event: when it was told.
    pub at: Stamp,
    /// The order told, over the whole fleet: events are read in it.
    pub seq: u64,
    pub value: T,
}

/// A player who isn't one of our accounts on this game server. Only [`View::foe`] makes one, so
/// an event about an enemy can't name one of ours.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Foe {
    user_id: Option<i32>,
    name: Box<str>,
    key: NameKey,
}

impl Foe {
    /// Its id, known once its ship was in sight (a kill screen only names it).
    pub fn user_id(&self) -> Option<i32> {
        self.user_id
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    pub fn key(&self) -> &NameKey {
        &self.key
    }
}

/// What a bot tells the hub during a tick, handed over at its next exchange. Facts for the other
/// accounts, not requests: what the fleet manager should do goes in a
/// [`crate::game::bot::FleetAsk`].
#[derive(Default)]
pub struct Notes {
    notes: Vec<Box<dyn Note>>,
}

impl Notes {
    /// Says `value` from now on, instead of what it said before. Post it every tick, from code
    /// every tick runs: once the fleet took the account off (paused, say), the next post puts it
    /// back.
    pub fn post<P: Post>(&mut self, value: P) {
        self.notes.push(Box::new(Posting(Some(value))));
    }

    /// Says no `P` any more.
    pub fn withdraw<P: Post>(&mut self) {
        self.notes.push(Box::new(Posting::<P>(None)));
    }

    /// Tells the others that `value` happened. Once, when it happens, not on every tick it
    /// holds: a game server keeps only the latest [`Event::MAX`].
    pub fn tell<E: Event>(&mut self, value: E) {
        self.notes.push(Box::new(Telling(value)));
    }

    pub fn len(&self) -> usize {
        self.notes.len()
    }

    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
    }
}

/// The hub as one account sees it at one tick: its own game server only. Cheap to clone. The
/// default (no game server) shows nothing.
#[derive(Clone, Default)]
pub struct View {
    server: Option<Arc<str>>,
    me: Option<Peer>,
    map: Option<u32>,
    now: Stamp,
    snapshot: Arc<Snapshot>,
}

impl View {
    /// The fleet's time at the exchange, to compare with [`Stamped::at`].
    pub fn now(&self) -> Stamp {
        self.now
    }

    /// The game server it's of: none without a session.
    pub fn server(&self) -> Option<&str> {
        self.server.as_deref()
    }

    /// The account itself, on a game server.
    pub fn me(&self) -> Option<&Peer> {
        self.me.as_ref()
    }

    /// Our accounts on this game server.
    pub fn on_server(&self) -> Scope<'_> {
        Scope {
            view: self,
            map: None,
        }
    }

    /// Our accounts on this game server and the account's map (none while that isn't known).
    pub fn on_map(&self) -> Scope<'_> {
        Scope {
            view: self,
            map: Some(self.map),
        }
    }

    /// One of our accounts on this game server, by user id, or by name.
    pub fn is_ours(&self, user_id: Option<i32>, name: &str) -> bool {
        let key = NameKey::of(name);
        self.snapshot.ours.is(user_id, &key)
    }

    /// The player `user_id` (if known) named `name`, as an enemy: none if it's one of ours, or
    /// off any game server.
    pub fn foe(&self, user_id: Option<i32>, name: &str) -> Option<Foe> {
        let key = NameKey::of(name);
        if self.server.is_none() || self.snapshot.ours.is(user_id, &key) {
            return None;
        }
        Some(Foe {
            user_id,
            name: name.trim().into(),
            key,
        })
    }

    /// Nothing changed since `other`: the same game server, the same posts and events (the time
    /// and the account's map may differ). For readers that work things out once per change.
    pub fn same(&self, other: &View) -> bool {
        self.server == other.server && Arc::ptr_eq(&self.snapshot, &other.snapshot)
    }
}

impl PartialEq for View {
    /// The same game server and account, map and time, and nothing changed (see [`View::same`]).
    fn eq(&self, other: &View) -> bool {
        self.same(other) && (&self.me, self.map, self.now) == (&other.me, other.map, other.now)
    }
}

impl std::fmt::Debug for View {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        (f.debug_struct("View"))
            .field("server", &self.server)
            .field("me", &self.me)
            .field("map", &self.map)
            .field("now", &self.now)
            .finish_non_exhaustive()
    }
}

/// Where a read looks: a game server, or a map on it. The only way to read.
#[derive(Clone, Copy)]
pub struct Scope<'a> {
    view: &'a View,
    /// `Some`: this map only (`Some(None)`: none, the map isn't known).
    map: Option<Option<u32>>,
}

impl<'a> Scope<'a> {
    /// The `P` posts in scope, the account's own too, by user id: a total order for elections
    /// and tie-breaks.
    pub fn posts<P: Post>(self) -> impl DoubleEndedIterator<Item = &'a Stamped<P>> + 'a {
        let map = self.map;
        let posts = self.view.snapshot.kind::<Posts<P>, P>();
        posts.iter().filter(move |p| within(map, p.map))
    }

    /// The `P` posts in scope but the account's own.
    pub fn others<P: Post>(self) -> impl DoubleEndedIterator<Item = &'a Stamped<P>> + 'a {
        let me = self.view.me.as_ref().map(|m| &m.account);
        self.posts::<P>().filter(move |p| Some(&p.by.account) != me)
    }

    /// The `E` events in scope, oldest first (by `seq`).
    pub fn events<E: Event>(self) -> impl DoubleEndedIterator<Item = &'a Stamped<E>> + 'a {
        let map = self.map;
        let events = self.view.snapshot.kind::<Events<E>, E>();
        events.iter().filter(move |e| within(map, e.map))
    }
}

fn within(scope: Option<Option<u32>>, map: Option<u32>) -> bool {
    match scope {
        None => true,
        Some(scope) => scope.is_some() && scope == map,
    }
}

/// The account exchanging, as the fleet knows it, never as its bot says.
pub struct Who<'a> {
    pub account: &'a str,
    /// From the account's session. None: it shares nothing.
    pub server: Option<&'a str>,
    pub user_id: i32,
    /// Its hero's name and map, from its world.
    pub name: &'a str,
    pub map: Option<u32>,
    /// Its bot runs its module and it's in the game. Not: its posts are withdrawn and new ones
    /// ignored; its events still count.
    pub running: bool,
}

/// Every game server's posts and events, in the fleet manager's state. Pure: no clock, no lock.
#[derive(Default)]
pub struct Hub {
    realms: HashMap<Arc<str>, Realm>,
    /// Each account's last view: which game server and map its notes were made on.
    seats: HashMap<Arc<str>, Seat>,
    seq: u64,
    generation: u64,
}

struct Seat {
    peer: Peer,
    server: Option<Arc<str>>,
    map: Option<u32>,
}

impl Hub {
    /// One bot, once a tick, under the fleet's lock: its notes in, its view back. Notes made on a
    /// view of another game server than the session's now are dropped: they were about that one.
    pub fn exchange(&mut self, who: &Who, notes: Notes, now: Stamp) -> View {
        let peer = Peer {
            account: who.account.into(),
            user_id: who.user_id,
            name: who.name.into(),
        };
        let server: Option<Arc<str>> = who.server.map(Into::into);
        let seat = self.seats.get(who.account);
        // The game server and map its notes were made on: those of its last view.
        let made = seat.map(|s| (s.server.clone(), s.map));
        if let Some(old) = seat.and_then(|s| s.server.clone())
            && Some(&old) != server.as_ref()
        {
            self.leave_realm(&old, who.account);
        }
        self.seats.insert(
            Arc::clone(&peer.account),
            Seat {
                peer: peer.clone(),
                server: server.clone(),
                map: who.map,
            },
        );
        let Some(server) = server else {
            return View {
                now,
                ..View::default()
            };
        };
        let realm = self.realms.entry(Arc::clone(&server)).or_default();
        realm.ours(&peer);
        realm.seat(&peer, who.map, who.running);
        let (made_on, made_map) = made.unwrap_or((Some(Arc::clone(&server)), who.map));
        if made_on.is_none_or(|s| s == server) {
            for note in notes.notes {
                let at = At {
                    by: &peer,
                    map: made_map,
                    here: who.map,
                    now,
                    running: who.running,
                };
                note.apply(realm, &at, &mut self.seq);
            }
        }
        realm.prune(now);
        if realm.rebuild() {
            self.generation += 1;
        }
        View {
            server: Some(server),
            me: Some(peer),
            map: who.map,
            now,
            snapshot: Arc::clone(&realm.snapshot),
        }
    }

    /// The account is ours on `server` (from its session), whether its bot runs or not: never an
    /// enemy there. On every sign-in.
    pub fn join(&mut self, account: &str, server: &str, user_id: i32) {
        let realm = self.realms.entry(server.into()).or_default();
        let name = (self.seats.get(account)).map_or_else(|| "".into(), |s| s.peer.name.clone());
        realm.ours(&Peer {
            account: account.into(),
            user_id,
            name,
        });
        if realm.rebuild() {
            self.generation += 1;
        }
    }

    /// The account's bot stopped (or it's off its game server): its posts go, its events stay.
    pub fn leave(&mut self, account: &str) {
        if let Some(server) = self.seats.get(account).and_then(|s| s.server.clone()) {
            self.leave_realm(&server, account);
        }
    }

    /// The account was removed: its posts go, and it's no longer ours anywhere.
    pub fn remove(&mut self, account: &str) {
        self.leave(account);
        self.seats.remove(account);
        for realm in self.realms.values_mut() {
            if realm.ours.remove(account) {
                realm.retell();
                if realm.rebuild() {
                    self.generation += 1;
                }
            }
        }
    }

    /// Moves on with every change anywhere, so the UI rebuilds only when needed.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Every game server's view, by name, for the UI only: needs the fleet manager's token.
    pub fn everywhere(&self, _: &Fleetwide, now: Stamp) -> impl Iterator<Item = (&str, View)> {
        self.realms.iter().map(move |(server, realm)| {
            let view = View {
                server: Some(Arc::clone(server)),
                me: None,
                map: None,
                now,
                snapshot: Arc::clone(&realm.snapshot),
            };
            (&**server, view)
        })
    }

    /// The events of every game server as lines for the Fleet page's feed, oldest first, for the
    /// UI only: (game server, when, by whom, the line).
    pub fn lines(&self, _: &Fleetwide) -> Vec<(&str, Stamp, Peer, String)> {
        let mut lines: Vec<_> = (self.realms.iter())
            .flat_map(|(server, realm)| {
                (realm.slots.values()).flat_map(move |slot| {
                    (slot.lines().into_iter())
                        .map(move |(at, seq, by, line)| (seq, (&**server, at, by, line)))
                })
            })
            .collect();
        lines.sort_by_key(|(seq, _)| *seq);
        lines.into_iter().map(|(_, line)| line).collect()
    }

    fn leave_realm(&mut self, server: &str, account: &str) {
        if let Some(realm) = self.realms.get_mut(server) {
            realm.withdraw(account);
            if realm.rebuild() {
                self.generation += 1;
            }
        }
    }
}

// The rest is the hub's own: each kind kept in a slot of its game server's realm, behind a
// trait object keyed by the kind's `TypeId`, and handed to readers as an `Arc<Vec<Stamped<T>>>`
// that `Snapshot::kind` downcasts back. Only this file sees the type erasure.

/// One game server: its kinds, our accounts there, and what its views point to.
#[derive(Default)]
struct Realm {
    /// Each kind's slot, by the kind's `TypeId`: made at the first note of that kind.
    slots: HashMap<TypeId, Box<dyn Slot>>,
    ours: Ours,
    snapshot: Arc<Snapshot>,
    /// Something changed since the snapshot was made.
    dirty: bool,
    /// When the next event ages out, if any is kept: pruning costs nothing until then.
    next_prune: Option<Stamp>,
}

impl Realm {
    /// The slot of type `S` (a kind's `Posts` or `Events`), made on first use.
    fn slot<S: Slot + Default + 'static>(&mut self) -> &mut S {
        let slot = (self.slots.entry(TypeId::of::<S>())).or_insert_with(|| Box::new(S::default()));
        // Under `S`'s id there is only ever an `S`: only this function puts one there.
        (slot.as_any().downcast_mut::<S>()).expect("a slot is under its own type's id")
    }

    fn ours(&mut self, peer: &Peer) {
        if self.ours.add(peer) {
            // News told before it was known as ours goes.
            self.retell();
        }
    }

    /// The account's map and name on its posts, and its posts gone while it doesn't run.
    fn seat(&mut self, peer: &Peer, map: Option<u32>, running: bool) {
        for slot in self.slots.values_mut() {
            self.dirty |= if running {
                slot.seat(peer, map)
            } else {
                slot.withdraw(&peer.account)
            };
        }
    }

    fn withdraw(&mut self, account: &str) {
        for slot in self.slots.values_mut() {
            self.dirty |= slot.withdraw(account);
        }
    }

    /// Every event kind worked out again (who's ours changed).
    fn retell(&mut self) {
        for slot in self.slots.values_mut() {
            slot.retell();
        }
        self.dirty = true;
    }

    fn prune(&mut self, now: Stamp) {
        if self.next_prune.is_none_or(|at| now < at) {
            return;
        }
        self.next_prune = None;
        for slot in self.slots.values_mut() {
            let (changed, next) = slot.prune(now);
            self.dirty |= changed;
            if let Some(next) = next {
                self.next_prune = Some(self.next_prune.map_or(next, |n| n.min(next)));
            }
        }
    }

    fn told(&mut self, expires: Stamp) {
        self.next_prune = Some(self.next_prune.map_or(expires, |at| at.min(expires)));
        self.dirty = true;
    }

    /// A new snapshot if anything changed: only the changed kinds' lists are built again.
    fn rebuild(&mut self) -> bool {
        if !self.dirty {
            return false;
        }
        self.dirty = false;
        let ours = Arc::new(self.ours.clone());
        let kinds = (self.slots.iter_mut())
            .map(|(kind, slot)| (*kind, slot.view(&ours)))
            .collect();
        self.snapshot = Arc::new(Snapshot { kinds, ours });
        true
    }
}

/// Our accounts on a game server: ours for good (until removed from the fleet), by account.
#[derive(Clone, Default)]
struct Ours(BTreeMap<Arc<str>, (i32, NameKey)>);

impl Ours {
    /// Whether that's news.
    fn add(&mut self, peer: &Peer) -> bool {
        let key = NameKey::of(&peer.name);
        let known = self.0.get(&peer.account);
        // A name not known yet (a sign-in, before the hero is seen) keeps the one known.
        let key = match known {
            Some((_, old)) if key.is_empty() => old.clone(),
            _ => key,
        };
        if known == Some(&(peer.user_id, key.clone())) {
            return false;
        }
        self.0
            .insert(Arc::clone(&peer.account), (peer.user_id, key));
        true
    }

    fn remove(&mut self, account: &str) -> bool {
        self.0.remove(account).is_some()
    }

    /// One of them, by user id (if known) or name.
    fn is(&self, user_id: Option<i32>, key: &NameKey) -> bool {
        (self.0.values()).any(|(id, k)| Some(*id) == user_id || !k.is_empty() && k == key)
    }

    fn of(&self, foe: &Foe) -> bool {
        self.is(foe.user_id, &foe.key)
    }
}

/// What every view of a game server points to: each kind's list, and our accounts there.
#[derive(Default)]
struct Snapshot {
    /// A kind's `Arc<Vec<Stamped<T>>>`, under its slot's `TypeId` (`Posts<T>` or `Events<T>`).
    kinds: HashMap<TypeId, Arc<dyn Any + Send + Sync>>,
    ours: Arc<Ours>,
}

impl Snapshot {
    /// The list of `T`s kept in slot `S`: empty if nothing of it was said.
    fn kind<S: 'static, T: 'static>(&self) -> &[Stamped<T>] {
        (self.kinds.get(&TypeId::of::<S>()))
            .and_then(|list| list.downcast_ref::<Vec<Stamped<T>>>())
            .map_or(&[], Vec::as_slice)
    }
}

/// A kind's slot, its type erased.
trait Slot: Send + Sync {
    fn as_any(&mut self) -> &mut dyn Any;
    /// The account's posts go. Whether any did.
    fn withdraw(&mut self, account: &str) -> bool;
    /// The account's posts with its map and name now. Whether any changed.
    fn seat(&mut self, peer: &Peer, map: Option<u32>) -> bool;
    /// Built again at the next view, as who's ours changed.
    fn retell(&mut self);
    /// The events past their time go. Whether any did, and when the next one does.
    fn prune(&mut self, now: Stamp) -> (bool, Option<Stamp>);
    /// The list readers get, made again only if it changed.
    fn view(&mut self, ours: &Ours) -> Arc<dyn Any + Send + Sync>;
    /// Events as lines for the feed: when, the order told, by whom, the line.
    fn lines(&self) -> Vec<(Stamp, u64, Peer, String)>;
}

/// A kind of post: each account's, by user id (then account).
struct Posts<P> {
    by: BTreeMap<(i32, Arc<str>), Stamped<P>>,
    view: Option<Arc<Vec<Stamped<P>>>>,
}

impl<P> Default for Posts<P> {
    fn default() -> Self {
        Self {
            by: BTreeMap::new(),
            view: None,
        }
    }
}

impl<P: Post> Posts<P> {
    /// The account's post, `None` for none. Whether that's a change.
    fn put(&mut self, value: Option<P>, at: &At, seq: &mut u64) -> bool {
        let key = (at.by.user_id, Arc::clone(&at.by.account));
        let Some(value) = value else {
            return self.withdraw(&at.by.account);
        };
        if self.by.get(&key).is_some_and(|p| p.value == value) {
            return false;
        }
        // A new user id (another hero) is another key: the old one goes.
        self.withdraw(&at.by.account);
        *seq += 1;
        let stamped = Stamped {
            by: at.by.clone(),
            map: at.here,
            at: at.now,
            seq: *seq,
            value,
        };
        self.by.insert(key, stamped);
        self.view = None;
        true
    }
}

impl<P: Post> Slot for Posts<P> {
    fn as_any(&mut self) -> &mut dyn Any {
        self
    }

    fn withdraw(&mut self, account: &str) -> bool {
        let before = self.by.len();
        self.by.retain(|(_, a), _| &**a != account);
        let changed = self.by.len() != before;
        if changed {
            self.view = None;
        }
        changed
    }

    fn seat(&mut self, peer: &Peer, map: Option<u32>) -> bool {
        let Some(post) = self.by.get_mut(&(peer.user_id, Arc::clone(&peer.account))) else {
            return false;
        };
        if post.map == map && post.by == *peer {
            return false;
        }
        (post.map, post.by) = (map, peer.clone());
        self.view = None;
        true
    }

    fn retell(&mut self) {}

    fn prune(&mut self, _: Stamp) -> (bool, Option<Stamp>) {
        (false, None)
    }

    fn view(&mut self, _: &Ours) -> Arc<dyn Any + Send + Sync> {
        let by = &self.by;
        let view = (self.view).get_or_insert_with(|| Arc::new(by.values().cloned().collect()));
        Arc::clone(view) as _
    }

    fn lines(&self) -> Vec<(Stamp, u64, Peer, String)> {
        Vec::new()
    }
}

/// A kind of event: the server's, in the order told.
struct Events<E> {
    log: VecDeque<Stamped<E>>,
    view: Option<Arc<Vec<Stamped<E>>>>,
}

impl<E> Default for Events<E> {
    fn default() -> Self {
        Self {
            log: VecDeque::new(),
            view: None,
        }
    }
}

impl<E: Event> Events<E> {
    /// Whether it was kept.
    fn tell(&mut self, value: E, at: &At, seq: &mut u64) -> bool {
        let mine = |e: &&Stamped<E>| e.by.account == at.by.account;
        if let Some(occurrence) = value.occurrence()
            && (self.log.iter())
                .filter(mine)
                .any(|e| e.value.occurrence() == Some(occurrence))
        {
            return false;
        }
        let renewed = |e: &Stamped<E>| e.by.account == at.by.account && value.renews(&e.value);
        self.log.retain(|e| !renewed(e));
        *seq += 1;
        self.log.push_back(Stamped {
            by: at.by.clone(),
            map: at.map,
            at: at.now,
            seq: *seq,
            value,
        });
        while self.log.len() > E::MAX {
            self.log.pop_front();
        }
        self.view = None;
        true
    }
}

impl<E: Event> Slot for Events<E> {
    fn as_any(&mut self) -> &mut dyn Any {
        self
    }

    fn withdraw(&mut self, _: &str) -> bool {
        false
    }

    fn seat(&mut self, _: &Peer, _: Option<u32>) -> bool {
        false
    }

    fn retell(&mut self) {
        self.view = None;
    }

    fn prune(&mut self, now: Stamp) -> (bool, Option<Stamp>) {
        let before = self.log.len();
        self.log.retain(|e| now < e.at.after(E::KEEP));
        let changed = self.log.len() != before;
        if changed {
            self.view = None;
        }
        (changed, self.log.front().map(|e| e.at.after(E::KEEP)))
    }

    fn view(&mut self, ours: &Ours) -> Arc<dyn Any + Send + Sync> {
        let log = &self.log;
        let view = self.view.get_or_insert_with(|| {
            let about_ours = |e: &&Stamped<E>| e.value.about().is_some_and(|f| ours.of(f));
            Arc::new(log.iter().filter(|e| !about_ours(e)).cloned().collect())
        });
        Arc::clone(view) as _
    }

    fn lines(&self) -> Vec<(Stamp, u64, Peer, String)> {
        let line = |e: &Stamped<E>| Some((e.at, e.seq, e.by.clone(), e.value.line()?));
        self.log.iter().filter_map(line).collect()
    }
}

/// Who said a note, where and when.
struct At<'a> {
    by: &'a Peer,
    /// The map of the view it was made on (an event's), and the account's now (a post's).
    map: Option<u32>,
    here: Option<u32>,
    now: Stamp,
    running: bool,
}

/// A note, its kind erased until it's applied to its slot.
trait Note: Send {
    fn apply(self: Box<Self>, realm: &mut Realm, at: &At, seq: &mut u64);
}

struct Posting<P>(Option<P>);

impl<P: Post> Note for Posting<P> {
    fn apply(self: Box<Self>, realm: &mut Realm, at: &At, seq: &mut u64) {
        // Not running: nothing it says counts (and what it said went at its seat).
        if at.running {
            realm.dirty |= realm.slot::<Posts<P>>().put(self.0, at, seq);
        }
    }
}

struct Telling<E>(E);

impl<E: Event> Note for Telling<E> {
    fn apply(self: Box<Self>, realm: &mut Realm, at: &At, seq: &mut u64) {
        if realm.slot::<Events<E>>().tell(self.0, at, seq) {
            realm.told(at.now.after(E::KEEP));
        }
    }
}

#[cfg(test)]
pub(crate) mod testing {
    //! A hub driven as the fleet drives it, for tests.

    use super::*;

    /// Account `account` (user id `user_id`, hero `hero{user_id}`) on `server` and `map`,
    /// running.
    pub fn who<'a>(account: &'a str, server: &'a str, user_id: i32, map: u32) -> Who<'a> {
        let name = Box::leak(format!("hero{user_id}").into_boxed_str());
        Who {
            account,
            server: Some(server),
            user_id,
            name,
            map: Some(map),
            running: true,
        }
    }

    /// The notes of one tick: `tell` the events of `E`.
    pub fn telling<E: Event>(events: impl IntoIterator<Item = E>) -> Notes {
        let mut notes = Notes::default();
        events.into_iter().for_each(|e| notes.tell(e));
        notes
    }

    /// A foe as seen on `server` (no one of ours there by that name).
    pub fn foe(user_id: Option<i32>, name: &str) -> Foe {
        Foe {
            user_id,
            name: name.trim().into(),
            key: NameKey::of(name),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::testing::{foe, telling, who};
    use super::*;

    /// An event of the tests: a player killed one of ours.
    #[derive(Clone, Debug, PartialEq)]
    struct Killed(Foe, Ms);

    impl Event for Killed {
        const KEEP: Duration = Duration::from_secs(100);
        const MAX: usize = 10;
        fn occurrence(&self) -> Option<Ms> {
            Some(self.1)
        }
        fn about(&self) -> Option<&Foe> {
            Some(&self.0)
        }
        fn line(&self) -> Option<String> {
            Some(format!("Killed by {}", self.0.name()))
        }
    }

    /// An event of the tests, told again while it goes on.
    #[derive(Clone, Debug, PartialEq)]
    struct Attacked(Foe);

    impl Event for Attacked {
        const KEEP: Duration = Duration::from_secs(10);
        const MAX: usize = 10;
        fn renews(&self, earlier: &Self) -> bool {
            self.0 == earlier.0
        }
        fn about(&self) -> Option<&Foe> {
            Some(&self.0)
        }
    }

    /// A post of the tests.
    #[derive(Clone, Debug, PartialEq)]
    struct Seat(u32);

    impl Post for Seat {}

    fn killed(by: &str) -> Killed {
        static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        Killed(
            foe(None, by),
            NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed),
        )
    }

    fn posting(seat: u32) -> Notes {
        let mut notes = Notes::default();
        notes.post(Seat(seat));
        notes
    }

    fn none() -> Notes {
        Notes::default()
    }

    fn at(s: u64) -> Stamp {
        Stamp(s * 1000)
    }

    fn accounts<'a, T: 'a>(of: impl Iterator<Item = &'a Stamped<T>>) -> Vec<&'a str> {
        of.map(|s| &*s.by.account).collect()
    }

    /// Two game servers, the same map id and player id: nothing of one is seen on the other.
    #[test]
    fn a_view_holds_only_its_game_server() {
        let mut hub = Hub::default();
        hub.exchange(&who("a", "de2", 1, 15), posting(1), at(0));
        hub.exchange(&who("a", "de2", 1, 15), telling([killed("Pusher")]), at(0));
        hub.exchange(&who("b", "int1", 1, 15), posting(1), at(0));
        hub.exchange(&who("b", "int1", 1, 15), telling([killed("Other")]), at(0));
        let view = hub.exchange(&who("c", "de2", 3, 15), none(), at(1));
        assert_eq!(accounts(view.on_server().posts::<Seat>()), ["a"]);
        assert_eq!(accounts(view.on_server().events::<Killed>()), ["a"]);
        let view = hub.exchange(&who("d", "int1", 4, 15), none(), at(1));
        assert_eq!(accounts(view.on_map().posts::<Seat>()), ["b"]);
        let told: Vec<_> = view
            .on_map()
            .events::<Killed>()
            .map(|e| e.value.0.name())
            .collect();
        assert_eq!(told, ["Other"]);
        // On int1, user id 1 is b's hero; on de2 it's a's.
        assert!(view.foe(Some(1), "x").is_none());
        assert!(view.foe(Some(3), "x").is_some());
    }

    /// An account whose session moved to another game server sees that one only, and is gone
    /// from the old one; its notes made on the old one's view are dropped.
    #[test]
    fn a_session_moved_to_another_server_sees_only_that_one() {
        let mut hub = Hub::default();
        hub.exchange(&who("a", "de1", 1, 15), posting(1), at(0));
        hub.exchange(&who("a", "de1", 1, 15), telling([killed("Pusher")]), at(0));
        let before = hub.exchange(&who("b", "de1", 2, 15), posting(2), at(0));
        assert_eq!(before.on_server().others::<Seat>().count(), 1);
        // Made on de1's view, handed over once on de2: dropped.
        let mut notes = telling([killed("Moved")]);
        notes.post(Seat(9));
        let after = hub.exchange(&who("b", "de2", 2, 15), notes, at(1));
        assert_eq!(after.on_server().posts::<Seat>().count(), 0);
        assert_eq!(after.on_server().events::<Killed>().count(), 0);
        assert_eq!(after.server(), Some("de2"));
        let view = hub.exchange(&who("a", "de1", 1, 15), none(), at(1));
        assert_eq!(accounts(view.on_server().posts::<Seat>()), ["a"]);
        assert_eq!(view.on_server().events::<Killed>().count(), 1);
        // Made on de2's view: kept.
        let after = hub.exchange(&who("b", "de2", 2, 15), posting(2), at(2));
        assert_eq!(accounts(after.on_server().posts::<Seat>()), ["b"]);
        // No session: nothing, and off de2.
        let mut nowhere = who("b", "de2", 2, 15);
        nowhere.server = None;
        let gone = hub.exchange(&nowhere, posting(3), at(3));
        assert!(gone.me().is_none() && gone.server().is_none());
        assert_eq!(gone.on_server().posts::<Seat>().count(), 0);
        let view = hub.exchange(&who("c", "de2", 3, 15), none(), at(3));
        assert_eq!(view.on_server().posts::<Seat>().count(), 0);
    }

    /// The map scope: the posts and events on the account's map; nothing while its map isn't
    /// known.
    #[test]
    fn the_map_scope_is_the_accounts_map_on_its_server() {
        let mut hub = Hub::default();
        hub.exchange(&who("a", "de2", 1, 15), posting(1), at(0));
        hub.exchange(&who("a", "de2", 1, 15), telling([killed("Pusher")]), at(0));
        hub.exchange(&who("b", "de2", 2, 16), posting(2), at(0));
        hub.exchange(&who("b", "de2", 2, 16), telling([killed("Other")]), at(0));
        let view = hub.exchange(&who("c", "de2", 3, 16), posting(3), at(1));
        assert_eq!(accounts(view.on_server().posts::<Seat>()), ["a", "b", "c"]);
        assert_eq!(accounts(view.on_map().others::<Seat>()), ["b"]);
        let told: Vec<_> = view
            .on_map()
            .events::<Killed>()
            .map(|e| e.value.0.name())
            .collect();
        assert_eq!(told, ["Other"]);
        assert_eq!(view.me().map(|m| m.user_id), Some(3));
        let mut lost = who("d", "de2", 4, 0);
        lost.map = None;
        let none = hub.exchange(&lost, posting(4), at(1));
        assert_eq!(none.on_map().posts::<Seat>().count(), 0);
        assert_eq!(none.on_map().events::<Killed>().count(), 0);
        // A post's map is its account's now.
        let view = hub.exchange(&who("a", "de2", 1, 16), posting(1), at(2));
        assert_eq!(accounts(view.on_map().posts::<Seat>()), ["a", "b", "c"]);
    }

    /// An event is on the map of the view it was made on; a post on the account's map now.
    #[test]
    fn an_event_is_where_it_happened_a_post_where_its_account_is() {
        let mut hub = Hub::default();
        hub.exchange(&who("a", "de2", 1, 15), none(), at(0));
        let mut notes = telling([killed("Pusher")]);
        notes.post(Seat(1));
        let view = hub.exchange(&who("a", "de2", 1, 16), notes, at(1));
        let killed: Vec<_> = view.on_server().events::<Killed>().map(|e| e.map).collect();
        assert_eq!(killed, [Some(15)]);
        let seats: Vec<_> = view.on_server().posts::<Seat>().map(|p| p.map).collect();
        assert_eq!(seats, [Some(16)]);
    }

    /// Posts are in user id order, the account's own among them; `others` leaves it out.
    #[test]
    fn posts_are_by_user_id_its_own_too() {
        let mut hub = Hub::default();
        hub.exchange(&who("z", "de2", 1, 15), posting(1), at(0));
        hub.exchange(&who("a", "de2", 9, 15), posting(9), at(0));
        let view = hub.exchange(&who("m", "de2", 5, 15), posting(5), at(0));
        let ids: Vec<_> = view
            .on_server()
            .posts::<Seat>()
            .map(|p| p.by.user_id)
            .collect();
        assert_eq!(ids, [1, 5, 9]);
        let ids: Vec<_> = view
            .on_server()
            .others::<Seat>()
            .map(|p| p.by.user_id)
            .collect();
        assert_eq!(ids, [1, 9]);
    }

    /// A post stays until replaced or withdrawn, or the fleet takes the account off: a tick
    /// without it doesn't drop it.
    #[test]
    fn a_post_stays_until_replaced_or_the_account_leaves() {
        let mut hub = Hub::default();
        hub.exchange(&who("a", "de2", 1, 15), posting(1), at(0));
        let seats = |hub: &mut Hub, s| {
            let view = hub.exchange(&who("b", "de2", 2, 15), none(), at(s));
            (view.on_server().posts::<Seat>())
                .map(|p| p.value.0)
                .collect::<Vec<_>>()
        };
        hub.exchange(&who("a", "de2", 1, 15), none(), at(1));
        assert_eq!(seats(&mut hub, 1000), [1]);
        hub.exchange(&who("a", "de2", 1, 15), posting(7), at(2));
        assert_eq!(seats(&mut hub, 1001), [7]);
        let mut withdraw = Notes::default();
        withdraw.withdraw::<Seat>();
        hub.exchange(&who("a", "de2", 1, 15), withdraw, at(3));
        assert!(seats(&mut hub, 1002).is_empty());
        hub.exchange(&who("a", "de2", 1, 15), posting(8), at(4));
        hub.leave("a");
        assert!(seats(&mut hub, 1003).is_empty());
        // Not running: gone, and what it posts meanwhile doesn't count; back once it runs.
        hub.exchange(&who("a", "de2", 1, 15), posting(8), at(5));
        let mut paused = who("a", "de2", 1, 15);
        paused.running = false;
        hub.exchange(&paused, posting(8), at(6));
        assert!(seats(&mut hub, 1004).is_empty());
        hub.exchange(&who("a", "de2", 1, 15), posting(8), at(7));
        assert_eq!(seats(&mut hub, 1005), [8]);
    }

    /// While not running, its events still count.
    #[test]
    fn events_count_while_not_running() {
        let mut hub = Hub::default();
        let mut paused = who("a", "de2", 1, 15);
        paused.running = false;
        hub.exchange(&paused, none(), at(0));
        hub.exchange(&paused, telling([killed("Pusher")]), at(1));
        let view = hub.exchange(&who("b", "de2", 2, 15), none(), at(1));
        assert_eq!(view.on_server().events::<Killed>().count(), 1);
    }

    /// Ours are never foes: by user id or name, signed in but never running, or known as ours
    /// only after the news was told.
    #[test]
    fn our_own_heroes_are_never_foes() {
        let mut hub = Hub::default();
        hub.join("paused", "de2", 7);
        let view = hub.exchange(&who("a", "de2", 1, 15), none(), at(0));
        assert!(view.foe(Some(7), "anyone").is_none());
        assert!(view.foe(Some(1), "x").is_none());
        assert!(view.foe(None, " HERO1 ").is_none());
        assert!(view.foe(Some(9), "Pusher").is_some());
        assert!(view.is_ours(Some(7), "x"));
        // Another game server: 7 is someone else there.
        let elsewhere = hub.exchange(&who("b", "de1", 2, 15), none(), at(0));
        assert!(elsewhere.foe(Some(7), "anyone").is_some());
        // Told before its hero was known as ours: left out once it is.
        let early = [killed("hero3"), Killed(foe(Some(3), "x"), 99)];
        hub.exchange(&who("a", "de2", 1, 15), telling(early), at(1));
        let view = hub.exchange(&who("a", "de2", 1, 15), none(), at(1));
        assert_eq!(view.on_server().events::<Killed>().count(), 2);
        let view = hub.exchange(&who("c", "de2", 3, 15), none(), at(2));
        assert_eq!(view.on_server().events::<Killed>().count(), 0);
        // Removed from the fleet: no longer ours.
        hub.remove("paused");
        let view = hub.exchange(&who("a", "de2", 1, 15), none(), at(3));
        assert!(view.foe(Some(7), "anyone").is_some());
    }

    /// A bot started again on the same kill screen tells the same death again: kept once. The
    /// next death is told.
    #[test]
    fn the_same_occurrence_told_again_is_kept_once() {
        let mut hub = Hub::default();
        let death = Killed(foe(None, "Pusher"), 1000);
        hub.exchange(&who("a", "de2", 1, 15), telling([death.clone()]), at(0));
        hub.exchange(&who("a", "de2", 1, 15), telling([death.clone()]), at(1));
        // Another account's death at the same time on its own clock is another one.
        hub.exchange(&who("b", "de2", 2, 15), telling([death]), at(1));
        let next = Killed(foe(None, "Pusher"), 9000);
        let view = hub.exchange(&who("a", "de2", 1, 15), telling([next]), at(2));
        let told: Vec<_> = view
            .on_server()
            .events::<Killed>()
            .map(|e| e.value.1)
            .collect();
        assert_eq!(told, [1000, 1000, 9000]);
    }

    /// An attack told again renews the one before.
    #[test]
    fn an_attack_told_again_renews_the_one_before() {
        let mut hub = Hub::default();
        let pusher = || Attacked(foe(Some(9), "Pusher"));
        for s in 0..20 {
            hub.exchange(&who("a", "de2", 1, 15), telling([pusher()]), Stamp(s));
        }
        hub.exchange(&who("b", "de2", 2, 15), telling([pusher()]), Stamp(30));
        let view = hub.exchange(&who("b", "de2", 2, 15), none(), Stamp(30));
        let told: Vec<_> = (view.on_server().events::<Attacked>())
            .map(|e| (e.at.0, &*e.by.account))
            .collect();
        assert_eq!(told, [(19, "a"), (30, "b")]);
    }

    /// Events are kept for their kind's time, oldest first, in the order told over the fleet.
    #[test]
    fn events_age_by_kind_in_the_order_told() {
        let mut hub = Hub::default();
        let mut notes = telling([killed("Pusher")]);
        notes.tell(Attacked(foe(Some(9), "Pusher")));
        hub.exchange(&who("a", "de2", 1, 15), notes, at(0));
        hub.exchange(&who("x", "int1", 5, 15), telling([killed("Other")]), at(0));
        hub.exchange(&who("a", "de2", 1, 15), telling([killed("Late")]), at(5));
        let view = hub.exchange(&who("b", "de2", 2, 15), none(), at(9));
        let seqs: Vec<_> = view.on_server().events::<Killed>().map(|e| e.seq).collect();
        assert!(seqs.is_sorted() && seqs.len() == 2);
        assert_eq!(view.on_server().events::<Attacked>().count(), 1);
        let view = hub.exchange(&who("b", "de2", 2, 15), none(), at(10));
        assert_eq!(view.on_server().events::<Attacked>().count(), 0);
        assert_eq!(view.on_server().events::<Killed>().count(), 2);
        let view = hub.exchange(&who("b", "de2", 2, 15), none(), at(100));
        assert_eq!(view.on_server().events::<Killed>().count(), 1);
        let view = hub.exchange(&who("b", "de2", 2, 15), none(), at(105));
        assert_eq!(view.on_server().events::<Killed>().count(), 0);
    }

    /// Past its kind's cap, a game server drops its oldest; another's are untouched.
    #[test]
    fn events_past_the_cap_drop_the_oldest_of_that_server() {
        let mut hub = Hub::default();
        hub.exchange(&who("x", "int1", 9, 15), telling([killed("Kept")]), at(0));
        let names: Vec<_> = (0..Killed::MAX + 5)
            .map(|i| killed(&i.to_string()))
            .collect();
        let view = hub.exchange(&who("a", "de2", 1, 15), telling(names), at(0));
        let told: Vec<_> = view
            .on_server()
            .events::<Killed>()
            .map(|e| e.value.0.name())
            .collect();
        assert_eq!(told.len(), Killed::MAX);
        assert_eq!(told[0], "5");
        let view = hub.exchange(&who("x", "int1", 9, 15), none(), at(0));
        assert_eq!(view.on_server().events::<Killed>().count(), 1);
    }

    /// Nothing changed: the same snapshot, without a rebuild. A change on another game server
    /// doesn't rebuild this one's; a change here gives every account here the same new one.
    #[test]
    fn the_view_is_rebuilt_only_when_its_server_changed() {
        let mut hub = Hub::default();
        hub.exchange(&who("a", "de2", 1, 15), posting(1), at(0));
        let first = hub.exchange(&who("b", "de2", 2, 15), posting(2), at(0));
        let generation = hub.generation();
        hub.exchange(&who("a", "de2", 1, 15), posting(1), at(1));
        let same = hub.exchange(&who("b", "de2", 2, 15), posting(2), at(1));
        assert!(same.same(&first));
        assert_eq!(hub.generation(), generation);
        hub.exchange(&who("c", "int1", 3, 15), telling([killed("Other")]), at(1));
        let same = hub.exchange(&who("b", "de2", 2, 15), posting(2), at(1));
        assert!(same.same(&first));
        assert!(hub.generation() > generation);
        // A mate moved on: a new snapshot, shared with that mate.
        let a = hub.exchange(&who("a", "de2", 1, 16), posting(1), at(2));
        let moved = hub.exchange(&who("b", "de2", 2, 15), posting(2), at(2));
        assert!(!moved.same(&first));
        assert!(a.same(&moved));
        assert_eq!(moved.on_map().others::<Seat>().count(), 0);
    }

    /// The UI's read covers every game server, each apart, and the events' lines.
    #[test]
    fn everywhere_holds_every_game_server_apart() {
        let mut hub = Hub::default();
        hub.exchange(&who("a", "de2", 1, 15), posting(1), at(0));
        hub.exchange(&who("a", "de2", 1, 15), telling([killed("Pusher")]), at(1));
        hub.exchange(&who("b", "int1", 1, 15), posting(2), at(2));
        let token = Fleetwide::for_tests();
        let mut servers: Vec<_> = (hub.everywhere(&token, at(3)))
            .map(|(server, view)| {
                let seats = view
                    .on_server()
                    .posts::<Seat>()
                    .map(|p| p.value.0)
                    .collect();
                (
                    server.to_owned(),
                    seats,
                    view.on_server().events::<Killed>().count(),
                )
            })
            .collect::<Vec<(String, Vec<u32>, usize)>>();
        servers.sort();
        assert_eq!(
            servers,
            [("de2".into(), vec![1], 1), ("int1".into(), vec![2], 0)]
        );
        let lines: Vec<_> = (hub.lines(&token).into_iter())
            .map(|(server, _, by, line)| (server, by.account, line))
            .collect();
        assert_eq!(lines, [("de2", "a".into(), "Killed by Pusher".to_owned())]);
    }

    #[test]
    fn a_name_key_ignores_case_and_spaces() {
        assert_eq!(NameKey::of(" PusHer "), NameKey::of("pusher"));
        assert_ne!(NameKey::of("Push er"), NameKey::of("pusher"));
    }
}
