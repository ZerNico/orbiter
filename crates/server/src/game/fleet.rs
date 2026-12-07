//! What the fleet's running accounts share: each bot, once a tick, hands the [`Hub`] its
//! [`Report`] (its [`Presence`], kept up to date, and its [`News`], told once) and gets back the
//! [`View`] of its game server: the accounts there and what happened to any of them. Kept in
//! memory, on the wall clock (unix ms), which the caller passes in.
//!
//! Game servers are separate universes (the same map id, other players): the hub keeps each
//! apart, a view only ever holds its own, and a reader narrows it further by [`Scope`].

use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;

use crate::api::BoardGate;
use crate::game::world::Unix;

/// A presence not posted again for this long is gone (its bot stopped).
pub const PRESENCE_LAPSE: Unix = 3000;
/// An attack is kept this long after it was last told (the longest Shared Danger remembers)…
pub const ATTACKED_KEPT: Unix = 2 * 3_600_000;
/// …a kill this long (the longest Anti Push window)…
pub const KILLED_KEPT: Unix = 24 * 3_600_000;
/// …and a game server keeps at most this many.
const NEWS_MAX: usize = 1000;

/// How far a reader looks: the account's game server, or only its map there. There's no wider
/// one in a view: what one game server's players do means nothing on another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Server,
    Map,
}

/// An account's state, posted every tick. Coarse state only: what changes every tick (where
/// the ship is) would rebuild every view every tick.
#[derive(Debug, Clone, PartialEq)]
pub struct Presence {
    /// The hero's name and user id.
    pub name: String,
    pub user_id: i32,
    pub map: Option<u32>,
    /// The group it's in, by its leader's user id.
    pub group_leader: Option<i32>,
    /// The group gate its module goes for, and the stage it's on (0: not in yet).
    pub gate: Option<(BoardGate, i32)>,
    /// Its bot runs its module (not paused, not logging out).
    pub running: bool,
}

/// Something that happened to an account, told once.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// An enemy player fires at it: told again while it goes on, which renews the one told
    /// before.
    Attacked(Player),
    /// A player killed it.
    Killed(Player),
    /// Its Anti Push acted on a player (who killed it, with the others' kills, too often): the
    /// kills told before are counted.
    Pushed(Player),
}

impl News {
    /// The player it's about.
    pub fn player(&self) -> &Player {
        match self {
            News::Attacked(p) | News::Killed(p) | News::Pushed(p) => p,
        }
    }

    /// How long the fleet keeps it.
    fn kept(&self) -> Unix {
        match self {
            News::Attacked(_) => ATTACKED_KEPT,
            News::Killed(_) | News::Pushed(_) => KILLED_KEPT,
        }
    }
}

/// Another player: the kill screen only names one, its id is known once its ship was in sight.
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    pub id: Option<i32>,
    name: String,
    key: String,
}

impl Player {
    pub fn new(id: Option<i32>, name: &str) -> Self {
        Self {
            id,
            name: name.trim().to_owned(),
            key: name_key(name),
        }
    }

    pub fn name(&self) -> &str {
        &self.name
    }

    /// Its name as compared: trimmed, lower case.
    pub fn key(&self) -> &str {
        &self.key
    }
}

/// A player's name as compared: trimmed, lower case.
pub fn name_key(name: &str) -> String {
    name.trim().to_lowercase()
}

/// What a bot tells the fleet in a tick: its presence (none: it has no hero), and its news,
/// which happened where the presence says.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Report {
    pub presence: Option<Presence>,
    pub news: Vec<News>,
}

/// News as the fleet keeps it: when (unix ms), which account told it, and on which map.
#[derive(Debug, Clone, PartialEq)]
pub struct Told {
    pub at: Unix,
    pub account: String,
    pub map: Option<u32>,
    pub news: News,
}

/// An account on the game server, by account id.
#[derive(Debug, Clone, PartialEq)]
pub struct Mate {
    pub account: String,
    pub presence: Presence,
}

/// A game server's state at one moment, shared by its accounts' views.
#[derive(Debug, Default, PartialEq)]
struct Snapshot {
    /// Its accounts, by account id.
    mates: Vec<Mate>,
    /// Its news, oldest first, none about our own heroes.
    news: Vec<Arc<Told>>,
}

/// The fleet as an account sees it: its game server's, read by [`Scope`]. [`Self::others`]
/// leaves the account out; [`Self::news`] has its own news too, [`Self::others_news`] not.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    server: String,
    /// The account it's for, and its map.
    me: String,
    map: Option<u32>,
    shared: Arc<Snapshot>,
}

impl View {
    /// The account itself, with its presence; none without one.
    pub fn me(&self) -> Option<&Mate> {
        self.shared.mates.iter().find(|m| m.account == self.me)
    }

