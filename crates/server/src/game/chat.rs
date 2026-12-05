//! The game's chat, through Orbiter's own chat client.
//!
//! The game server names the chat server in `ChatParamCommand` (`chat_ip`). While the hero is on
//! a map and the game's Display chat setting is on, the client dials it ([`infinicast`], port
//! 7771 unless named), says hello in the space `achat` as a `chatter`, and once welcomed with an
//! endpoint listens on the endpoint's `serverStatus` and `changePredefinedRoom` and asks the game
//! server to vouch for it (`ChatAuthenticateUserRequest` with the endpoint and the language). No
//! password or session goes to the chat server: the game links the two. `serverStatus` then
//! says `loggedIn` (the whispers and room invites are listened to) or `banned`, and
//! `changePredefinedRoom` puts the account in its rooms (global, faction, clan, group), each
//! listened to and kept to its last 100 lines.
//!
//! A line to a room goes at most once a second, at most 140 visible characters (an emoji token
//! counting one), and not the same line three times running; a whisper only the length. A line
//! starting with `/` is one of the bot's commands (`/help` lists them). A failed dial or a lost
//! link is tried again after 3 s, giving up after 5 in a row; Reconnect starts over 1 s later.
//!
//! Pure: [`run`] does the socket, and every state change is here, on the world's [`Chat`].

pub mod infinicast;

use std::collections::{BTreeMap, BTreeSet, VecDeque};
use std::time::Duration;

use orbiter_protocol::{ChatAuthenticateUserRequest, Message};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

use self::infinicast::{Obj, Value, kind};
use super::world::{Ms, World, due, push_capped};

/// The chat space and the role the client joins it as.
const SPACE: &str = "achat";
const ROLE: &str = "chatter";
/// The chat server's port when `chat_ip` names none.
const PORT: u16 = 7771;
const MAX_LENGTH: usize = 140;
const FLOOD_COOLDOWN: Ms = 1000;
/// The same line this many times running is refused.
const MAX_REPEATS: usize = 3;
/// Lines kept per room, and whispers kept.
const MAX_HISTORY: usize = 100;
const MAX_FAILURES: u32 = 5;
const RETRY_DELAY: Ms = 3000;
const RECONNECT_DELAY: Ms = 1000;
/// The user list's request kind, and the other requests'.
const USER_LIST: i32 = 30;
const REQUEST: i32 = 1;
/// The page's tab of whispers.
pub const WHISPERS: &str = "__whispers__";
const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

const HELP: &str = "Commands:\n /w <user> <msg>: send whisper\n /users: list users in current room\n /rooms: list all joined rooms\n /join <type>: switch room (global/faction/clan/group)\n /ignore <user>: ignore a user\n /allow <user>: unignore a user\n /create <name>: create private room\n /createpr <name> <u1> [u2]...: create + invite\n /invite <user>: invite to private room\n /leave: leave current room\n /close: close private room (owner)\n /clear: clear chat history\n /status: connection info\n /help: this message";
const TOO_LONG: &str = "Message too long (max 140 characters).";

/// A line in a room.
#[derive(Debug, Clone, PartialEq)]
pub struct Line {
    pub sender: String,
    pub text: String,
    /// `chatter`, `system`, or a moderator's `mod`, `admin`, `dev`.
    pub role: String,
    pub clan_tag: Option<String>,
    /// When, in ms since the epoch.
    pub at: i64,
}

impl Line {
    pub fn is_system(&self) -> bool {
        self.role == "system"
    }

    pub fn is_mod(&self) -> bool {
        matches!(self.role.as_str(), "mod" | "admin" | "dev")
    }
}

/// A room the server put the account in, or a private one: its name, path and kind (`global`,
/// `faction`, `clan`, `group`, `private_<name>`).
#[derive(Debug, Clone, PartialEq)]
pub struct Room {
    pub name: String,
    pub path: String,
    pub kind: String,
    pub lines: VecDeque<Line>,
}

