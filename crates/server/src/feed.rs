//! What one UI socket is sent of the accounts: the topics it subscribed to (`Call::Subscribe`),
//! each as its value in full first, then as JSON Merge Patches (RFC 7386) of what this socket
//! was last sent, so what didn't change (recipes, quests, the map's stations…) costs nothing.
//! Each topic goes at most so often ([`every`]), the latest value then: a socket that falls
//! behind skips states, it never queues them.
//!
//! - `fleet`: every account in summary ([`FleetView`]).
//! - `game:<id>`: the account's game and stats in full ([`LiveView`]).
//! - `details:<id>`: what only the settings show of its game ([`DetailsView`]).
//! - `catalogue`: the hulls and items a loadout template can name (it never changes).

use std::collections::{BTreeMap, HashMap};
use std::sync::Arc;
use std::time::{Duration, Instant};

use serde::Serialize;
use serde_json::{Map, Value};

use crate::api::{DetailsView, FleetView, LiveView, ServerMsg};
use crate::fleet::{AccountUpdate, Event};

/// How often the flush runs to send what waited for its turn.
pub const FLUSH_EVERY: Duration = Duration::from_millis(50);

pub struct Feed {
    /// Each account as the fleet last said, and their order.
    accounts: HashMap<String, Arc<AccountUpdate>>,
    ids: Vec<String>,
    /// The topics subscribed to, by name.
    topics: HashMap<String, Topic>,
}

#[derive(Default)]
struct Topic {
    /// The value as last sent; none before the first.
    sent: Option<Value>,
    at: Option<Instant>,
    /// It may have changed since.
    stale: bool,
}

#[derive(Clone, Copy)]
enum Kind<'a> {
    Fleet,
    Catalogue,
    Game(&'a str),
    Details(&'a str),
}

fn kind(topic: &str) -> Option<Kind<'_>> {
    match topic {
        "fleet" => return Some(Kind::Fleet),
        "catalogue" => return Some(Kind::Catalogue),
        _ => {}
    }
    (topic.strip_prefix("game:").map(Kind::Game))
        .or_else(|| topic.strip_prefix("details:").map(Kind::Details))
}

/// A topic goes at most this often.
fn every(kind: Kind) -> Duration {
    match kind {
        Kind::Fleet | Kind::Catalogue | Kind::Details(_) => Duration::from_secs(1),
        Kind::Game(_) => Duration::from_millis(250),
    }
}

impl Feed {
    /// For a socket starting with these accounts, in their order.
    pub fn new(accounts: Vec<Arc<AccountUpdate>>) -> Self {
        let mut feed = Self {
            accounts: HashMap::new(),
            ids: Vec::new(),
            topics: HashMap::new(),
        };
        feed.resync(accounts);
        feed
    }

    /// The accounts as they are now, after the socket missed changes: what it's sent next is
    /// still a patch of what it was sent.
    pub fn resync(&mut self, accounts: Vec<Arc<AccountUpdate>>) {
        self.ids = accounts.iter().map(|a| a.view.id.clone()).collect();
        self.accounts = (accounts.into_iter())
            .map(|a| (a.view.id.clone(), a))
            .collect();
        for topic in self.topics.values_mut() {
            topic.stale = true;
        }
    }

    /// The UI shows these topics now: the new ones go in full at once, the others are dropped.
    pub fn subscribe(&mut self, topics: Vec<String>, now: Instant) -> Vec<ServerMsg> {
        let mut kept = HashMap::new();
        for name in topics.into_iter().filter(|t| kind(t).is_some()) {
            let topic = self.topics.remove(&name).unwrap_or(Topic {
                stale: true,
                ..Topic::default()
            });
            kept.insert(name, topic);
        }
        self.topics = kept;
        self.flush(now)
    }