    /// The other accounts within `scope`.
    pub fn others(&self, scope: Scope) -> impl Iterator<Item = &Mate> {
        (self.shared.mates.iter())
            .filter(move |m| m.account != self.me && self.within(scope, m.presence.map))
    }

    /// What happened within `scope`, oldest first, to the account itself too.
    pub fn news(&self, scope: Scope) -> impl Iterator<Item = &Told> {
        (self.shared.news.iter())
            .map(|t| &**t)
            .filter(move |t| self.within(scope, t.map))
    }

    /// What happened to the other accounts within `scope`.
    pub fn others_news(&self, scope: Scope) -> impl Iterator<Item = &Told> {
        self.news(scope).filter(|t| t.account != self.me)
    }

    /// What the account itself told, within `scope`.
    pub fn own_news(&self, scope: Scope) -> impl Iterator<Item = &Told> {
        self.news(scope).filter(|t| t.account == self.me)
    }

    /// The game server it's of (none: on none).
    pub fn server(&self) -> &str {
        &self.server
    }

    fn within(&self, scope: Scope, map: Option<u32>) -> bool {
        match scope {
            Scope::Server => true,
            Scope::Map => map.is_some() && map == self.map,
        }
    }
}

struct Posted {
    at: Unix,
    presence: Presence,
}

/// A game server's presence and news.
#[derive(Default)]
struct Server {
    presence: HashMap<String, Posted>,
    news: VecDeque<Arc<Told>>,
    /// Our heroes here, by user id and name key: ours for good, so news about them is dropped.
    ours: HashSet<i32>,
    our_names: HashSet<String>,
    /// When the next news ages out.
    next_out: Option<Unix>,
    /// Built on the first read after a change.
    snapshot: Option<Arc<Snapshot>>,
}

impl Server {
    fn changed(&mut self) {
        self.snapshot = None;
    }

    fn ours(&self, player: &Player) -> bool {
        player.id.is_some_and(|id| self.ours.contains(&id)) || self.our_names.contains(player.key())
    }

    fn lapse(&mut self, now: Unix) {
        let before = (self.presence.len(), self.news.len());
        self.presence.retain(|_, p| now - p.at < PRESENCE_LAPSE);
        if self.next_out.is_some_and(|at| now >= at) {
            self.news.retain(|t| now < out(t));
            self.next_out = self.news.iter().map(|t| out(t)).min();
        }
        if (self.presence.len(), self.news.len()) != before {
            self.changed();
        }
    }

    fn post(&mut self, account: &str, presence: Option<Presence>, now: Unix) {
        let Some(presence) = presence else {
            if self.presence.remove(account).is_some() {
                self.changed();
            }
            return;
        };
        self.ours.insert(presence.user_id);
        self.our_names.insert(name_key(&presence.name));
        if let Some(posted) = self.presence.get_mut(account)
            && posted.presence == presence
        {
            posted.at = now;
            return;
        }
        let posted = Posted { at: now, presence };
        self.presence.insert(account.to_owned(), posted);
        self.changed();
    }

    fn tell(&mut self, told: Told) {
        if self.ours(told.news.player()) {
            return;
        }
        // An attack told again renews the one before.
        if matches!(told.news, News::Attacked(_)) {
            (self.news).retain(|t| !(t.account == told.account && t.news == told.news));
        }
        self.next_out = Some(self.next_out.map_or(out(&told), |at| at.min(out(&told))));
        self.news.push_back(Arc::new(told));
        if self.news.len() > NEWS_MAX {
            self.news.pop_front();
        }
        self.changed();
    }

    fn snapshot(&mut self) -> Arc<Snapshot> {
        if let Some(snapshot) = &self.snapshot {
            return Arc::clone(snapshot);
        }
        let mut mates: Vec<Mate> = (self.presence.iter())
            .map(|(account, p)| Mate {
                account: account.clone(),
                presence: p.presence.clone(),
            })
            .collect();
        mates.sort_by(|a, b| a.account.cmp(&b.account));
        // News told before its hero was known as ours.
        let news = (self.news.iter())
            .filter(|t| !self.ours(t.news.player()))
            .cloned()
            .collect();
        let snapshot = Arc::new(Snapshot { mates, news });
        self.snapshot = Some(Arc::clone(&snapshot));
        snapshot
    }
}

/// When news ages out.
fn out(told: &Told) -> Unix {
    told.at + told.news.kept()
}

/// The fleet's shared state, by game server.
#[derive(Default)]
pub struct Hub {
    servers: HashMap<String, Server>,
    /// The game server each account last reported on.
    on: HashMap<String, String>,
    /// Each account's last view.
    views: HashMap<String, Arc<View>>,
    /// The view of an account on no game server.
    nowhere: Arc<View>,
}

