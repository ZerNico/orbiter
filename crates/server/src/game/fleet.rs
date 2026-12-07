//! What the fleet's running accounts share: each bot, once a tick, hands the [`Hub`] its
//! [`Report`] (its [`Presence`], kept up to date, and its [`News`], told once) and gets back the
//! [`View`] of its game server: the other accounts there, what happened to any of them, and the
//! group board. Kept in memory, on the wall clock (unix ms), which the caller passes in.
//!
//! Game servers are separate universes (the same map id, other players): a view only ever holds
//! its own game server's, and a reader narrows it further by [`Scope`].

use std::collections::{HashMap, VecDeque};
use std::sync::Arc;

use crate::api::{BoardEntry, BoardGate};
use crate::game::behaviours::group::Board;
use crate::game::world::Unix;

/// A presence not posted again for this long is gone (its bot stopped).
pub const PRESENCE_LAPSE: Unix = 3000;
/// News is kept this long…
pub const NEWS_KEPT: Unix = 6 * 3_600_000;
/// …and at most this many.
const NEWS_MAX: usize = 1000;

/// How far a reader looks: the account's game server, or only its map there. There's no wider
/// one in a view: what one game server's players do means nothing on another.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Server,
    Map,
}

/// An account's state, posted every tick.
#[derive(Debug, Clone, PartialEq)]
pub struct Presence {
    /// The hero's name and user id.
    pub name: String,
    pub user_id: i32,
    pub map: Option<u32>,
    /// The group it's in: its leader's user id (0: none).
    pub group_leader: i32,
    /// The group gate its module goes for, and the stage it's on (0: not in yet).
    pub gate: Option<(BoardGate, i32)>,
}

/// Something that happened to an account, told once.
#[derive(Debug, Clone, PartialEq)]
pub enum News {
    /// An enemy player fired at it (told again every so often while it goes on).
    Attacked(Player),
    /// A player killed it.
    Killed(Player),
}

/// Another player: the kill screen only names one, its id is known once its ship was in sight.
#[derive(Debug, Clone, PartialEq)]
pub struct Player {
    pub id: Option<i32>,
    pub name: String,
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

/// Another account on the same game server, by account id.
#[derive(Debug, Clone, PartialEq)]
pub struct Mate {
    pub account: String,
    pub presence: Presence,
}

/// The fleet as an account sees it: its game server's, read by [`Scope`].
#[derive(Debug, Clone, Default, PartialEq)]
pub struct View {
    /// The account it's for, and its map.
    me: String,
    map: Option<u32>,
    /// The other accounts there, by account id.
    mates: Vec<Mate>,
    /// What happened there, oldest first, its own news too.
    news: Vec<Told>,
    /// The group board: the accounts there going for a group gate, itself too.
    pub board: Board,
}

impl View {
    /// The other accounts within `scope`.
    pub fn mates(&self, scope: Scope) -> impl Iterator<Item = &Mate> {
        (self.mates.iter()).filter(move |m| self.within(scope, m.presence.map))
    }

    /// What happened within `scope`, oldest first: to the account itself too.
    pub fn news(&self, scope: Scope) -> impl Iterator<Item = &Told> {
        (self.news.iter()).filter(move |t| self.within(scope, t.map))
    }

    /// What happened to the other accounts within `scope`.
    pub fn theirs(&self, scope: Scope) -> impl Iterator<Item = &Told> {
        self.news(scope).filter(|t| t.account != self.me)
    }