impl Room {
    /// As the page's tab says it.
    pub fn label(&self) -> String {
        match self.kind.as_str() {
            "global" => "Global".into(),
            "faction" => "Faction".into(),
            "clan" => "Clan".into(),
            "group" => "Group".into(),
            k if k.starts_with("private") => self.name.replace("private_", "PM:"),
            _ => self.name.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Whisper {
    pub user: String,
    pub text: String,
    pub outgoing: bool,
    pub at: i64,
}

/// The link to the chat server.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
pub enum Link {
    #[default]
    Down,
    Dialing,
    Up,
}

/// What a request waits to hear.
#[derive(Debug, Clone, PartialEq)]
enum Pending {
    Send,
    Whisper {
        to: String,
        text: String,
    },
    Create {
        name: String,
    },
    Invite {
        user: String,
        room: String,
    },
    /// One of `/createpr`'s invites.
    Invited {
        user: String,
    },
    Accept {
        room: String,
    },
    Leave {
        path: String,
        name: String,
    },
    Close {
        path: String,
        name: String,
    },
    Users,
}

/// What a listened path is.
#[derive(Debug, Clone, PartialEq)]
enum Handler {
    ServerStatus,
    RoomChange,
    Room,
    Whispers,
    Invites,
}

/// The account's chat: the server, the link, the rooms and whispers, and what goes out next.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Chat {
    /// The game's instance id, which whisper ids are made of.
    pub instance_id: i32,
    /// The language the game is asked to log the chat in with.
    pub language: String,
    /// The epoch ms at the connection's time 0, for lines' times.
    pub wall_zero: i64,
    /// The chat server, as the game named it (`host` or `host:port`).
    pub host: Option<String>,
    pub link: Link,
    /// Logged in: the server said `loggedIn`.
    pub connected: bool,
    endpoint: Option<String>,
    /// The hero's name, which the chat knows the account by.
    pub username: String,
    whisper_id: String,
    pub rooms: Vec<Room>,
    /// The room of each kind, by its path.
    by_kind: BTreeMap<String, String>,
    /// The room a line goes to.
    pub active: Option<String>,
    pub whispers: VecDeque<Whisper>,
    /// Lines heard so far (room lines and whispers in): the UI counts the unread from it.
    pub heard: u32,
    /// Why the chat server banned the account, if it said so.
    pub banned: Option<String>,
    last_send: Option<Ms>,
    repeats: Vec<String>,
    ignored: BTreeSet<String>,
    next_request: i32,
    pending: BTreeMap<i32, Pending>,
    handlers: BTreeMap<String, Handler>,
    failures: u32,
    pub gave_up: bool,
    retry_at: Option<Ms>,
    /// The link is to be dropped (Reconnect, or Display chat turned off).
    dropping: bool,
    /// Frames for the chat server, and messages for the game server.
    out: Vec<Vec<u8>>,
    game: Vec<Message>,
}

/// The language the game is asked for, by the server's name.
pub fn language_for(server: &str) -> &'static str {
    const BY_PREFIX: [(&str, &str); 20] = [
        ("de", "de"),
        ("fr", "fr"),
        ("es", "es"),
        ("mx", "es"),
        ("pl", "pl"),
        ("tr", "tr"),
        ("it", "it"),
        ("cz", "cs"),
        ("sk", "cs"),
        ("ru", "ru"),
        ("br", "pt"),
        ("pt", "pt"),
        ("nl", "nl"),
        ("se", "no"),
        ("no", "no"),
        ("da", "no"),
        ("hu", "hu"),
        ("ro", "ro"),
        ("gr", "el"),
        ("jp", "ja"),
    ];
    let server = server.to_lowercase();
    (BY_PREFIX.iter())
        .find(|(prefix, _)| server.starts_with(prefix))
        .map_or("en", |(_, language)| language)
}

/// A user's id on the chat: the instance and the name, `/` and `*` escaped.
fn whisper_id(instance: i32, user: &str) -> String {
    format!("{instance}_{user}")
        .replace('/', "&#47;")
        .replace('*', "&#42;")
}

/// How long a line reads, an emoji token one character.
pub fn visible_length(text: &str) -> usize {
    let mut n = 0;
    let mut rest = text;
    while let Some(c) = rest.chars().next() {
        let skip = emoji_token(rest).unwrap_or(c.len_utf8());
        rest = &rest[skip..];
        n += 1;
    }
    n
}

/// The length of an emoji token at the start of `s`: `[emoji:emoji_N]`, or
/// `<sprite name=emoji_N>` with the name quoted or not and an optional `/`.
fn emoji_token(s: &str) -> Option<usize> {
    fn digits(s: &str) -> usize {
        s.bytes().take_while(u8::is_ascii_digit).count()
    }
    if let Some(r) = s.strip_prefix("[emoji:emoji_") {
        let d = digits(r);
        return (d > 0 && r[d..].starts_with(']')).then(|| s.len() - r.len() + d + 1);
    }
    let r = s.strip_prefix("<sprite")?;
    let spaces = r.len() - r.trim_start().len();
    let r = r.trim_start().strip_prefix("name=")?;
    if spaces == 0 {
        return None;
    }
    let (quote, r) = match r.chars().next()? {
        q @ ('"' | '\'') => (Some(q), &r[1..]),
        _ => (None, r),
    };
    let r = r.strip_prefix("emoji_")?;
    let d = digits(r);
    if d == 0 {
        return None;
    }
    let mut r = &r[d..];
    if let Some(q) = quote {
        r = r.strip_prefix(q)?;
    }
    r = r.trim_start();
    r = r.strip_prefix('/').unwrap_or(r);
    let r = r.strip_prefix('>')?;
    Some(s.len() - r.len())
}

/// A system line's words: a mute with its end, or a key with its
/// `|`-separated parameters spelled out.
pub fn system_text(text: &str, mute_until: i64) -> String {
    if text.is_empty() {
        return String::new();
    }
    if text.starts_with("achat_ban_user") {
        return match chrono::DateTime::from_timestamp_millis(mute_until).filter(|_| mute_until > 0)
        {
            Some(t) => format!(
                "You have been muted until {}",
                t.with_timezone(&chrono::Local).format("%Y-%m-%d %H:%M")
            ),
            None => "You have been muted.".into(),
        };
    }
    if !text.contains('|') {
        return text.into();
    }
    let parts: Vec<&str> = text.split('|').collect();
    let mut out = parts[0].replace(['_', '.'], " ");
    let mut i = 1;
    while i + 1 < parts.len() {
        out.push_str(if i == 1 { ": " } else { ", " });
        out.push_str(&parts[i].replace('%', ""));
        out.push('=');
        out.push_str(parts[i + 1]);
        i += 2;
    }
    out
}

/// A refusal in words.
fn describe((reason, error): &(String, String)) -> String {
    if error.contains("user no longer logged in") || error.contains("no playerId found") {
        return "That user is not online.".into();
    }
    if error.contains("Not creator of this channel") {
        return "Only the room's creator can do that.".into();
    }
    match reason.as_str() {
        "SendLimitReached" => "You are sending messages too fast.".into(),
        "RightsCheck" => "You are not allowed to do that here.".into(),
        "TimedOut" => "The chat server did not answer.".into(),
        _ if !error.is_empty() => error.clone(),
        _ => "chat error".into(),
    }
}

/// A request's answer: none when it went through, else why not.
fn outcome(answer: &Obj) -> Option<String> {
    if let Some(error) = infinicast::error_of(answer) {
        return Some(describe(&error));
    }
    let data = answer.obj("data");
    if data.and_then(|d| d.bool("success")) == Some(true) {
        return None;
    }
    Some(match data.and_then(|d| d.int("errorCode")) {
        Some(3) => "a room with that name already exists".into(),
        Some(4) => "too many rooms".into(),
        Some(5) => "no such room".into(),
        Some(n) => format!("error {n}"),
        None => "refused".into(),
    })
}

/// A user's words in a room, as `endpointObject.data` names them.
fn who(endpoint: Option<&Obj>) -> Option<&Obj> {
    endpoint?.obj("data")
}

impl Chat {
    pub fn new(instance_id: i32, language: &str, wall_zero: i64) -> Self {
        Self {
            instance_id,
            language: language.into(),
            wall_zero,
            ..Self::default()
        }
    }

    fn wall(&self, now: Ms) -> i64 {
        self.wall_zero + now as i64
    }

    pub fn room(&self, path: &str) -> Option<&Room> {
        self.rooms.iter().find(|r| r.path == path)
    }

    fn room_mut(&mut self, path: &str) -> Option<&mut Room> {
        self.rooms.iter_mut().find(|r| r.path == path)
    }

    fn is_ignored(&self, user: &str) -> bool {
        self.ignored.contains(&user.to_lowercase())
    }

    /// What the game server says of the chat: the host in `ChatParamCommand`.
    pub fn apply(&mut self, message: &Message, now: Ms) {
        let Message::ChatParamCommand(c) = message else {
            return;
        };
        let Some(host) = (c.moduleList.iter().flatten())
            .find(|m| m.param0 == "chat_ip")
            .map(|m| m.param1.trim().to_owned())
            .filter(|h| !h.is_empty())
        else {
            return;
        };
        if self.host.as_deref() == Some(host.as_str()) {
            return;
        }
        (self.failures, self.gave_up) = (0, false);
        tracing::info!("chat: the server named chat host {host}");
        self.host = Some(host);
        if self.link != Link::Down {
            self.reconnect(now);
        }
    }

    /// The address to dial now, if the chat should be up and isn't (`tick`): the hero on a
    /// map, Display chat on, a host named, not given up, and any retry due.
    pub fn dial(&mut self, hero: Option<&str>, display: bool, now: Ms) -> Option<String> {
        if let Some(name) = hero.filter(|n| !n.is_empty()) {
            name.clone_into(&mut self.username);
        }
        if self.link != Link::Down
            || !display
            || hero.is_none()
            || self.username.is_empty()
            || self.gave_up
            || self.retry_at.is_some_and(|at| now < at)
        {
            return None;
        }
        let host = self.host.clone()?;
        self.retry_at = None;
        self.link = Link::Dialing;
        let address = match host.rsplit_once(':') {
            Some((_, port)) if port.parse::<u16>().is_ok() => host,
            _ => format!("{host}:{PORT}"),
        };
        tracing::info!("chat: connecting to {address} (space={SPACE}, role={ROLE})");
        Some(address)
    }

    /// The link is open: the hello to send.
    pub fn opened(&mut self) -> Vec<u8> {
        self.link = Link::Up;
        self.next_request = 1;
        self.pending.clear();
        self.handlers.clear();
        infinicast::frame(&infinicast::hello(SPACE, ROLE))
    }