    /// What the socket is sent now of a change in the fleet.
    pub fn event(&mut self, event: Event, now: Instant) -> Vec<ServerMsg> {
        match event {
            Event::Fleet(event) => return vec![ServerMsg::Fleet { event }],
            Event::Account(account) => {
                let id = account.view.id.clone();
                if !self.accounts.contains_key(&id) {
                    self.ids.push(id.clone());
                }
                self.accounts.insert(id.clone(), account);
                self.touch(&id);
            }
            Event::Order(ids) => {
                self.accounts.retain(|id, _| ids.contains(id));
                for gone in self.ids.iter().filter(|id| !ids.contains(id)) {
                    for topic in [format!("game:{gone}"), format!("details:{gone}")] {
                        self.topics.entry(topic).and_modify(|t| t.stale = true);
                    }
                }
                self.ids = ids;
                (self.topics.entry("fleet".into())).and_modify(|t| t.stale = true);
            }
        }
        self.flush(now)
    }

    /// Account `id` changed: the topics that show it.
    fn touch(&mut self, id: &str) {
        for topic in [
            "fleet".to_owned(),
            format!("game:{id}"),
            format!("details:{id}"),
        ] {
            if let Some(topic) = self.topics.get_mut(&topic) {
                topic.stale = true;
            }
        }
    }

    /// The topics that changed and whose turn came, each as a patch of what was sent.
    pub fn flush(&mut self, now: Instant) -> Vec<ServerMsg> {
        let mut out = Vec::new();
        for (name, topic) in &mut self.topics {
            let kind = kind(name).expect("only known topics are kept");
            if !topic.stale || topic.at.is_some_and(|at| now < at + every(kind)) {
                continue;
            }
            topic.stale = false;
            let value = value(&self.accounts, &self.ids, kind);
            let (full, patch) = match &topic.sent {
                None => (true, value.clone()),
                Some(sent) => match diff(sent, &value) {
                    Some(patch) => (false, patch),
                    None => continue,
                },
            };
            out.push(ServerMsg::Topic {
                topic: name.clone(),
                full,
                patch,
            });
            topic.sent = Some(value);
            topic.at = Some(now);
        }
        out
    }
}

/// A topic's value now.
fn value(accounts: &HashMap<String, Arc<AccountUpdate>>, ids: &[String], kind: Kind) -> Value {
    match kind {
        Kind::Fleet => json(&FleetView {
            ids: (ids.iter())
                .filter(|id| accounts.contains_key(*id))
                .cloned()
                .collect(),
            accounts: (accounts.iter())
                .map(|(id, a)| (id.clone(), a.view.clone()))
                .collect::<BTreeMap<_, _>>(),
        }),
        Kind::Game(id) => {
            let account = accounts.get(id);
            json(&LiveView {
                game: account.and_then(|a| a.game.clone()),
                stats: account.and_then(|a| a.stats.clone()),
            })
        }
        Kind::Catalogue => json(&crate::game::behaviours::auto_loadout::catalogue()),
        Kind::Details(id) => json(&DetailsView {
            details: accounts.get(id).and_then(|a| a.details.clone()),
        }),
    }
}

fn json(value: &impl Serialize) -> Value {
    serde_json::to_value(value).expect("API types always serialize")
}