    /// A view of nothing but this group board.
    #[cfg(test)]
    pub fn with_board(board: Board) -> Self {
        Self {
            board,
            ..Self::default()
        }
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
    server: String,
    presence: Presence,
}

/// The fleet's shared state: the accounts' presence and news, by game server.
#[derive(Default)]
pub struct Hub {
    presence: HashMap<String, Posted>,
    /// The news, and the game server it happened on.
    news: VecDeque<(String, Told)>,
    /// Bumped by every change a view shows.
    version: u64,
    /// Each account's last view, and the version it was built at.
    views: HashMap<String, (u64, Arc<View>)>,
}

impl Hub {
    /// One bot, once a tick: its report in (on game server `server`, at `now`), the lapsed
    /// presence and news out, and its game server's view back: the same `Arc` while nothing in
    /// it changed.
    pub fn exchange(
        &mut self,
        account: &str,
        server: &str,
        report: Report,
        now: Unix,
    ) -> Arc<View> {
        self.lapse(now);
        let map = report.presence.as_ref().and_then(|p| p.map);
        self.post(account, server, report.presence, now);
        for news in report.news {
            let told = Told {
                at: now,
                account: account.to_owned(),
                map,
                news,
            };
            self.news.push_back((server.to_owned(), told));
            self.version += 1;
        }
        if self.news.len() > NEWS_MAX {
            self.news.drain(..self.news.len() - NEWS_MAX);
        }
        let version = self.version;
        if let Some((built, view)) = self.views.get(account)
            && *built == version
        {
            return Arc::clone(view);
        }
        let view = Arc::new(self.view(account, server));
        (self.views).insert(account.to_owned(), (version, Arc::clone(&view)));
        view
    }

    fn post(&mut self, account: &str, server: &str, presence: Option<Presence>, now: Unix) {
        let Some(presence) = presence else {
            if self.presence.remove(account).is_some() {
                self.version += 1;
            }
            return;
        };
        if let Some(posted) = self.presence.get_mut(account)
            && posted.server == server
            && posted.presence == presence
        {
            posted.at = now;
            return;
        }
        let posted = Posted {
            at: now,
            server: server.to_owned(),
            presence,
        };
        self.presence.insert(account.to_owned(), posted);
        self.version += 1;
    }

    fn lapse(&mut self, now: Unix) {
        let before = (self.presence.len(), self.news.len());
        self.presence.retain(|_, p| now - p.at < PRESENCE_LAPSE);
        while (self.news.front()).is_some_and(|(_, t)| now - t.at >= NEWS_KEPT) {
            self.news.pop_front();
        }
        if (self.presence.len(), self.news.len()) != before {
            self.version += 1;
        }
    }

    fn view(&self, me: &str, server: &str) -> View {
        let here = || (self.presence.iter()).filter(|(_, p)| p.server == server);
        let mut mates: Vec<Mate> = here()
            .filter(|(account, _)| *account != me)
            .map(|(account, p)| Mate {
                account: account.clone(),
                presence: p.presence.clone(),
            })
            .collect();
        mates.sort_by(|a, b| a.account.cmp(&b.account));
        let board = here()
            .filter_map(|(_, p)| {
                let (gate, stage) = p.presence.gate?;
                Some(BoardEntry {
                    account: p.presence.name.clone(),
                    user_id: p.presence.user_id,
                    gate,
                    stage,
                    map: p.presence.map.unwrap_or(0),
                    group_leader: p.presence.group_leader,
                    leader: false,
                })
            })
            .collect();
        let news = (self.news.iter())
            .filter(|(s, _)| s == server)
            .map(|(_, t)| t.clone())
            .collect();
        View {
            me: me.to_owned(),
            map: self.presence.get(me).and_then(|p| p.presence.map),
            mates,
            news,
            board: Board::new(board),
        }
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
        assert_eq!(accounts(view.mates(Scope::Server)), ["a"]);
        let told: Vec<_> = view.news(Scope::Server).map(|t| &t.account).collect();
        assert_eq!(told, ["a"]);
        let view = hub.exchange("d", "int1", report(4, 15, vec![]), 10);
        assert_eq!(accounts(view.mates(Scope::Map)), ["b"]);
        assert_eq!(view.theirs(Scope::Map).count(), 1);
    }

    /// The map scope: the others on its map, the news told there.
    #[test]
    fn the_map_scope_is_the_accounts_map_on_its_server() {
        let mut hub = Hub::default();
        hub.exchange("a", "de2", report(1, 15, vec![killed("Pusher")]), 0);
        hub.exchange("b", "de2", report(2, 16, vec![killed("Other")]), 0);
        let view = hub.exchange("c", "de2", report(3, 16, vec![]), 10);
        assert_eq!(accounts(view.mates(Scope::Server)), ["a", "b"]);
        assert_eq!(accounts(view.mates(Scope::Map)), ["b"]);
        let told: Vec<_> = view.news(Scope::Map).map(|t| &t.news).collect();
        assert_eq!(told, [&killed("Other")]);
        // Without a map of its own, nothing is on its map.
        let none = hub.exchange("d", "de2", Report::default(), 10);
        assert_eq!(none.mates(Scope::Map).count(), 0);
        assert_eq!(none.news(Scope::Map).count(), 0);
    }