    /// Dialing failed, or the link was lost: tried again in 3 s, until the fifth in a row.
    pub fn failed(&mut self, why: &str, now: Ms) {
        self.link = Link::Down;
        self.failures += 1;
        if self.failures >= MAX_FAILURES {
            self.gave_up = true;
            self.retry_at = None;
            tracing::warn!("chat: {why} - giving up after {} attempts", self.failures);
        } else {
            self.retry_at = Some(now + RETRY_DELAY);
            tracing::warn!("chat: {why} - retry {}/{}", self.failures, MAX_FAILURES - 1);
        }
    }

    /// The link is gone. Unless it was dropped on purpose, the game is told the endpoint is
    /// gone and it's tried again.
    pub fn closed(&mut self, now: Ms) {
        self.link = Link::Down;
        self.connected = false;
        self.endpoint = None;
        self.pending.clear();
        self.handlers.clear();
        if std::mem::take(&mut self.dropping) {
            tracing::info!("chat: disconnected");
            return;
        }
        self.authenticate("");
        self.failed("Link closed", now);
    }

    /// Whether to drop the link now: Reconnect asked for it, or Display chat is off.
    pub fn should_drop(&mut self, display: bool) -> bool {
        if !display && self.link != Link::Down {
            self.dropping = true;
        }
        self.dropping
    }

    /// Drops the link and dials again 1 s later, the failures forgotten (`reconnect`).
    pub fn reconnect(&mut self, now: Ms) {
        if self.link != Link::Down {
            self.dropping = true;
        }
        self.connected = false;
        self.active = None;
        (self.failures, self.gave_up) = (0, false);
        self.retry_at = Some(now + RECONNECT_DELAY);
    }

    /// What goes out: frames for the chat server, messages for the game server.
    pub fn take_out(&mut self) -> (Vec<Vec<u8>>, Vec<Message>) {
        (
            std::mem::take(&mut self.out),
            std::mem::take(&mut self.game),
        )
    }

    fn authenticate(&mut self, endpoint: &str) {
        self.game.push(Message::ChatAuthenticateUserRequest(
            ChatAuthenticateUserRequest {
                endpointId: endpoint.into(),
                language: self.language.clone(),
            },
        ));
    }

    fn request_id(&mut self) -> i32 {
        let id = self.next_request.max(1);
        self.next_request = id + 1;
        id
    }

    fn listen(&mut self, path: String, handler: Handler, terminating: bool) {
        let id = self.request_id();
        self.out.push(infinicast::frame(&infinicast::listen(
            &path,
            id,
            terminating,
        )));
        self.handlers.insert(path, handler);
    }

    fn message(&mut self, path: &str, data: Obj, pending: Pending) {
        let id = self.request_id();
        self.out
            .push(infinicast::frame(&infinicast::message(path, data, id)));
        self.pending.insert(id, pending);
    }

    fn request(&mut self, path: &str, data: Obj, t: i32, pending: Pending) {
        let id = self.request_id();
        self.out
            .push(infinicast::frame(&infinicast::request(path, data, id, t)));
        self.pending.insert(id, pending);
    }

    /// A line from the client into the active room; none without a room.
    fn system(&mut self, text: impl Into<String>, now: Ms) {
        let at = self.wall(now);
        let Some(path) = self.active.clone() else {
            return;
        };
        if let Some(room) = self.room_mut(&path) {
            push(
                &mut room.lines,
                Line {
                    sender: "System".into(),
                    text: text.into(),
                    role: "system".into(),
                    clan_tag: None,
                    at,
                },
            );
        }
    }

    /// A message from the chat server.
    pub fn receive(&mut self, m: &Obj, now: Ms) {
        let path = m.str("path").unwrap_or("");
        let request = m.int("requestId").unwrap_or(0);
        let t = m.int("t").unwrap_or(-1);
        let endpoint = m.obj("endpointObject");
        if self.endpoint.is_none() && (t == kind::INIT || (endpoint.is_some() && path.is_empty())) {
            let id = endpoint.and_then(|e| e.str("endpoint")).unwrap_or("");
            self.welcomed(id);
            return;
        }
        if t == kind::LISTEN_TERMINATE {
            let paths: Vec<String> = (m.obj("data").map_or(&[][..], |d| d.list("paths")).iter())
                .filter_map(|p| match p {
                    Value::Str(s) => Some(s.clone()),
                    _ => None,
                })
                .collect();
            for p in paths {
                self.handlers.remove(&p);
                self.room_closed(&p, now);
            }
            return;
        }
        if t == kind::RESPONSE || (request != 0 && path.is_empty()) {
            if let Some(p) = self.pending.remove(&request) {
                self.answered(p, m, now);
            }
            if t == kind::RESPONSE {
                return;
            }
        }
        if t != kind::MESSAGE && t != -1 {
            return;
        }
        let (Some(handler), Some(data)) = (self.handlers.get(path).cloned(), m.obj("data")) else {
            return;
        };
        match handler {
            Handler::ServerStatus => self.server_status(data, now),
            Handler::RoomChange => self.room_change(data),
            Handler::Room => self.room_line(path, data, endpoint, now),
            Handler::Whispers => self.whisper_in(data, endpoint, now),
            Handler::Invites => self.invited(data, now),
        }
    }

    /// Welcomed with an endpoint: its status and room changes listened to, and the game asked
    /// to vouch for it.
    fn welcomed(&mut self, endpoint: &str) {
        self.endpoint = Some(endpoint.into());
        let base = format!("/~endpoints/{endpoint}/");
        self.listen(format!("{base}serverStatus/"), Handler::ServerStatus, false);
        self.listen(
            format!("{base}changePredefinedRoom/"),
            Handler::RoomChange,
            false,
        );
        tracing::info!("chat: endpoint ready, sending auth to the game server");
        self.authenticate(endpoint);
    }

    fn server_status(&mut self, data: &Obj, now: Ms) {
        match data.str("type").unwrap_or("") {
            "loggedIn" => {
                if self.connected {
                    return;
                }
                self.connected = true;
                self.banned = None;
                (self.failures, self.gave_up) = (0, false);
                tracing::info!("chat: authenticated, chat active");
                self.listen_whispers();
            }
            "banned" => {
                let reason = data.str("reason").unwrap_or("unknown");
                let remaining = data.int("remaining").unwrap_or(0);
                let mut text = format!("Chat banned: {reason}");
                if remaining > 0 {
                    let (h, m) = (remaining / 60, remaining % 60);
                    let h = if h > 0 {
                        format!("{h}h ")
                    } else {
                        String::new()
                    };
                    text = format!("{text} (expires in {h}{m}m)");
                }
                tracing::info!("chat: {text}");
                self.system(text.clone(), now);
                self.banned = Some(text);
                self.authenticate("");
            }
            _ => {}
        }
    }

    fn listen_whispers(&mut self) {
        if self.username.is_empty() {
            tracing::info!("chat: whisper subscription skipped, username not available yet");
            return;
        }
        self.whisper_id = whisper_id(self.instance_id, &self.username);
        let id = self.whisper_id.clone();
        self.listen(format!("/whisper/{id}/"), Handler::Whispers, true);
        self.listen(format!("/userRoomInvite/{id}/"), Handler::Invites, true);
    }