/// The JSON Merge Patch (RFC 7386) that makes `old` into `new`; none if they're the same. A
/// `null` in it removes a field, so the topics' values have none (`None` is left out).
fn diff(old: &Value, new: &Value) -> Option<Value> {
    let (Value::Object(old), Value::Object(new)) = (old, new) else {
        return (old != new).then(|| new.clone());
    };
    let mut patch = Map::new();
    for key in old.keys().filter(|k| !new.contains_key(*k)) {
        patch.insert(key.clone(), Value::Null);
    }
    for (key, value) in new {
        let changed = match old.get(key) {
            Some(was) => diff(was, value),
            None => Some(value.clone()),
        };
        if let Some(changed) = changed {
            patch.insert(key.clone(), changed);
        }
    }
    (!patch.is_empty()).then_some(Value::Object(patch))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{
        AccountOptions, AccountStatus, AccountView, FleetEvent, GameDetails, GameSummary, GameView,
        LoginView, ModuleKind, QuestView, StatsSummary, StatsView,
    };
    use crate::game::testing::{hero, with_hero};

    fn game(x: i32) -> GameView {
        let mut game = with_hero(hero(1)).view(0).unwrap();
        game.x = x;
        game
    }

    fn details() -> GameDetails {
        with_hero(hero(1)).details(0)
    }

    fn stats(runtime: u64) -> StatsView {
        let mut stats = crate::game::stats::Stats::default().view();
        stats.runtime = runtime;
        stats
    }

    fn account(id: &str, game: Option<GameView>, stats: Option<StatsView>) -> Arc<AccountUpdate> {
        let view = AccountView {
            id: id.into(),
            name: id.into(),
            server: None,
            login: LoginView::Sid {},
            options: AccountOptions::default(),
            proxy: None,
            profile: "default".into(),
            status: AccountStatus::Running,
            problem: None,
            session: None,
            game: game.as_ref().map(GameSummary::from),
            running: true,
            scheduler: None,
            rotation: Box::default(),
            rotation_status: None,
            command: None,
            gates: Box::default(),
            stats: stats.as_ref().map(StatsSummary::from),
            watching: false,
            group: None,
            module: ModuleKind::default(),
            pact: None,
        };
        let details = game.is_some().then(details);
        Arc::new(AccountUpdate {
            view,
            game,
            details,
            stats,
        })
    }

    fn playing(id: &str, x: i32, runtime: u64) -> Event {
        Event::Account(account(id, Some(game(x)), Some(stats(runtime))))
    }

    /// A UI: what its socket was sent, applied as it applies it.
    #[derive(Default)]
    struct Ui {
        topics: HashMap<String, Value>,
        /// Each message, like `game:a full` or `fleet {"accounts":{"a":{"game":…}}}`.
        said: Vec<String>,
    }

    impl Ui {
        fn take(&mut self, messages: Vec<ServerMsg>) -> Vec<String> {
            let mut said = Vec::new();
            for message in messages {
                let ServerMsg::Topic { topic, full, patch } = message else {
                    said.push("other".into());
                    continue;
                };
                if full {
                    said.push(format!("{topic} full"));
                    self.topics.insert(topic, patch);
                } else {
                    said.push(format!("{topic} {patch}"));
                    let value = self.topics.get_mut(&topic).expect("a patch of nothing");
                    merge(value, &patch);
                }
            }
            self.said.extend(said.clone());
            said
        }
    }

    /// RFC 7386's MergePatch, as the UI applies it.
    fn merge(target: &mut Value, patch: &Value) {
        let Value::Object(patch) = patch else {
            *target = patch.clone();
            return;
        };
        if !target.is_object() {
            *target = Value::Object(Map::new());
        }
        let target = target.as_object_mut().unwrap();
        for (key, value) in patch {
            if value.is_null() {
                target.remove(key);
            } else {
                merge(target.entry(key.clone()).or_insert(Value::Null), value);
            }
        }
    }

    fn topics(names: &[&str]) -> Vec<String> {
        names.iter().map(|&n| n.to_owned()).collect()
    }

    #[test]
    fn a_topic_comes_whole_then_as_what_changed() {
        let t = Instant::now();
        let mut feed = Feed::new(vec![account("a", Some(game(0)), Some(stats(0)))]);
        let mut ui = Ui::default();
        let sent = ui.take(feed.subscribe(topics(&["game:a"]), t));
        assert_eq!(sent, ["game:a full"]);
        // Too soon after the last: it waits for its turn, then the latest goes.
        assert!(feed.event(playing("a", 10, 0), t).is_empty());
        assert!(feed.event(playing("a", 20, 0), t).is_empty());
        let later = t + Duration::from_millis(250);
        assert_eq!(ui.take(feed.flush(later)), [r#"game:a {"game":{"x":20}}"#]);
        // Nothing changed: nothing goes.
        let quiet = later + Duration::from_secs(1);
        assert!(feed.event(playing("a", 20, 0), quiet).is_empty());
        let value = value(&feed.accounts, &feed.ids, Kind::Game("a"));
        assert_eq!(ui.topics["game:a"], value);
    }

    #[test]
    fn only_the_subscribed_topics_go() {
        let t = Instant::now();
        let mut feed = Feed::new(vec![account("a", Some(game(0)), None)]);
        let mut ui = Ui::default();
        let sent = ui.take(feed.subscribe(topics(&["fleet"]), t));
        assert_eq!(sent, ["fleet full"]);
        // The hero moved: the summary didn't change.
        let moved = Event::Account(account("a", Some(game(10)), None));
        assert!(feed.event(moved, t + Duration::from_secs(1)).is_empty());
        let both = topics(&["fleet", "details:a", "nonsense"]);
        assert_eq!(ui.take(feed.subscribe(both, t)), ["details:a full"]);
        assert_eq!(feed.topics.len(), 2);
        // Dropped and asked for again: whole again.
        feed.subscribe(topics(&["fleet"]), t);
        let again = feed.subscribe(topics(&["fleet", "details:a"]), t);
        assert_eq!(ui.take(again), ["details:a full"]);
    }

    #[test]
    fn the_slow_parts_go_only_when_they_change() {
        let t = Instant::now();
        let s = |s| t + Duration::from_secs(s);
        let mut feed = Feed::new(vec![account("a", Some(game(0)), None)]);
        let mut ui = Ui::default();
        ui.take(feed.subscribe(topics(&["game:a", "details:a"]), t));
        let mut changed = game(1);
        changed.quests = vec![QuestView {
            id: 7,
            kind: "Mission".into(),
            name: String::new(),
            min_level: 1,
            status: "running".into(),
            selected: false,
            workable: true,
            conditions: Vec::new(),
        }];
        let update = |game: &GameView| Event::Account(account("a", Some(game.clone()), None));
        let sent = ui.take(feed.event(update(&changed), s(1)));
        assert_eq!(sent.len(), 1);
        let patch: Value = serde_json::from_str(&sent[0]["game:a ".len()..]).unwrap();
        let mut keys: Vec<_> = patch["game"].as_object().unwrap().keys().collect();
        keys.sort();
        assert_eq!(keys, ["quests", "x"]);
        changed.x = 2;
        let sent = ui.take(feed.event(update(&changed), s(2)));
        assert_eq!(sent, [r#"game:a {"game":{"x":2}}"#]);
        // Out of the game: its game goes, the details' too.
        let sent = ui.take(feed.event(Event::Account(account("a", None, None)), s(3)));
        assert_eq!(sent.len(), 2);
        assert!(
            sent.contains(&r#"game:a {"game":null}"#.to_owned()),
            "{sent:?}"
        );
        let gone = r#"details:a {"details":null}"#.to_owned();
        assert!(sent.contains(&gone), "{sent:?}");
        assert_eq!(ui.topics["game:a"], serde_json::json!({}));
    }

    #[test]
    fn the_fleet_goes_at_most_once_a_second() {
        let t = Instant::now();
        let ms = |ms| t + Duration::from_millis(ms);
        let mut feed = Feed::new(vec![account("a", Some(game(0)), Some(stats(0)))]);
        let mut ui = Ui::default();
        ui.take(feed.subscribe(topics(&["fleet"]), t));
        let hit = |hitpoints: i64| {
            let mut g = game(0);
            g.hitpoints = hitpoints;
            Event::Account(account("a", Some(g), Some(stats(0))))
        };
        assert!(feed.event(hit(90), ms(100)).is_empty());
        assert!(feed.event(hit(80), ms(500)).is_empty());
        assert!(feed.flush(ms(900)).is_empty());
        let sent = ui.take(feed.flush(ms(1000)));
        let hp = r#"fleet {"accounts":{"a":{"game":{"hitpoints":80}}}}"#;
        assert_eq!(sent, [hp]);
        assert!(feed.flush(ms(5000)).is_empty());
        // A new account, the order, a removal: all the fleet topic's.
        let sent = ui.take(feed.event(playing("b", 0, 0), ms(6000)));
        assert_eq!(sent.len(), 1);
        assert!(sent[0].contains(r#""ids":["a","b"]"#), "{sent:?}");
        ui.take(feed.event(Event::Order(topics(&["b"])), ms(7000)));
        assert_eq!(ui.topics["fleet"]["ids"], serde_json::json!(["b"]));
        assert!(ui.topics["fleet"]["accounts"].get("a").is_none());
        // Settings go at once, whatever the topics.
        let event = Event::Fleet(Box::new(FleetEvent::Quests { quests: Vec::new() }));
        assert_eq!(ui.take(feed.event(event, ms(7001))), ["other"]);
    }

    /// Two sockets, each with its own topics and its own memory of what it was sent; one
    /// reconnects (a new socket) and starts from full values while the other goes on.
    #[test]
    fn each_socket_is_sent_its_own() {
        let t = Instant::now();
        let s = |s| t + Duration::from_secs(s);
        let start = || {
            vec![
                account("a", Some(game(0)), Some(stats(0))),
                account("b", Some(game(0)), Some(stats(0))),
            ]
        };
        let (mut one, mut two) = (Feed::new(start()), Feed::new(start()));
        let (mut ui1, mut ui2) = (Ui::default(), Ui::default());
        ui1.take(one.subscribe(topics(&["fleet", "game:a"]), t));
        ui2.take(two.subscribe(topics(&["fleet", "game:a", "game:b"]), t));
        let events = [
            playing("a", 10, 1),
            playing("b", 10, 1),
            playing("a", 20, 2),
            playing("b", 20, 2),
        ];
        for (n, event) in events.into_iter().enumerate() {
            let at = s(n as u64 + 1);
            ui1.take(one.event(event.clone(), at));
            ui2.take(two.event(event, at));
        }
        assert!(!ui1.said.iter().any(|s| s.starts_with("game:b")));
        assert!(ui2.said.iter().any(|s| s.starts_with("game:b {")));
        // The second reconnects: a new socket, from full values.
        let now: Vec<_> = (two.ids.iter())
            .map(|id| two.accounts[id].clone())
            .collect();
        let mut two = Feed::new(now);
        let mut ui2 = Ui::default();
        let sent = ui2.take(two.subscribe(topics(&["fleet", "game:b"]), s(5)));
        assert_eq!(sent.len(), 2);
        assert!(sent.iter().all(|s| s.ends_with(" full")), "{sent:?}");
        for (n, event) in [playing("a", 30, 3), playing("b", 30, 3)]
            .into_iter()
            .enumerate()
        {
            let at = s(n as u64 + 6);
            ui1.take(one.event(event.clone(), at));
            ui2.take(two.event(event, at));
        }
        ui1.take(one.flush(s(10)));
        ui2.take(two.flush(s(10)));
        // Each UI holds exactly the values now.
        for (feed, ui) in [(&one, &ui1), (&two, &ui2)] {
            for (name, value) in &ui.topics {
                let kind = kind(name).unwrap();
                let now = super::value(&feed.accounts, &feed.ids, kind);
                assert_eq!(*value, now, "{name}");
            }
        }
        assert_eq!(ui1.topics["game:a"]["game"]["x"], 30);
        assert_eq!(ui2.topics["game:b"]["game"]["x"], 30);
    }

    #[test]
    fn a_socket_that_fell_behind_goes_on_from_what_it_was_sent() {
        let t = Instant::now();
        let mut feed = Feed::new(vec![account("a", Some(game(0)), None)]);
        let mut ui = Ui::default();
        ui.take(feed.subscribe(topics(&["game:a"]), t));
        // The changes it missed are gone; the state now is what counts.
        feed.resync(vec![account("a", Some(game(50)), None)]);
        let sent = ui.take(feed.flush(t + Duration::from_secs(1)));
        assert_eq!(sent, [r#"game:a {"game":{"x":50}}"#]);
    }

    #[test]
    fn a_merge_patch_makes_the_old_value_the_new() {
        let old = serde_json::json!({"a": 1, "b": {"c": 2, "d": [1, 2]}, "e": "x"});
        let new = serde_json::json!({"a": 1, "b": {"c": 3, "d": [1, 2]}, "f": {"g": true}});
        let patch = diff(&old, &new).unwrap();
        let expected = serde_json::json!({"b": {"c": 3}, "e": null, "f": {"g": true}});
        assert_eq!(patch, expected);
        let mut applied = old.clone();
        merge(&mut applied, &patch);
        assert_eq!(applied, new);
        assert_eq!(diff(&new, &new), None);
    }

    /// A `null` in a topic's value would read as "remove" once patched: `None` is left out.
    #[test]
    fn the_topics_carry_no_nulls() {
        use ts_rs::{Config, TS, TypeVisitor};
        struct Nullable {
            cfg: Config,
            seen: std::collections::HashSet<String>,
            found: Vec<String>,
        }
        impl TypeVisitor for Nullable {
            fn visit<T: TS + 'static + ?Sized>(&mut self) {
                if T::output_path().is_none() || !self.seen.insert(T::ident(&self.cfg)) {
                    return;
                }
                if T::decl(&self.cfg).contains("| null") {
                    self.found.push(T::ident(&self.cfg));
                }
                T::visit_dependencies(self);
            }
        }
        let mut v = Nullable {
            cfg: Config::default(),
            seen: Default::default(),
            found: Vec::new(),
        };
        v.visit::<FleetView>();
        v.visit::<LiveView>();
        v.visit::<DetailsView>();
        assert!(v.found.is_empty(), "nullable: {:?}", v.found);
        assert!(v.seen.contains("GameView") && v.seen.contains("FocusView"));
    }

    #[derive(Default, Debug)]
    struct Rate {
        messages: usize,
        bytes: usize,
    }

    impl Rate {
        fn add(&mut self, messages: &[ServerMsg]) {
            for m in messages {
                self.messages += 1;
                self.bytes += serde_json::to_string(m).unwrap().len();
            }
        }

        /// An update as it was sent before: the account with its game (details in it) and stats
        /// in full, nulls and all.
        fn whole(&mut self, update: &AccountUpdate) {
            let mut account = json(&update.view);
            let mut game = json(&update.game);
            if let (Value::Object(game), Some(details)) = (&mut game, &update.details) {
                game.extend(json(details).as_object().unwrap().clone());
            }
            account["game"] = game;
            account["stats"] = json(&update.stats);
            let message = serde_json::json!({ "type": "Fleet", "event": {
                "type": "Upserted", "account": account } });
            self.messages += 1;
            self.bytes += message.to_string().len();
        }

        fn per_second(self, seconds: usize) -> Self {
            Self {
                messages: self.messages / seconds,
                bytes: self.bytes / seconds,
            }
        }
    }

    /// Per second, what a socket gets of `accounts` fake accounts playing for a minute, 4
    /// updates a second each, with the fleet and one account's game open; and what it got
    /// before (every update whole, to every socket).
    fn traffic(accounts: usize) -> (Rate, Rate) {
        let t = Instant::now();
        let ids: Vec<String> = (0..accounts).map(|i| format!("acc{i}")).collect();
        let update = |i: usize, tick: u64| {
            let mut g = game(1000 + (tick as i32) * 10);
            g.y = 1000 + i as i32;
            g.hitpoints = 100_000 - (tick % 7) as i64 * 1000;
            g.online_ms = tick * 250;
            g.quests = (0..12)
                .map(|q| QuestView {
                    id: q,
                    kind: "Mission".into(),
                    name: format!("Quest number {q}"),
                    min_level: 1,
                    status: "available".into(),
                    selected: false,
                    workable: true,
                    conditions: Vec::new(),
                })
                .collect();
            let mut a = account(&ids[i], Some(g), Some(stats(tick / 4)));
            let details = Arc::get_mut(&mut a).unwrap().details.as_mut().unwrap();
            details.recipes = (0..120).map(|r| format!("part-{r:03}")).collect();
            a
        };
        let mut feed = Feed::new((0..accounts).map(|i| update(i, 0)).collect());
        feed.subscribe(vec!["fleet".into(), format!("game:{}", ids[0])], t);
        let (mut now, mut before) = (Rate::default(), Rate::default());
        for tick in 1..=240u64 {
            let at = t + Duration::from_millis(tick * 250);
            for i in 0..accounts {
                let latest = update(i, tick);
                before.whole(&latest);
                now.add(&feed.event(Event::Account(latest), at));
            }
            now.add(&feed.flush(at));
        }
        (before.per_second(60), now.per_second(60))
    }

    #[test]
    fn ten_accounts_send_a_fraction_of_what_they_did() {
        let (before, now) = traffic(10);
        eprintln!("10 accounts, 1 open, per second: before {before:?}, now {now:?}");
        assert_eq!(before.messages, 40);
        // The open account's game (4) and the fleet (1).
        assert!(now.messages <= 5, "{now:?}");
        assert!(now.bytes * 20 < before.bytes, "{before:?} vs {now:?}");
    }

    /// A recording (`ORBITER_REC=<file.rec>`) played back as an account updated 4 times a
    /// second with the fleet and its game open: the bytes before and now, a second and a
    /// message.
    #[test]
    #[ignore = "needs a recording"]
    fn a_recording_watched() {
        use orbiter_protocol::Message;
        let path = std::env::var("ORBITER_REC").expect("ORBITER_REC");
        let bytes = std::fs::read(path).unwrap();
        let frames = crate::replay::frames(&bytes).unwrap();
        let mut world = crate::game::world::World::default();
        let t = Instant::now();
        let mut feed: Option<Feed> = None;
        let mut keys: BTreeMap<String, usize> = BTreeMap::new();
        let mut whole = Rate::default();
        let (mut game, mut fleet) = (Rate::default(), Rate::default());
        let (mut first_game, mut first_fleet) = (0, 0);
        let (mut next, mut updates) = (0, 0);
        for (at, body) in frames {
            while next < at {
                let ms = u64::from(next);
                if let Some(view) = world.view(ms) {
                    let mut latest = account("a", Some(view), Some(stats(ms / 1000)));
                    Arc::get_mut(&mut latest).unwrap().details = Some(world.details(ms));
                    whole.whole(&latest);
                    let at = t + Duration::from_millis(ms);
                    let sent = match &mut feed {
                        Some(feed) => feed.event(Event::Account(latest), at),
                        None => feed
                            .insert(Feed::new(vec![latest]))
                            .subscribe(topics(&["fleet", "game:a"]), at),
                    };
                    for m in sent {
                        let ServerMsg::Topic { topic, full, .. } = &m else {
                            continue;
                        };
                        let size = serde_json::to_string(&m).unwrap().len();
                        match (topic.as_str(), full) {
                            ("game:a", true) => first_game = size,
                            ("fleet", true) => first_fleet = size,
                            ("game:a", false) => {
                                let ServerMsg::Topic { patch, .. } = &m else {
                                    unreachable!()
                                };
                                for (k, v) in patch["game"].as_object().into_iter().flatten() {
                                    *keys.entry(k.clone()).or_default() += v.to_string().len();
                                }
                                game.add(std::slice::from_ref(&m));
                            }
                            _ => fleet.add(std::slice::from_ref(&m)),
                        }
                    }
                    updates += 1;
                }
                next += 250;
            }
            if let Ok(message) = Message::decode(body) {
                world.apply(&message, u64::from(at));
            }
        }
        let seconds = (updates / 4).max(1);
        let per = |r: &Rate| r.bytes / r.messages.max(1);
        eprintln!(
            "{updates} updates in {seconds} s. Before: {} B an update, {} B/s. Now: game \
             {first_game} B first, then {} patches of {} B ({} B/s); fleet {first_fleet} B \
             first, then {} patches of {} B ({} B/s)",
            whole.bytes / updates,
            whole.bytes / seconds,
            game.messages,
            per(&game),
            game.bytes / seconds,
            fleet.messages,
            per(&fleet),
            fleet.bytes / seconds,
        );
        let mut keys: Vec<_> = keys.into_iter().collect();
        keys.sort_by_key(|(_, b)| std::cmp::Reverse(*b));
        for (key, bytes) in keys.iter().take(12) {
            eprintln!("{key:>16}: {} B a patch", bytes / game.messages.max(1));
        }
    }
}