    #[test]
    fn its_own_news_is_in_its_view_not_among_the_others() {
        let mut hub = Hub::default();
        let view = hub.exchange("a", "de2", report(1, 15, vec![killed("Pusher")]), 0);
        assert_eq!(view.news(Scope::Server).count(), 1);
        assert_eq!(view.theirs(Scope::Server).count(), 0);
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), 0);
        assert_eq!(view.theirs(Scope::Server).count(), 1);
    }

    #[test]
    fn presence_lapses_and_news_ages_out() {
        let mut hub = Hub::default();
        hub.exchange("a", "de2", report(1, 15, vec![killed("Pusher")]), 0);
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), PRESENCE_LAPSE - 1);
        assert_eq!(view.mates(Scope::Server).count(), 1);
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), PRESENCE_LAPSE);
        assert_eq!(view.mates(Scope::Server).count(), 0);
        assert_eq!(view.news(Scope::Server).count(), 1);
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), NEWS_KEPT);
        assert_eq!(view.news(Scope::Server).count(), 0);
        // No presence: off at once.
        hub.exchange("a", "de2", report(1, 15, vec![]), NEWS_KEPT);
        hub.exchange("a", "de2", Report::default(), NEWS_KEPT + 1);
        let view = hub.exchange("b", "de2", report(2, 15, vec![]), NEWS_KEPT + 2);
        assert_eq!(view.mates(Scope::Server).count(), 0);
    }

    #[test]
    fn the_view_is_rebuilt_only_when_something_in_it_changed() {
        let mut hub = Hub::default();
        hub.exchange("a", "de2", report(1, 15, vec![]), 0);
        let first = hub.exchange("b", "de2", report(2, 15, vec![]), 0);
        // The same reports again: the same view.
        hub.exchange("a", "de2", report(1, 15, vec![]), 100);
        let same = hub.exchange("b", "de2", report(2, 15, vec![]), 100);
        assert!(Arc::ptr_eq(&first, &same));
        // A mate moved on: a new one.
        hub.exchange("a", "de2", report(1, 16, vec![]), 200);
        let moved = hub.exchange("b", "de2", report(2, 15, vec![]), 200);
        assert!(!Arc::ptr_eq(&first, &moved));
        assert_eq!(moved.mates(Scope::Map).count(), 0);
    }

    #[test]
    fn the_board_is_the_presence_going_for_a_group_gate() {
        let mut hub = Hub::default();
        let gate = || {
            let mut gate = report(9, 200, vec![]);
            gate.presence.as_mut().unwrap().gate = Some((BoardGate::Hades, 2));
            gate
        };
        hub.exchange("a", "de2", gate(), 0);
        hub.exchange("b", "de2", report(5, 15, vec![]), 0);
        hub.exchange("c", "int1", report(6, 200, vec![]), 0);
        let view = hub.exchange("a", "de2", report(9, 200, vec![]), 0);
        assert!(view.board.0.is_empty());
        let view = hub.exchange("a", "de2", gate(), 1);
        assert_eq!(view.board.0.len(), 1);
        let entry = view.board.mine(9).unwrap();
        assert_eq!(
            (entry.account.as_str(), entry.stage, entry.map),
            ("hero9", 2, 200)
        );
        assert!(entry.leader);
    }

    #[test]
    fn news_past_the_cap_drops_the_oldest() {
        let mut hub = Hub::default();
        let news = (0..NEWS_MAX + 5).map(|i| killed(&i.to_string())).collect();
        let view = hub.exchange("a", "de2", report(1, 15, news), 0);
        assert_eq!(view.news(Scope::Server).count(), NEWS_MAX);
        assert_eq!(view.news(Scope::Server).next().unwrap().news, killed("5"));
    }
}