    /// The server put the account in a room; another room of the same
    /// kind gives way to it.
    fn room_change(&mut self, data: &Obj) {
        let name = data.str("newRoomName").unwrap_or("").to_owned();
        if name.is_empty() {
            return;
        }
        let class = data.str("roomClass").unwrap_or("");
        let path = format!("/room/{class}/{name}/");
        let kind = if class == "usr" {
            format!("private_{}", name.replace("private_", ""))
        } else {
            match data.str("roomType").unwrap_or("") {
                "" => class.to_owned(),
                t => t.to_owned(),
            }
        };
        if self.by_kind.get(&kind) == Some(&path) && self.handlers.contains_key(&path) {
            return;
        }
        if let Some(old) = self.by_kind.insert(kind.clone(), path.clone())
            && old != path
        {
            self.handlers.remove(&old);
            self.rooms.retain(|r| r.path != old);
            if self.active.as_deref() == Some(old.as_str()) {
                self.active = None;
            }
        }
        if self.room(&path).is_none() {
            self.rooms.push(Room {
                name,
                path: path.clone(),
                kind: kind.clone(),
                lines: VecDeque::new(),
            });
        }
        if self.active.is_none() {
            self.active = Some(path.clone());
        }
        tracing::info!("chat: joined room [{kind}] {path}");
        self.listen(path, Handler::Room, true);
    }

    fn room_line(&mut self, path: &str, data: &Obj, endpoint: Option<&Obj>, now: Ms) {
        let user = who(endpoint);
        let role = user.and_then(|u| u.str("role")).unwrap_or(ROLE);
        let mut text = data.str("msg").unwrap_or("").to_owned();
        if role == "system" {
            text = system_text(&text, data.long("muteUntil").unwrap_or(0));
        }
        let sent = data.long("sentAt").unwrap_or(0);
        let line = Line {
            sender: user
                .and_then(|u| u.str("userId"))
                .unwrap_or("unknown")
                .into(),
            text,
            role: role.into(),
            clan_tag: user.and_then(|u| u.str("clanTag")).map(str::to_owned),
            at: if sent > 0 { sent } else { self.wall(now) },
        };
        if !line.is_mod() && !line.is_system() && self.is_ignored(&line.sender) {
            return;
        }
        if let Some(room) = self.room_mut(path) {
            push(&mut room.lines, line);
            self.heard = self.heard.wrapping_add(1);
        }
    }

    fn whisper_in(&mut self, data: &Obj, endpoint: Option<&Obj>, now: Ms) {
        let from = (who(endpoint).and_then(|u| u.str("userId")))
            .unwrap_or("unknown")
            .to_owned();
        if self.is_ignored(&from) {
            return;
        }
        let sent = data.long("sentAt").unwrap_or(0);
        tracing::info!("chat: whisper from {from}");
        self.heard = self.heard.wrapping_add(1);
        self.whisper(Whisper {
            user: from,
            text: data.str("msg").unwrap_or("").into(),
            outgoing: false,
            at: if sent > 0 { sent } else { self.wall(now) },
        });
    }

    fn whisper(&mut self, w: Whisper) {
        push_capped(&mut self.whispers, w, MAX_HISTORY);
    }

    /// Invited to a private room: joined, unless from someone ignored or already in it.
    fn invited(&mut self, data: &Obj, now: Ms) {
        let room = data.str("roomName").unwrap_or("").to_owned();
        let from = (data.obj("invitingUserData").and_then(|u| u.str("userId")))
            .unwrap_or("")
            .to_owned();
        if room.is_empty() || self.is_ignored(&from) {
            return;
        }
        tracing::info!("chat: room invite: {room} from {from}");
        let shown = room.replace("private_", "");
        self.system(format!("{from} invited you to {shown} - joining."), now);
        if self.room(&format!("/room/usr/{room}/")).is_none() {
            self.accept_invite(&room);
        }
    }

    fn accept_invite(&mut self, room: &str) {
        let data = Obj::new().with("roomName", room);
        let pending = Pending::Accept { room: room.into() };
        self.request("/roomSvc/usr/acceptInvite/", data, REQUEST, pending);
    }

    /// The server stopped a room.
    fn room_closed(&mut self, path: &str, now: Ms) {
        let Some(at) = self.rooms.iter().position(|r| r.path == path) else {
            return;
        };
        let name = self.rooms[at].name.replace("private_", "");
        self.drop_room(path);
        tracing::info!("chat: server closed room {path}");
        self.system(format!("Room {name} was closed."), now);
    }

    /// Takes the active room out after a leave or a close, the next one taking its place.
    fn drop_room(&mut self, path: &str) {
        self.rooms.retain(|r| r.path != path);
        self.by_kind.retain(|_, p| p != path);
        if self.active.as_deref() == Some(path) {
            self.active = self.rooms.first().map(|r| r.path.clone());
        }
    }

    fn answered(&mut self, pending: Pending, answer: &Obj, now: Ms) {
        match pending {
            Pending::Send => {
                if let Some(error) = infinicast::error_of(answer) {
                    tracing::warn!("chat: send error: {}", error.1);
                    self.system(describe(&error), now);
                }
            }
            Pending::Whisper { to, text } => match infinicast::error_of(answer) {
                None => {
                    let at = self.wall(now);
                    self.whisper(Whisper {
                        user: to,
                        text,
                        outgoing: true,
                        at,
                    });
                }
                Some(error) => {
                    tracing::warn!("chat: whisper to {to} failed: {}", error.1);
                    self.system(format!("{to} does not exist or is not online."), now);
                }
            },
            Pending::Create { name } => match outcome(answer) {
                Some(why) => self.system(format!("Failed to create room: {why}"), now),
                None => {
                    let path = format!("/room/usr/{name}/");
                    let kind = format!("private_{}", name.replace("private_", ""));
                    if self.room(&path).is_none() {
                        self.rooms.push(Room {
                            name: name.clone(),
                            path: path.clone(),
                            kind: kind.clone(),
                            lines: VecDeque::new(),
                        });
                    }
                    self.by_kind.insert(kind, path.clone());
                    self.active = Some(path.clone());
                    self.listen(path, Handler::Room, true);
                    self.system(format!("Room '{name}' created"), now);
                }
            },
            Pending::Invite { user, room } => match outcome(answer) {
                Some(why) => self.system(format!("Invite failed: {why}"), now),
                None => self.system(format!("Invited {user} to {room}"), now),
            },
            Pending::Invited { user } => match outcome(answer) {
                Some(why) => self.system(format!("Invite {user} failed: {why}"), now),
                None => self.system(format!("Invited {user}"), now),
            },
            Pending::Accept { room } => match outcome(answer) {
                Some(why) => self.system(format!("Could not join {room}: {why}"), now),
                None => {
                    let path = format!("/room/usr/{room}/");
                    if self.room(&path).is_some() {
                        self.active = Some(path);
                    }
                    tracing::info!("chat: accepted invite to {room}");
                }
            },
            Pending::Leave { path, name } => match outcome(answer) {
                Some(why) => self.system(format!("Leave failed: {why}"), now),
                None => {
                    self.drop_room(&path);
                    self.system(format!("Left room: {name}"), now);
                }
            },
            Pending::Close { path, name } => match outcome(answer) {
                Some(why) => self.system(format!("Close failed: {why}"), now),
                None => {
                    self.drop_room(&path);
                    self.system(format!("Closed room: {name}"), now);
                }
            },
            Pending::Users => self.user_list(answer, now),
        }
    }

    fn user_list(&mut self, answer: &Obj, now: Ms) {
        let Some(data) = answer.obj("data") else {
            return self.system("User list empty.", now);
        };
        let Some(Value::List(list)) = data.get("list") else {
            return self.system("User list format unrecognized.", now);
        };
        if list.is_empty() {
            return self.system("No users in room.", now);
        }
        let mut text = format!("Users in room ({}):\n", list.len());
        for user in list {
            let Value::Object(user) = user else {
                continue;
            };
            let user = user.obj("data").unwrap_or(user);
            text.push_str(" • ");
            if let Some(tag) = user.str("clanTag").filter(|t| !t.is_empty()) {
                text.push_str(&format!("[{tag}] "));
            }
            text.push_str(user.str("userId").unwrap_or("?"));
            text.push('\n');
        }
        self.system(text.trim_end(), now);
    }