impl Hub {
    /// One bot, once a tick: its report in, on game server `server` at `now`, and its game
    /// server's view back: the same `Arc` while nothing there changed.
    pub fn exchange(
        &mut self,
        account: &str,
        server: &str,
        report: Report,
        now: Unix,
    ) -> Arc<View> {
        if self.on.get(account).is_some_and(|s| s != server) {
            self.leave(account);
        }
        self.on.insert(account.to_owned(), server.to_owned());
        let here = self.servers.entry(server.to_owned()).or_default();
        here.lapse(now);
        let map = report.presence.as_ref().and_then(|p| p.map);
        here.post(account, report.presence, now);
        for news in report.news {
            let account = account.to_owned();
            here.tell(Told {
                at: now,
                account,
                map,
                news,
            });
        }
        let shared = here.snapshot();
        if let Some(view) = self.views.get(account)
            && view.server == server
            && Arc::ptr_eq(&view.shared, &shared)
        {
            return Arc::clone(view);
        }
        let view = Arc::new(View {
            server: server.to_owned(),
            me: account.to_owned(),
            map,
            shared,
        });
        self.views.insert(account.to_owned(), Arc::clone(&view));
        view
    }

    /// The account is on no game server now (no session): off the one it was on, and it sees
    /// nothing.
    pub fn leave(&mut self, account: &str) -> Arc<View> {
        self.views.remove(account);
        if let Some(server) = self.on.remove(account)
            && let Some(server) = self.servers.get_mut(&server)
        {
            server.post(account, None, 0);
        }
        Arc::clone(&self.nowhere)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn report(user_id: i32, map: u32, news: Vec<News>) -> Report {
        Report {
            presence: Some(Presence {
                name: format!("hero{user_id}"),
                user_id,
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

    fn attacked(id: i32) -> News {
        News::Attacked(Player::new(Some(id), "Pusher"))
    }

    fn accounts<'a>(mates: impl Iterator<Item = &'a Mate>) -> Vec<&'a str> {
        mates.map(|m| m.account.as_str()).collect()
    }

    /// Two game servers, the same map id: nothing of one is seen on the other.
    #[test]
    fn a_view_holds_only_its_game_server() {
        let mut hub = Hub::default();
        hub.exchange("a", "de2", report(1, 15, vec![killed("Pusher")]), 0);
        hub.exchange("b", "int1", report(2, 15, vec![killed("Other")]), 0);
        let view = hub.exchange("c", "de2", report(3, 15, vec![]), 10);
        assert_eq!(accounts(view.others(Scope::Server)), ["a"]);
        let told: Vec<_> = view.news(Scope::Server).map(|t| &t.account).collect();
        assert_eq!(told, ["a"]);
        let view = hub.exchange("d", "int1", report(4, 15, vec![]), 10);
        assert_eq!(accounts(view.others(Scope::Map)), ["b"]);
        assert_eq!(view.others_news(Scope::Map).count(), 1);
    }

    /// An account whose session moved to another game server sees that one's only, though its
    /// old view was cached and nothing else changed.
    #[test]
    fn a_session_moved_to_another_server_sees_only_that_one() {
        let mut hub = Hub::default();
        hub.exchange("a", "de1", report(1, 15, vec![killed("Pusher")]), 0);
        let before = hub.exchange("b", "de1", report(2, 15, vec![]), 0);
        assert_eq!(before.others(Scope::Server).count(), 1);
        let after = hub.exchange("b", "de2", Report::default(), 0);
        assert_eq!(after.others(Scope::Server).count(), 0);
        assert_eq!(after.news(Scope::Server).count(), 0);
        assert!(after.me().is_none());
        // And it's gone from the old one.
        let view = hub.exchange("a", "de1", report(1, 15, vec![]), 0);
        assert_eq!(view.others(Scope::Server).count(), 0);
        // No session: nothing.
        let gone = hub.leave("a");
        assert_eq!(gone.news(Scope::Server).count(), 0);
    }

    /// The map scope: the others on its map, the news told there.
    #[test]
    fn the_map_scope_is_the_accounts_map_on_its_server() {
        let mut hub = Hub::default();
        hub.exchange("a", "de2", report(1, 15, vec![killed("Pusher")]), 0);
        hub.exchange("b", "de2", report(2, 16, vec![killed("Other")]), 0);
        let view = hub.exchange("c", "de2", report(3, 16, vec![]), 10);
        assert_eq!(accounts(view.others(Scope::Server)), ["a", "b"]);
        assert_eq!(accounts(view.others(Scope::Map)), ["b"]);
        let told: Vec<_> = view.news(Scope::Map).map(|t| &t.news).collect();
        assert_eq!(told, [&killed("Other")]);
        assert_eq!(view.me().map(|m| m.presence.user_id), Some(3));
        // Without a map of its own, nothing is on its map.
        let none = hub.exchange("d", "de2", Report::default(), 10);
        assert_eq!(none.others(Scope::Map).count(), 0);
        assert_eq!(none.news(Scope::Map).count(), 0);
    }

    #[test]
    fn its_own_news_is_in_its_view_not_among_the_others() {
        let mut hub = Hub::default();
        let view = hub.exchange("a", "de2", report(1, 15, vec![killed("Pusher")]), 0);
        assert_eq!(view.news(Scope::Server).count(), 1);
        assert_eq!(view.others_news(Scope::Server).count(), 0);
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), 0);
        assert_eq!(view.others_news(Scope::Server).count(), 1);
    }

    /// News about one of our own heroes (by id or name) isn't kept, even told before that hero
    /// was known.
    #[test]
    fn news_about_our_own_heroes_is_dropped() {
        let mut hub = Hub::default();
        let early = vec![News::Attacked(Player::new(Some(2), "x")), killed("HERO2")];
        hub.exchange("a", "de2", report(1, 15, early), 0);
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), 0);
        assert_eq!(view.news(Scope::Server).count(), 0);
        hub.exchange("a", "de2", report(1, 15, vec![killed("hero2")]), 1);
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), 1);
        assert_eq!(view.news(Scope::Server).count(), 0);
    }

    /// An attack told again renews the one before: attacks never crowd out kills.
    #[test]
    fn an_attack_told_again_renews_the_one_before() {
        let mut hub = Hub::default();
        hub.exchange("a", "de2", report(1, 15, vec![killed("Pusher")]), 0);
        for at in 1..=NEWS_MAX as Unix {
            hub.exchange("a", "de2", report(1, 15, vec![attacked(9)]), at);
        }
        let view = hub.exchange("b", "de2", report(2, 15, vec![attacked(9)]), 2000);
        let news: Vec<_> = (view.news(Scope::Server))
            .map(|t| (t.at, t.account.as_str()))
            .collect();
        assert_eq!(news, [(0, "a"), (NEWS_MAX as Unix, "a"), (2000, "b")]);
    }

    #[test]
    fn presence_lapses_and_news_ages_by_kind() {
        let mut hub = Hub::default();
        hub.exchange(
            "a",
            "de2",
            report(1, 15, vec![killed("Pusher"), attacked(9)]),
            0,
        );
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), PRESENCE_LAPSE - 1);
        assert_eq!(view.others(Scope::Server).count(), 1);
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), PRESENCE_LAPSE);
        assert_eq!(view.others(Scope::Server).count(), 0);
        assert_eq!(view.news(Scope::Server).count(), 2);
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), ATTACKED_KEPT);
        assert_eq!(view.news(Scope::Server).count(), 1);
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), KILLED_KEPT);
        assert_eq!(view.news(Scope::Server).count(), 0);
        // No presence: off at once.
        hub.exchange("a", "de2", report(1, 15, vec![]), KILLED_KEPT);
        hub.exchange("a", "de2", Report::default(), KILLED_KEPT + 1);
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), KILLED_KEPT + 2);
        assert_eq!(view.others(Scope::Server).count(), 0);
    }

    /// Nothing changed: the same view. A change on another game server doesn't rebuild it.
    #[test]
    fn the_view_is_rebuilt_only_when_its_server_changed() {
        let mut hub = Hub::default();
        hub.exchange("a", "de2", report(1, 15, vec![]), 0);
        let first = hub.exchange("b", "de2", report(2, 15, vec![]), 0);
        hub.exchange("a", "de2", report(1, 15, vec![]), 100);
        hub.exchange("c", "int1", report(3, 15, vec![killed("Other")]), 100);
        let same = hub.exchange("b", "de2", report(2, 15, vec![]), 100);
        assert!(Arc::ptr_eq(&first, &same));
        // A mate moved on: a new one, shared with that mate.
        let a = hub.exchange("a", "de2", report(1, 16, vec![]), 200);
        let moved = hub.exchange("b", "de2", report(2, 15, vec![]), 200);
        assert!(!Arc::ptr_eq(&first, &moved));
        assert!(Arc::ptr_eq(&a.shared, &moved.shared));
        assert_eq!(moved.others(Scope::Map).count(), 0);
    }

    #[test]
    fn news_past_the_cap_drops_the_oldest_of_that_server() {
        let mut hub = Hub::default();
        hub.exchange("x", "int1", report(9, 15, vec![killed("Kept")]), 0);
        let news = (0..NEWS_MAX + 5).map(|i| killed(&i.to_string())).collect();
        let view = hub.exchange("a", "de2", report(1, 15, news), 0);
        assert_eq!(view.news(Scope::Server).count(), NEWS_MAX);
        assert_eq!(view.news(Scope::Server).next().unwrap().news, killed("5"));
        let view = hub.exchange("x", "int1", report(9, 15, vec![]), 0);
        assert_eq!(view.news(Scope::Server).count(), 1);
    }
}