    /// The page's Send: a line typed in a room's tab (or the whispers'), that room made the
    /// active one first. `Err` when the client refused it.
    pub fn send(&mut self, room: &str, text: &str, now: Ms) -> Result<(), String> {
        if self.room(room).is_some() {
            self.active = Some(room.into());
        }
        if self.send_line(text, now) {
            Ok(())
        } else {
            Err("refused by the chat client (no room yet, more than one a second, the same line three times, or over 140 characters)".into())
        }
    }

    fn send_line(&mut self, text: &str, now: Ms) -> bool {
        if text.trim().is_empty() {
            return false;
        }
        if text.starts_with('/') {
            self.command(text, now);
            return true;
        }
        let Some(path) = self.active.clone() else {
            tracing::warn!("chat: no active room");
            return false;
        };
        self.send_to_room(&path, text, now)
    }

    /// A line to a room: at most once a second, 140 characters, and not
    /// the same three times running.
    fn send_to_room(&mut self, path: &str, text: &str, now: Ms) -> bool {
        if !self.connected || self.link != Link::Up || text.trim().is_empty() {
            return false;
        }
        if visible_length(text) > MAX_LENGTH {
            self.system(TOO_LONG, now);
            return false;
        }
        if !due(self.last_send, FLOOD_COOLDOWN, now) {
            return false;
        }
        if self.is_spam(text) {
            self.system("Stop repeating yourself.", now);
            return false;
        }
        self.last_send = Some(now);
        self.message(path, Obj::new().with("msg", text), Pending::Send);
        true
    }

    /// The same line a third time running.
    fn is_spam(&mut self, text: &str) -> bool {
        if self.repeats.len() >= MAX_REPEATS - 1 {
            if self.repeats.iter().all(|r| r == text) {
                return true;
            }
            self.repeats.clear();
        }
        self.repeats.push(text.into());
        false
    }

    /// A whisper: 140 characters, never to oneself.
    fn send_whisper(&mut self, to: &str, text: &str, now: Ms) -> bool {
        if !self.connected || self.link != Link::Up || text.trim().is_empty() || to.is_empty() {
            return false;
        }
        if to.eq_ignore_ascii_case(&self.username) {
            return false;
        }
        if visible_length(text) > MAX_LENGTH {
            self.system(TOO_LONG, now);
            return false;
        }
        let path = format!("/whisper/{}/", whisper_id(self.instance_id, to));
        let pending = Pending::Whisper {
            to: to.into(),
            text: text.into(),
        };
        self.message(&path, Obj::new().with("msg", text), pending);
        true
    }

    fn active_room(&self) -> Option<&Room> {
        self.room(self.active.as_deref()?)
    }

    /// One of the client's commands.
    fn command(&mut self, line: &str, now: Ms) {
        let lower = line.to_lowercase();
        let arg = |n: usize| line.get(n..).unwrap_or("").trim().to_owned();
        let up = self.link == Link::Up;
        if lower.starts_with("/w ") || lower.starts_with("/whisper ") {
            let rest = line.split_once(char::is_whitespace).map_or("", |(_, r)| r);
            match rest.trim_start().split_once(char::is_whitespace) {
                Some((to, text)) if !text.trim().is_empty() => {
                    let text = text.trim_start();
                    if self.send_whisper(to, text, now) {
                        self.system(format!("Whisper → {to}: {text}"), now);
                    }
                }
                _ => self.system("Usage: /w <username> <message>", now),
            }
        } else if lower.starts_with("/users") {
            match self.active.clone() {
                None => self.system("No active room.", now),
                Some(_) if !up => self.system("Not connected.", now),
                Some(path) => {
                    self.system("Requesting user list...", now);
                    let data = Obj::new().with("role", ROLE);
                    self.request(&path, data, USER_LIST, Pending::Users);
                }
            }
        } else if lower.starts_with("/rooms") {
            let mut text = String::from("Rooms:\n");
            for r in &self.rooms {
                let mark = if self.active.as_deref() == Some(r.path.as_str()) {
                    " ← active"
                } else {
                    ""
                };
                text.push_str(&format!(" [{}] {}{mark}\n", r.kind, r.name));
            }
            self.system(text.trim_end(), now);
        } else if lower.starts_with("/join ") {
            let want = arg(6).to_lowercase();
            let found = self.by_kind.get(&want).cloned().or_else(|| {
                (self.by_kind.iter())
                    .find(|(k, _)| {
                        k.eq_ignore_ascii_case(&want)
                            || k.eq_ignore_ascii_case(&format!("private_{want}"))
                    })
                    .map(|(_, p)| p.clone())
            });
            match found {
                Some(path) => {
                    let name = self.room(&path).map_or(path.clone(), |r| r.name.clone());
                    self.active = Some(path);
                    self.system(format!("Switched to room: {name}"), now);
                }
                None => {
                    let kinds: Vec<&str> = self.by_kind.keys().map(String::as_str).collect();
                    self.system(
                        format!(
                            "No room matching '{want}'. Available: [{}]",
                            kinds.join(", ")
                        ),
                        now,
                    );
                }
            }
        } else if lower.starts_with("/ignore ") {
            let user = arg(8);
            self.ignored.insert(user.to_lowercase());
            self.system(format!("Now ignoring: {user}"), now);
        } else if lower.starts_with("/allow ") || lower.starts_with("/unignore ") {
            let user = if lower.starts_with("/allow ") {
                arg(7)
            } else {
                arg(10)
            };
            self.ignored.remove(&user.to_lowercase());
            self.system(format!("No longer ignoring: {user}"), now);
        } else if lower.starts_with("/create ") {
            if up {
                self.create_room(&format!("private_{}", arg(8)));
            }
        } else if lower.starts_with("/createpr ") {
            let parts: Vec<&str> = line.split_whitespace().collect();
            if parts.len() < 3 || !up {
                if parts.len() < 3 {
                    self.system("Usage: /createpr <roomname> <user1> [user2] ...", now);
                }
                return;
            }
            let room = format!("private_{}", parts[1]);
            self.create_room(&room);
            for user in &parts[2..] {
                let data = Obj::new()
                    .with("roomName", room.as_str())
                    .with("whisperId", whisper_id(self.instance_id, user));
                let pending = Pending::Invited {
                    user: (*user).into(),
                };
                self.request("/roomSvc/usr/inviteUser/", data, REQUEST, pending);
            }
        } else if lower.starts_with("/close") {
            self.close_room(now);
        } else if lower.starts_with("/invite ") {
            self.invite(&arg(8), now);
        } else if lower.starts_with("/leave") {
            self.leave_room(now);
        } else if lower.starts_with("/status") {
            let text = format!(
                "Connected: {}\nUsername: {}\nWhisperId: {}\nActive room: {}\nRooms: {}",
                self.connected,
                self.username,
                self.whisper_id,
                self.active.as_deref().unwrap_or("null"),
                self.rooms.len()
            );
            self.system(text, now);
        } else if lower.starts_with("/help") {
            self.system(HELP, now);
        } else if lower.starts_with("/clear") {
            if let Some(path) = self.active.clone() {
                if let Some(room) = self.room_mut(&path) {
                    room.lines.clear();
                }
                self.system("Chat cleared.", now);
            }
        } else {
            self.system("Unknown command. Type /help for available commands.", now);
        }
    }

    fn create_room(&mut self, name: &str) {
        let data = Obj::new().with("roomName", name);
        let pending = Pending::Create { name: name.into() };
        self.request("/roomSvc/usr/createRoom/", data, REQUEST, pending);
    }

    fn invite(&mut self, user: &str, now: Ms) {
        if self.link != Link::Up {
            return;
        }
        let Some(room) = self.active_room() else {
            return;
        };
        if !room.kind.starts_with("private") {
            return self.system("You can only invite to private rooms.", now);
        }
        let name = room.name.clone();
        let data = Obj::new()
            .with("roomName", name.as_str())
            .with("whisperId", whisper_id(self.instance_id, user));
        let pending = Pending::Invite {
            user: user.into(),
            room: name,
        };
        self.request("/roomSvc/usr/inviteUser/", data, REQUEST, pending);
    }

    fn leave_room(&mut self, now: Ms) {
        if self.link != Link::Up {
            return;
        }
        let Some(room) = self.active_room() else {
            return;
        };
        if !room.kind.starts_with("private_") && room.kind != "group" {
            return self.system(
                "Can only leave private/group rooms. System rooms are auto-assigned.",
                now,
            );
        }
        let (path, name) = (room.path.clone(), room.name.clone());
        let data = Obj::new()
            .with("roomName", name.as_str())
            .with("whisperId", whisper_id(self.instance_id, &self.username));
        self.request(
            "/roomSvc/usr/removeUser/",
            data,
            REQUEST,
            Pending::Leave { path, name },
        );
    }

    fn close_room(&mut self, now: Ms) {
        if self.link != Link::Up {
            return;
        }
        let Some(room) = self.active_room() else {
            return;
        };
        if !room.kind.starts_with("private") {
            return self.system("Can only close private rooms you own.", now);
        }
        let (path, name) = (room.path.clone(), room.name.clone());
        let data = Obj::new().with("roomName", name.as_str());
        self.request(
            "/roomSvc/usr/close/",
            data,
            REQUEST,
            Pending::Close { path, name },
        );
    }
}

fn push(lines: &mut VecDeque<Line>, line: Line) {
    push_capped(lines, line, MAX_HISTORY);
}

/// What the chat client needs of its game connection: the world, and the way to the game
/// server.
pub trait GameLink {
    /// Runs `f` on the world at the connection's time.
    fn with_world<R>(&self, f: impl FnOnce(&mut World, Ms) -> R) -> R;
    fn send_game(&self, message: Message);
}

/// Hands what the chat has to send to the game, and its frames to the caller.
fn flush(link: &impl GameLink) -> Vec<Vec<u8>> {
    let (frames, game) = link.with_world(|w, _| w.chat.take_out());
    for message in game {
        link.send_game(message);
    }
    frames
}

/// The chat client beside a game connection, for as long as it lasts: dials when the world
/// says so, and feeds the chat what the chat server says.
pub async fn run(link: &impl GameLink, proxy: Option<&crate::proxy::Proxy>) {
    let mut look = tokio::time::interval(Duration::from_millis(250));
    look.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        look.tick().await;
        let address = link.with_world(|w, now| {
            let display = w.seen.settings.display.displayChat;
            let hero = w.hero.as_ref().map(|h| h.name.clone());
            w.chat.dial(hero.as_deref(), display, now)
        });
        flush(link);
        let Some(address) = address else {
            continue;
        };
        match tokio::time::timeout(CONNECT_TIMEOUT, open(proxy, &address)).await {
            Ok(Ok(stream)) => {
                if let Err(e) = session(link, stream).await {
                    tracing::info!("chat: read error: {e}");
                }
                link.with_world(|w, now| w.chat.closed(now));
            }
            Ok(Err(e)) => {
                link.with_world(|w, now| w.chat.failed(&format!("Connection failed: {e}"), now));
            }
            Err(_) => {
                link.with_world(|w, now| w.chat.failed("Connection failed: timed out", now));
            }
        }
        flush(link);
    }
}

/// The socket, greeted.
async fn open(
    proxy: Option<&crate::proxy::Proxy>,
    address: &str,
) -> std::io::Result<tokio::net::TcpStream> {
    let mut stream = crate::proxy::connect(proxy, address).await?;
    stream.set_nodelay(true)?;
    stream.write_all(&infinicast::HELLO).await?;
    let greeting = stream.read_u8().await?;
    if greeting != infinicast::GREETING {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("Unexpected greeting: 0x{greeting:x}"),
        ));
    }
    let skip = stream.read_i32().await?;
    if skip < 0 || skip as usize > infinicast::MAX_FRAME {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("greeting of {skip} bytes"),
        ));
    }
    let mut sink = vec![0; skip as usize];
    stream.read_exact(&mut sink).await?;
    Ok(stream)
}

/// A frame: its type and body, with the reader back, so one read can outlive a `select!` round
/// (a dropped half-read frame would lose its bytes).
async fn next_frame<R: AsyncReadExt + Unpin>(mut reader: R) -> (R, std::io::Result<(u8, Vec<u8>)>) {
    let frame = read_frame(&mut reader).await;
    (reader, frame)
}

/// A frame: its type and body.
async fn read_frame(reader: &mut (impl AsyncReadExt + Unpin)) -> std::io::Result<(u8, Vec<u8>)> {
    let kind = reader.read_u8().await?;
    let length = reader.read_i32().await?;
    if length < 0 || length as usize > infinicast::MAX_FRAME {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            format!("frame of {length} bytes"),
        ));
    }
    let mut body = vec![0; length as usize];
    reader.read_exact(&mut body).await?;
    Ok((kind, body))
}

/// The open link, until it drops or is dropped.
async fn session(link: &impl GameLink, stream: tokio::net::TcpStream) -> std::io::Result<()> {
    let (reader, mut writer) = stream.into_split();
    let mut read = Box::pin(next_frame(tokio::io::BufReader::new(reader)));
    let hello = link.with_world(|w, _| w.chat.opened());
    writer.write_all(&hello).await?;
    let mut look = tokio::time::interval(Duration::from_millis(100));
    loop {
        tokio::select! {
            (reader, frame) = &mut read => {
                read.set(next_frame(reader));
                let (kind, body) = frame?;
                match kind {
                    infinicast::MESSAGE => match Obj::decode(&body) {
                        Ok(m) => link.with_world(|w, now| w.chat.receive(&m, now)),
                        Err(e) => tracing::warn!("chat: error processing message: {e}"),
                    },
                    infinicast::PING => {
                        if let Some(pong) = infinicast::pong(&body) {
                            writer.write_all(&pong).await?;
                        }
                    }
                    k if infinicast::QUIET.contains(&k) => {}
                    k => tracing::warn!("chat: skipped unknown frame type 0x{k:x} ({} bytes)", body.len()),
                }
            }
            _ = look.tick() => {
                let drop = link.with_world(|w, _| {
                    let display = w.seen.settings.display.displayChat;
                    w.chat.should_drop(display)
                });
                if drop {
                    return Ok(());
                }
            }
        }
        for frame in flush(link) {
            writer.write_all(&frame).await?;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn up() -> Chat {
        let mut c = Chat::new(7, "de", 1_000_000);
        c.host = Some("chat.example".into());
        let address = c.dial(Some("Hero"), true, 0);
        assert_eq!(address.as_deref(), Some("chat.example:7771"));
        assert_eq!(c.link, Link::Dialing);
        let hello = c.opened();
        assert_eq!(hello[0], infinicast::MESSAGE);
        c
    }

    /// The messages a chat sent, decoded.
    fn sent(c: &mut Chat) -> Vec<Obj> {
        (c.take_out().0.iter())
            .map(|f| Obj::decode(&f[5..]).unwrap())
            .collect()
    }

    fn welcome(c: &mut Chat) {
        let m = Obj::new()
            .with("t", 3)
            .with("endpointObject", Obj::new().with("endpoint", "ep1"));
        c.receive(&m, 0);
    }

    fn on(c: &mut Chat, path: &str, data: Obj, user: Option<Obj>) {
        let mut m = Obj::new()
            .with("path", path)
            .with("t", 8)
            .with("data", data);
        if let Some(u) = user {
            m = m.with("endpointObject", Obj::new().with("data", u));
        }
        c.receive(&m, 0);
    }

    fn logged_in() -> Chat {
        let mut c = up();
        welcome(&mut c);
        on(
            &mut c,
            "/~endpoints/ep1/serverStatus/",
            Obj::new().with("type", "loggedIn"),
            None,
        );
        on(
            &mut c,
            "/~endpoints/ep1/changePredefinedRoom/",
            Obj::new()
                .with("roomType", "global")
                .with("newRoomName", "global_en")
                .with("roomClass", "sys"),
            None,
        );
        c.take_out();
        c
    }

    #[test]
    fn welcomed_it_listens_and_asks_the_game_to_vouch() {
        let mut c = up();
        welcome(&mut c);
        let (frames, game) = c.take_out();
        let msgs: Vec<Obj> = frames
            .iter()
            .map(|f| Obj::decode(&f[5..]).unwrap())
            .collect();
        assert_eq!(msgs[0].str("path"), Some("/~endpoints/ep1/serverStatus/"));
        assert_eq!(
            msgs[1].str("path"),
            Some("/~endpoints/ep1/changePredefinedRoom/")
        );
        assert_eq!(msgs[0].int("t"), Some(15));
        assert_eq!(
            game,
            [Message::ChatAuthenticateUserRequest(
                ChatAuthenticateUserRequest {
                    endpointId: "ep1".into(),
                    language: "de".into()
                }
            )]
        );
        assert!(!c.connected);
        on(
            &mut c,
            "/~endpoints/ep1/serverStatus/",
            Obj::new().with("type", "loggedIn"),
            None,
        );
        assert!(c.connected);
        let paths: Vec<_> = sent(&mut c)
            .iter()
            .map(|m| m.str("path").unwrap().to_owned())
            .collect();
        assert_eq!(paths, ["/whisper/7_Hero/", "/userRoomInvite/7_Hero/"]);
    }

    #[test]
    fn rooms_take_their_lines_and_the_kind_replaces() {
        let mut c = logged_in();
        assert_eq!(c.active.as_deref(), Some("/room/sys/global_en/"));
        assert_eq!(c.rooms[0].label(), "Global");
        let user = Obj::new()
            .with("userId", "Bob")
            .with("clanTag", "ABC")
            .with("role", "chatter");
        on(
            &mut c,
            "/room/sys/global_en/",
            Obj::new().with("msg", "hi").with("sentAt", Value::Long(5)),
            Some(user),
        );
        let line = &c.rooms[0].lines[0];
        assert_eq!(
            (line.sender.as_str(), line.text.as_str(), line.at),
            ("Bob", "hi", 5)
        );
        assert_eq!(line.clan_tag.as_deref(), Some("ABC"));
        // Another global room: the old one gives way.
        on(
            &mut c,
            "/~endpoints/ep1/changePredefinedRoom/",
            Obj::new()
                .with("roomType", "global")
                .with("newRoomName", "global_de")
                .with("roomClass", "sys"),
            None,
        );
        assert_eq!(c.rooms.len(), 1);
        assert_eq!(c.active.as_deref(), Some("/room/sys/global_de/"));
        // The server stops it.
        c.receive(
            &Obj::new().with("t", 43).with(
                "data",
                Obj::new().with("paths", Value::List(vec!["/room/sys/global_de/".into()])),
            ),
            0,
        );
        assert!(c.rooms.is_empty());
        assert_eq!(c.active, None);
    }

    #[test]
    fn ignored_users_are_dropped_but_not_moderators() {
        let mut c = logged_in();
        c.send("/room/sys/global_en/", "/ignore bob", 0).unwrap();
        for role in ["chatter", "mod"] {
            on(
                &mut c,
                "/room/sys/global_en/",
                Obj::new().with("msg", role),
                Some(Obj::new().with("userId", "Bob").with("role", role)),
            );
        }
        let texts: Vec<_> = c.rooms[0].lines.iter().map(|l| l.text.as_str()).collect();
        assert_eq!(texts, ["Now ignoring: bob", "mod"]);
    }

    #[test]
    fn sends_are_rate_limited() {
        let mut c = logged_in();
        let room = "/room/sys/global_en/";
        assert!(c.send(room, "hello", 0).is_ok());
        let m = &sent(&mut c)[0];
        assert_eq!(m.str("path"), Some(room));
        assert_eq!(m.int("t"), Some(8));
        assert_eq!(m.obj("data").unwrap().str("msg"), Some("hello"));
        assert!(c.send(room, "again", 999).is_err(), "a second apart");
        assert!(c.send(room, "hello", 1000).is_ok());
        assert!(c.send(room, "hello", 2000).is_err(), "the third time");
        assert_eq!(
            c.rooms[0].lines.back().unwrap().text,
            "Stop repeating yourself."
        );
        assert!(c.send(room, "other", 3000).is_ok());
        assert!(c.send(room, &"x".repeat(141), 5000).is_err());
        let emoji = "[emoji:emoji_12]".repeat(140);
        assert!(c.send(room, &emoji, 5000).is_ok(), "an emoji counts one");
        assert!(c.send(room, "   ", 9000).is_err());
    }

    #[test]
    fn sends_need_the_login_and_a_room() {
        let mut c = up();
        assert!(c.send("", "hi", 0).is_err());
        let mut c = logged_in();
        c.active = None;
        assert!(c.send("nowhere", "hi", 0).is_err());
    }

    #[test]
    fn whispers_out_and_in() {
        let mut c = logged_in();
        c.send("/room/sys/global_en/", "/w Alice psst there", 0)
            .unwrap();
        let m = &sent(&mut c)[0];
        assert_eq!(m.str("path"), Some("/whisper/7_Alice/"));
        assert_eq!(m.obj("data").unwrap().str("msg"), Some("psst there"));
        assert!(c.whispers.is_empty(), "until the server takes it");
        let id = m.int("requestId").unwrap();
        c.receive(&Obj::new().with("t", 2).with("requestId", id), 0);
        assert!(c.whispers[0].outgoing);
        assert_eq!(c.whispers[0].user, "Alice");
        on(
            &mut c,
            "/whisper/7_Hero/",
            Obj::new().with("msg", "yo"),
            Some(Obj::new().with("userId", "Alice")),
        );
        assert_eq!(
            (c.whispers[1].text.as_str(), c.whispers[1].outgoing),
            ("yo", false)
        );
        // A refused one says so.
        c.send("", "/w Ghost boo", 0).unwrap();
        let id = sent(&mut c)[0].int("requestId").unwrap();
        c.receive(
            &Obj::new()
                .with("t", 2)
                .with("requestId", id)
                .with("error", Obj::new().with("error", "no playerId found")),
            0,
        );
        assert_eq!(
            c.rooms[0].lines.back().unwrap().text,
            "Ghost does not exist or is not online."
        );
        // Never to oneself.
        c.send("", "/w hero hi", 0).unwrap();
        assert!(sent(&mut c).is_empty());
    }

    #[test]
    fn private_rooms_are_created_and_left() {
        let mut c = logged_in();
        c.send("", "/create mine", 0).unwrap();
        let m = &sent(&mut c)[0];
        assert_eq!(m.str("path"), Some("/roomSvc/usr/createRoom/"));
        assert_eq!(m.int("t"), Some(1));
        assert_eq!(m.obj("data").unwrap().str("roomName"), Some("private_mine"));
        let id = m.int("requestId").unwrap();
        c.receive(
            &Obj::new()
                .with("t", 2)
                .with("requestId", id)
                .with("data", Obj::new().with("success", true)),
            0,
        );
        assert_eq!(c.active.as_deref(), Some("/room/usr/private_mine/"));
        assert_eq!(
            c.room("/room/usr/private_mine/").unwrap().label(),
            "PM:mine"
        );
        c.take_out();
        c.send("", "/leave", 0).unwrap();
        let m = &sent(&mut c)[0];
        assert_eq!(m.str("path"), Some("/roomSvc/usr/removeUser/"));
        assert_eq!(m.obj("data").unwrap().str("whisperId"), Some("7_Hero"));
        let id = m.int("requestId").unwrap();
        c.receive(
            &Obj::new()
                .with("t", 2)
                .with("requestId", id)
                .with("data", Obj::new().with("errorCode", 5)),
            0,
        );
        assert_eq!(
            c.room("/room/usr/private_mine/")
                .unwrap()
                .lines
                .back()
                .unwrap()
                .text,
            "Leave failed: no such room"
        );
        // A system room can't be left.
        c.send("/room/sys/global_en/", "/leave", 0).unwrap();
        assert!(sent(&mut c).is_empty());
    }

    #[test]
    fn a_lost_link_retries_then_gives_up_and_reconnect_starts_over() {
        let mut c = logged_in();
        c.closed(0);
        assert!(!c.connected);
        let (_, game) = c.take_out();
        assert!(
            matches!(&game[..], [Message::ChatAuthenticateUserRequest(r)] if r.endpointId.is_empty())
        );
        assert_eq!(c.dial(Some("Hero"), true, 2999), None);
        for n in 1..MAX_FAILURES {
            assert!(c.dial(Some("Hero"), true, n as Ms * 10_000).is_some());
            c.failed("Connection failed", n as Ms * 10_000);
        }
        assert!(c.gave_up);
        assert_eq!(c.dial(Some("Hero"), true, 1_000_000), None);
        c.reconnect(1_000_000);
        assert_eq!(c.dial(Some("Hero"), true, 1_000_500), None);
        assert!(c.dial(Some("Hero"), true, 1_001_000).is_some());
        // Dropped on purpose: no failure, nothing told.
        c.opened();
        assert!(c.should_drop(false));
        c.closed(1_002_000);
        assert!(c.take_out().1.is_empty());
        assert_eq!(
            c.dial(Some("Hero"), false, 1_003_000),
            None,
            "Display chat off"
        );
        assert!(c.dial(Some("Hero"), true, 1_003_000).is_some());
    }

    #[test]
    fn the_game_names_the_host() {
        let mut c = Chat::default();
        let m = Message::ChatParamCommand(orbiter_protocol::ChatParamCommand {
            moduleList: vec![
                Some(Box::new(orbiter_protocol::TupleTwoModule {
                    param0: "other".into(),
                    param1: "x".into(),
                })),
                Some(Box::new(orbiter_protocol::TupleTwoModule {
                    param0: "chat_ip".into(),
                    param1: "1.2.3.4:9000".into(),
                })),
            ],
        });
        c.apply(&m, 0);
        assert_eq!(c.host.as_deref(), Some("1.2.3.4:9000"));
        assert_eq!(c.dial(None, true, 0), None, "no hero yet");
        assert_eq!(c.dial(Some("H"), true, 0).as_deref(), Some("1.2.3.4:9000"));
    }

    #[test]
    fn words_languages_and_system_lines() {
        assert_eq!(language_for("de2"), "de");
        assert_eq!(language_for("int5"), "en");
        assert_eq!(language_for("mx1"), "es");
        assert_eq!(whisper_id(3, "a/b*c"), "3_a&#47;b&#42;c");
        assert_eq!(
            system_text("You have been muted.", 0),
            "You have been muted."
        );
        assert_eq!(system_text("achat_ban_user", 0), "You have been muted.");
        assert_eq!(
            system_text("msg_user.kicked|%name%|Bob|%time%|5", 0),
            "msg user kicked: name=Bob, time=5"
        );
        assert_eq!(visible_length("ab"), 2);
        assert_eq!(visible_length("a<sprite name=\"emoji_3\"/>b"), 3);
        assert_eq!(visible_length("<sprite name='emoji_3' >"), 1);
        assert_eq!(visible_length("<sprite  name=emoji_3>"), 1);
        assert_eq!(visible_length("<spritename=emoji_3>"), 20);
        assert_eq!(visible_length("[emoji:emoji_]"), 14);
        assert_eq!(visible_length("é😀"), 2);
        let banned = Obj::new()
            .with("type", "banned")
            .with("reason", "spam")
            .with("remaining", 125);
        let mut c = logged_in();
        on(&mut c, "/~endpoints/ep1/serverStatus/", banned, None);
        assert_eq!(
            c.banned.as_deref(),
            Some("Chat banned: spam (expires in 2h 5m)")
        );
    }

    struct Game(std::sync::Mutex<World>);

    impl GameLink for Game {
        fn with_world<R>(&self, f: impl FnOnce(&mut World, Ms) -> R) -> R {
            f(&mut self.0.lock().unwrap(), 0)
        }
        fn send_game(&self, _: Message) {}
    }

    #[tokio::test]
    async fn a_frame_split_across_look_ticks_arrives_whole() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let welcome = infinicast::frame(
                &Obj::new()
                    .with("t", 3)
                    .with("endpointObject", Obj::new().with("endpoint", "ep1")),
            );
            socket.write_all(&welcome[..7]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(250)).await;
            socket.write_all(&welcome[7..]).await.unwrap();
            tokio::time::sleep(Duration::from_millis(150)).await;
        });
        let mut world = World::default();
        world.seen.settings.display.displayChat = true;
        let link = Game(std::sync::Mutex::new(world));
        let stream = tokio::net::TcpStream::connect(address).await.unwrap();
        let _ = session(&link, stream).await;
        server.await.unwrap();
        assert_eq!(link.0.lock().unwrap().chat.endpoint.as_deref(), Some("ep1"));
    }

    #[tokio::test]
    async fn an_oversized_greeting_is_refused() {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut hello = [0; 2];
            socket.read_exact(&mut hello).await.unwrap();
            socket.write_u8(infinicast::GREETING).await.unwrap();
            let length = infinicast::MAX_FRAME as i32 + 1;
            socket.write_i32(length).await.unwrap();
            let _ = socket.read_u8().await;
        });
        let error = open(None, &address).await.unwrap_err();
        assert_eq!(error.kind(), std::io::ErrorKind::InvalidData);
    }
}
