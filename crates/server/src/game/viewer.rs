//! A game window on the bot's session: a game
//! client connects to [`Viewer::serve`] as if to the game server and is shown the bot's own
//! connection, while the bot plays on.
//!
//! The viewer keeps a [`Journal`] of the bot's connection: every frame the server sent, with
//! what's been replaced or removed since left out (a ship that left, an older hit point update),
//! so a client joining late gets the world as it stands. Its handshake gets the server's own
//! `VersionCommand`, its login the journal (ships placed where they are now), then every frame
//! as it comes. Its `KeepAlive` is answered here; its own login chatter is dropped; everything
//! else it sends (a click to fly, say) goes to the server on the bot's connection.
//!
//! Frames are the game's: a 3-byte length and a body; the client's first has a 4-byte length.
//! Nothing is compressed towards the client, which is always allowed.

use std::collections::{HashMap, HashSet};
use std::sync::Mutex;
use std::time::{Duration, Instant};

use orbiter_protocol::frame::FrameDecoder;
use orbiter_protocol::{Message, MoveCommand, StayinAlive};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt, BufWriter};
use tokio::sync::mpsc;

/// The most the journal holds; over it no client can join until the next map.
const JOURNAL_CAP: usize = 24 * 1024 * 1024;
/// The client's own login chatter is dropped for this long after it joins.
const SETTLE: Duration = Duration::from_secs(3);
/// How long a client waits for the bot's connection to start.
const LINK_WAIT: Duration = Duration::from_secs(120);
/// Frames waiting for a slow client before it's dropped.
const BACKLOG: usize = 8192;

/// The client's messages that are the stand-in's to answer, never the server's.
const OWN: &[&str] = &[
    "VersionRequest",
    "LoginRequest",
    "KeepAlive",
    "ReadyRequest",
];
/// What the client asks for as it logs in, dropped for [`SETTLE`].
const LOGIN_NOISE: &[&str] = &[
    "DailyLoginRewardDayRequest",
    "QuestListRequest",
    "LegacyModule",
];
/// Moments: shown live, never kept.
const TRANSIENT: &[&str] = &[
    "JumpToServerCommand",
    "ReloginCommand",
    "JumpInitiatedCommand",
    "JumpDeniedCommand",
    "MapChangedCommand",
    "MemberJumpCommand",
    "LogoutCommand",
    "AttackRangeExceededCommand",
    "PlaySoundCommand",
    "AttackLaserRunCommand",
    "AttackHitCommand",
    "AttackHitNoLockCommand",
    "AttackMissedCommand",
    "AttackRocketCommand",
    "AttackAbortLaserCommand",
    "AttackHitAssetCommand",
    "HellstormAttackCommand",
    "CannonAttackCommand",
    "PlayVisualEffectCommand",
    "PetLaserAttackStopCommand",
    "MapEventSmartbombExplosionCommand",
    "LMMineExplodedCommand",
    "StayinAlive",
];
/// States: only the newest is kept.
const LATEST: &[&str] = &[
    "CombatStateCommand",
    "UpdateSpaceSearchKeyCommand",
    "RzoneStatusCommand",
    "BeaconCommand",
    "PetStatusCommand",
    "UserInventoryModule",
    "UnstableModulesListCommand",
    "UnstableModulesShardCommand",
    "QuantumFluidCoreDataListCommand",
    "SynthesisListCommand",
    "AttributeShieldUpdateCommand",
    "AttributeSkillShieldUpdateCommand",
    "AttributeHitpointUpdateCommand",
    "HitpointInfoCommand",
    "EnergyUpdateCommand",
    "PetFuelUpdateCommand",
    "PetHeatUpdateCommand",
    "PetShieldUpdateCommand",
    "PetHitpointsUpdateCommand",
    "AttributeOreCountUpdateCommand",
    "AttributeShipSpeedUpdateCommand",
];

/// Milliseconds on the viewer's clock.
type Ms = u64;

/// A ship flying from one point to another, as the client draws it.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Motion {
    from: (f64, f64),
    to: (f64, f64),
    at: Ms,
    ms: Ms,
}

impl Motion {
    fn still(x: i32, y: i32, at: Ms) -> Self {
        let p = (f64::from(x), f64::from(y));
        Self {
            from: p,
            to: p,
            at,
            ms: 0,
        }
    }

    fn at(&self, now: Ms) -> (f64, f64) {
        if self.ms == 0 || now >= self.at + self.ms {
            return self.to;
        }
        let t = now.saturating_sub(self.at) as f64 / self.ms as f64;
        (
            self.from.0 + (self.to.0 - self.from.0) * t,
            self.from.1 + (self.to.1 - self.from.1) * t,
        )
    }

    fn go(&mut self, to: (i32, i32), now: Ms, ms: Ms) {
        self.from = self.at(now);
        self.to = (f64::from(to.0), f64::from(to.1));
        self.at = now;
        self.ms = ms;
    }

    fn left(&self, now: Ms) -> Ms {
        (self.at + self.ms).saturating_sub(now)
    }
}

/// A frame kept, and the key it's kept under (none: kept as it came).
struct Slot {
    body: Vec<u8>,
    key: Option<String>,
}

/// The bot's connection as it stands: what a client joining now is sent.
#[derive(Default)]
pub struct Journal {
    /// The server's first frame, its `VersionCommand`.
    first: Option<Vec<u8>>,
    slots: Vec<Option<Slot>>,
    /// Where each key's frame is.
    kept: HashMap<String, usize>,
    /// The slots up to the first ship: the login's, kept from map to map.
    opening: Option<usize>,
    /// Each ship's visual modifier keys.
    effects: HashMap<i32, HashSet<String>>,
    /// Where things fly, by user (or pet) id.
    motions: HashMap<i32, Motion>,
    hero: Option<i32>,
    /// Units per second.
    hero_speed: i32,
    bytes: usize,
    /// Slots emptied since the last [`Journal::pack`].
    holes: usize,
    overflowed: bool,
}

/// Keys of things on the map, which a new map drops.
fn on_map(key: &str) -> bool {
    key == "SEL"
        || ["S:", "P:", "VM:", "A:", "G:", "O:", "E:", "N:"]
            .iter()
            .any(|p| key.starts_with(p))
}

/// A legacy message's kind: its first two parts, three for `0|n|…` unless the third is a number
/// (`0|n|LSH|<ship>` keeps the ship, so each ship's holder is kept).
fn legacy_kind(message: &str) -> String {
    let parts: Vec<&str> = message.split('|').collect();
    let numeric = |s: &str| s.starts_with(|c: char| c.is_ascii_digit() || c == '-');
    let n = match parts.as_slice() {
        [_, "n", "LSH", ..] => 4,
        [_, "n", third, ..] if !numeric(third) => 3,
        _ => 2,
    };
    parts[..n.min(parts.len())].join("|")
}

impl Journal {
    /// Over its cap: no client can join until the next map.
    pub fn overflowed(&self) -> bool {
        self.overflowed
    }

    /// Takes in a frame from the server.
    pub fn take(&mut self, body: &[u8], now: Ms) {
        if self.first.is_none() {
            self.first = Some(body.to_vec());
        }
        let Ok(message) = Message::decode(body) else {
            if !self.overflowed {
                self.keep(None, body);
            }
            return;
        };
        let is_ship = matches!(message, Message::ShipInitializationCommand(_));
        if (self.overflowed && !is_ship) || TRANSIENT.contains(&message.name()) {
            return;
        }
        let key = |p: &str, id: &dyn std::fmt::Display| format!("{p}{id}");
        match &message {
            Message::ShipInitializationCommand(ship) => {
                self.new_map();
                self.hero = Some(ship.userId);
                self.hero_speed = ship.speed;
                self.motions
                    .insert(ship.userId, Motion::still(ship.x, ship.y, now));
                self.keep(Some("HERO".into()), body);
            }
            Message::ShipCreateCommand(ship) => {
                self.motions
                    .insert(ship.userId, Motion::still(ship.x, ship.y, now));
                self.keep(Some(key("S:", &ship.userId)), body);
            }
            Message::PetActivationCommand(pet) => {
                self.motions
                    .insert(pet.petId, Motion::still(pet.x, pet.y, now));
                self.keep(Some(key("P:", &pet.petId)), body);
            }
            Message::PetHeroActivationCommand(pet) => {
                self.motions
                    .insert(pet.petId, Motion::still(pet.x, pet.y, now));
                self.keep(Some(key("P:", &pet.petId)), body);
            }
            Message::PetDeactivationCommand(pet) => {
                self.motions.remove(&pet.petId);
                self.drop_key(&key("P:", &pet.petId));
            }
            Message::VisualModifierCommand(effect) => {
                let k = format!("VM:{}:{:?}", effect.userId, effect.modifier);
                self.effects
                    .entry(effect.userId)
                    .or_default()
                    .insert(k.clone());
                self.keep(Some(k), body);
            }
            Message::ShipSelectionCommand(_) => self.keep(Some("SEL".into()), body),
            Message::ShipDeselectionCommand(_) => self.drop_key("SEL"),
            Message::InventoryItemUpdatedCommand(update) => {
                let id = update.item.as_ref().map_or(0, |i| i.itemId);
                self.keep(Some(key("I:", &id)), body);
            }
            Message::MoveCommand(m) => {
                let ms = u64::try_from(m.timeToTarget).unwrap_or(0);
                if let Some(motion) = self.motions.get_mut(&m.userId) {
                    motion.go((m.x, m.y), now, ms);
                }
            }
            Message::HeroMoveCommand(m) => {
                if let Some(hero) = self.hero {
                    self.motions.insert(hero, Motion::still(m.x, m.y, now));
                }
            }
            Message::ShipRemoveCommand(gone) => self.ship_gone(gone.userId),
            Message::ShipDestroyedCommand(gone) if Some(gone.destroyedUserId) != self.hero => {
                self.ship_gone(gone.destroyedUserId);
            }
            Message::AssetCreateCommand(asset) => self.keep(Some(key("A:", &asset.assetId)), body),
            Message::AssetRemoveCommand(asset) => self.drop_key(&key("A:", &asset.uid)),
            Message::JumpgateCreateCommand(gate) => self.keep(Some(key("G:", &gate.gateId)), body),
            Message::JumpGateRemoveCommand(gate) => self.drop_key(&key("G:", &gate.gateId)),
            Message::MapAddPOICommand(poi) => self.keep(Some(key("O:", &poi.poiId)), body),
            Message::MapRemovePOICommand(poi) => self.drop_key(&key("O:", &poi.poiId)),
            Message::AddOreCommand(e) => self.keep(Some(key("E:", &e.hash)), body),
            Message::AddBoxCommand(e) => self.keep(Some(key("E:", &e.hash)), body),
            Message::AddBeaconCommand(e) => self.keep(Some(key("E:", &e.hash)), body),
            Message::AddFireworkBoxCommand(e) => self.keep(Some(key("E:", &e.hash)), body),
            Message::RemoveCollectableCommand(e) => self.drop_key(&key("E:", &e.hash)),
            Message::AddMineCommand(e) => self.keep(Some(key("N:", &e.hash)), body),
            Message::RemoveMineCommand(e) => self.drop_key(&key("N:", &e.hash)),
            Message::LegacyModule(legacy) => {
                self.keep(Some(key("L:", &legacy_kind(&legacy.message))), body);
            }
            Message::AttributeShipSpeedUpdateCommand(speed) => {
                self.hero_speed = speed.newSpeed;
                self.keep(Some(key("T:", &message.name())), body);
            }
            // The newest of each, by what it's about.
            Message::PetLocatorGearInitializationCommand(m) => {
                self.keep(Some(format!("T:locator:{:?}", m.locatorType)), body);
            }
            Message::MenuItemCooldownGroupTimerCommand(m) => {
                self.keep(Some(format!("T:cooldown:{:?}", m.cooldownType)), body);
            }
            Message::MenuItemStatusCommand(m) => {
                self.keep(Some(key("T:menuStatus:", &m.menuItemId)), body);
            }
            Message::MenuItemTimerCommand(m) => {
                self.keep(Some(key("T:menuTimer:", &m.menuItemId)), body);
            }
            Message::WindowItemCommand(m) => self.keep(Some(key("T:window:", &m.itemId)), body),
            Message::QuestConditionUpdateCommand(m) => {
                self.keep(Some(key("T:quest:", &m.questConditionId)), body);
            }
            Message::MapAssetActionAvailableCommand(m) => {
                self.keep(Some(key("T:assetAction:", &m.mapAssetId)), body);
            }
            Message::DroneFormationChangeCommand(m) => {
                self.keep(Some(key("T:formation:", &m.uid)), body);
            }
            Message::ShipUpgradeModuleUpdateCommand(m) => {
                self.keep(Some(key("T:upgrade:", &m.uid)), body);
            }
            _ if LATEST.contains(&message.name()) => {
                self.keep(Some(key("T:", &message.name())), body);
            }
            _ => self.keep(None, body),
        }
    }

    /// The hero heads for `to` now, at its speed; gives the move as the server would say it of
    /// another ship.
    pub fn hero_to(&mut self, to: (i32, i32), now: Ms) -> Option<MoveCommand> {
        let hero = self.hero?;
        let motion = self.motions.get_mut(&hero)?;
        let from = motion.at(now);
        let distance = (f64::from(to.0) - from.0).hypot(f64::from(to.1) - from.1);
        let ms = if self.hero_speed > 0 {
            (distance / f64::from(self.hero_speed) * 1000.0) as Ms
        } else {
            0
        };
        motion.go(to, now, ms);
        Some(MoveCommand {
            userId: hero,
            x: to.0,
            y: to.1,
            timeToTarget: i32::try_from(ms).unwrap_or(i32::MAX),
        })
    }

    fn keep(&mut self, key: Option<String>, body: &[u8]) {
        if let Some(key) = &key {
            self.drop_key(key);
            self.kept.insert(key.clone(), self.slots.len());
        }
        self.bytes += body.len();
        self.slots.push(Some(Slot {
            body: body.to_vec(),
            key,
        }));
        if self.bytes > JOURNAL_CAP {
            self.overflowed = true;
        } else if self.holes > 1024 && self.holes * 2 > self.slots.len() {
            self.pack();
        }
    }

    fn drop_key(&mut self, key: &str) {
        if let Some(slot) = self.kept.remove(key)
            && let Some(old) = self.slots[slot].take()
        {
            self.bytes -= old.body.len();
            self.holes += 1;
        }
    }

    fn ship_gone(&mut self, id: i32) {
        self.motions.remove(&id);
        self.drop_key(&format!("S:{id}"));
        for key in self.effects.remove(&id).unwrap_or_default() {
            self.drop_key(&key);
        }
    }

    /// The hero arrived on a map (or anew): what was on the old one goes, and so does what came
    /// since the login without a key.
    fn new_map(&mut self) {
        let Some(opening) = self.opening else {
            self.opening = Some(self.slots.len());
            return;
        };
        for (i, slot) in self.slots.iter_mut().enumerate() {
            let goes = slot.as_ref().is_some_and(|s| match &s.key {
                Some(key) => on_map(key),
                None => i >= opening,
            });
            if goes {
                *slot = None;
            }
        }
        self.effects.clear();
        self.motions.clear();
        self.pack();
        self.overflowed = self.bytes > JOURNAL_CAP;
    }

    /// Drops the empty slots.
    fn pack(&mut self) {
        let opening = self.opening.unwrap_or(0);
        let mut kept_before_opening = 0;
        let mut slots = Vec::with_capacity(self.kept.len());
        for (i, slot) in self.slots.drain(..).enumerate() {
            if let Some(slot) = slot {
                if i < opening {
                    kept_before_opening += 1;
                }
                slots.push(Some(slot));
            }
        }
        self.slots = slots;
        if self.opening.is_some() {
            self.opening = Some(kept_before_opening);
        }
        self.kept.clear();
        self.bytes = 0;
        self.holes = 0;
        for (i, slot) in self.slots.iter().flatten().enumerate() {
            self.bytes += slot.body.len();
            if let Some(key) = &slot.key {
                self.kept.insert(key.clone(), i);
            }
        }
    }

    /// What a client joining now is sent, the server's `VersionCommand` first: the frames kept,
    /// each ship where it is now, and still on its way where it's flying.
    pub fn snapshot(&self, now: Ms) -> Vec<Vec<u8>> {
        let mut out = Vec::with_capacity(self.kept.len() + 1);
        for slot in self.slots.iter().flatten() {
            let (body, id) = self.placed(slot, now);
            out.push(body);
            if let Some(motion) = id.and_then(|id| Some((id, self.motions.get(&id)?))) {
                let (id, motion) = motion;
                let left = motion.left(now);
                if left > 0 {
                    out.push(
                        Message::MoveCommand(MoveCommand {
                            userId: id,
                            x: motion.to.0.round() as i32,
                            y: motion.to.1.round() as i32,
                            timeToTarget: i32::try_from(left).unwrap_or(i32::MAX),
                        })
                        .encode(),
                    );
                }
            }
        }
        out
    }

    /// A slot's frame with what it places (the hero, a ship, a pet) where it is now, and whose
    /// it is.
    fn placed(&self, slot: &Slot, now: Ms) -> (Vec<u8>, Option<i32>) {
        let mover = |key: &str| {
            if key == "HERO" {
                self.hero
            } else {
                (key.strip_prefix("S:").or_else(|| key.strip_prefix("P:")))?
                    .parse()
                    .ok()
            }
        };
        let Some(id) = slot.key.as_deref().and_then(mover) else {
            return (slot.body.clone(), None);
        };
        let Some((x, y)) = self.motions.get(&id).map(|m| m.at(now)) else {
            return (slot.body.clone(), Some(id));
        };
        let (x, y) = (x.round() as i32, y.round() as i32);
        let message = match Message::decode(&slot.body) {
            Ok(Message::ShipInitializationCommand(mut m)) => {
                (m.x, m.y) = (x, y);
                Message::ShipInitializationCommand(m)
            }
            Ok(Message::ShipCreateCommand(mut m)) => {
                (m.x, m.y) = (x, y);
                Message::ShipCreateCommand(m)
            }
            Ok(Message::PetActivationCommand(mut m)) => {
                (m.x, m.y) = (x, y);
                Message::PetActivationCommand(m)
            }
            Ok(Message::PetHeroActivationCommand(mut m)) => {
                (m.x, m.y) = (x, y);
                Message::PetHeroActivationCommand(m)
            }
            _ => return (slot.body.clone(), Some(id)),
        };
        (message.encode(), Some(id))
    }
}

struct State {
    /// Counts the bot's connections, so a client that joined one doesn't go on into the next.
    link: u64,
    journal: Journal,
    /// The client now on the viewer: where its frames go.
    client: Option<mpsc::Sender<Vec<u8>>>,
    clients: u32,
    /// The bot's connection, for what the client sends.
    to_server: Option<mpsc::UnboundedSender<Message>>,
}

/// An account's game window: its journal and its client.
pub struct Viewer {
    state: Mutex<State>,
    clock: Instant,
    /// For the log.
    account: String,
}

impl Viewer {
    pub fn new(account: &str) -> Self {
        Self {
            state: Mutex::new(State {
                link: 0,
                journal: Journal::default(),
                client: None,
                clients: 0,
                to_server: None,
            }),
            clock: Instant::now(),
            account: account.to_owned(),
        }
    }

    /// The account's id.
    pub fn account(&self) -> &str {
        &self.account
    }

    fn now(&self) -> Ms {
        self.clock.elapsed().as_millis() as Ms
    }

    /// The bot's connection starts anew: the journal from scratch, and the client, if any, let
    /// go (it joins the new one by connecting again).
    pub fn reset(&self, to_server: mpsc::UnboundedSender<Message>) {
        let mut state = self.state.lock().unwrap();
        state.link += 1;
        state.journal = Journal::default();
        state.client = None;
        state.to_server = Some(to_server);
    }

    /// A frame from the server on the bot's connection.
    pub fn push(&self, body: &[u8]) {
        if body.len() < 2
            || Message::decode(body).is_ok_and(|m| matches!(m, Message::StayinAlive(_)))
        {
            return;
        }
        let now = self.now();
        let mut state = self.state.lock().unwrap();
        state.journal.take(body, now);
        if let Some(client) = &state.client
            && let Err(e) = client.try_send(body.to_vec())
        {
            if matches!(e, mpsc::error::TrySendError::Full(_)) {
                tracing::info!(
                    account = %self.account,
                    "viewer: the game client fell behind the bot's connection; its tunnel closes"
                );
            }
            state.client = None;
        }
    }

    /// The bot sent a move: the server never tells a client where its own ship flies (the game
    /// client moves it from its own clicks), so the client is told as of any ship.
    pub fn hero_moved(&self, to: (i32, i32)) {
        let now = self.now();
        let mut state = self.state.lock().unwrap();
        let Some(command) = state.journal.hero_to(to, now) else {
            return;
        };
        if let Some(client) = &state.client
            && client
                .try_send(Message::MoveCommand(command).encode())
                .is_err()
        {
            state.client = None;
        }
    }

    /// A client is on the viewer.
    pub fn attached(&self) -> bool {
        self.state.lock().unwrap().client.is_some()
    }

    /// Plays a client's connection to its end; says why it ended.
    pub async fn serve<S: AsyncRead + AsyncWrite + Unpin>(&self, stream: S) -> String {
        let (mut read, write) = tokio::io::split(stream);
        let mut write = BufWriter::with_capacity(64 * 1024, write);
        let mut decoder = FrameDecoder::default();
        // The client's first frame has a 4-byte length: its first byte is 0.
        let mut lead = true;
        // Client frames seen; the link joined, and when; frames for the client.
        let mut seen = 0;
        let mut joined: Option<(u64, Ms)> = None;
        let (mut number, mut frames) = (0, None::<mpsc::Receiver<Vec<u8>>>);
        let wait_until = self.now() + LINK_WAIT.as_millis() as Ms;
        let mut poll = tokio::time::interval(Duration::from_millis(100));
        loop {
            // Before the login: the version is answered once the bot's connection has one.
            if seen >= 1 && joined.is_none() && number == 0 {
                let first = {
                    let state = self.state.lock().unwrap();
                    if state.journal.overflowed() {
                        return "the bot's connection is too old to show from its start; it can be after the next map".into();
                    }
                    state.journal.first.clone().map(|f| (f, state.link))
                };
                match first {
                    Some((first, link)) => {
                        if send(&mut write, &first).await.is_err() || write.flush().await.is_err() {
                            return "the client left".into();
                        }
                        joined = Some((link, 0));
                    }
                    None if self.now() > wait_until => {
                        return "the bot has no connection to show".into();
                    }
                    None => {}
                }
            }
            tokio::select! {
                read = read.read_buf(decoder.buf_mut()) => {
                    match read {
                        Ok(0) | Err(_) => return "the client left".into(),
                        Ok(_) => {}
                    }
                    if lead && !decoder.buf_mut().is_empty() {
                        decoder.buf_mut().remove(0);
                        lead = false;
                    }
                    loop {
                        let body = match decoder.next_body() {
                            Ok(Some(body)) => body,
                            Ok(None) => break,
                            Err(e) => return format!("the client sent a broken frame: {e}"),
                        };
                        seen += 1;
                        let message = Message::decode(&body).ok();
                        let name = message.as_ref().map_or("", Message::name);
                        if name == "KeepAlive" {
                            let pong = Message::StayinAlive(StayinAlive {}).encode();
                            if send(&mut write, &pong).await.is_err() {
                                return "the client left".into();
                            }
                            continue;
                        }
                        // Its login, once the version's answered: the journal, then live.
                        if joined.is_some() && number == 0 {
                            match self.attach(joined.map(|j| j.0)) {
                                Ok((n, rx, snapshot)) => {
                                    tracing::info!(
                                        account = %self.account,
                                        "viewer: game client tunnel {n}: the bot's connection as it stands ({} frames, {} KB), then live",
                                        snapshot.len(),
                                        snapshot.iter().map(Vec::len).sum::<usize>() / 1024,
                                    );
                                    for frame in &snapshot {
                                        if send(&mut write, frame).await.is_err() {
                                            return "the client left".into();
                                        }
                                    }
                                    (number, frames) = (n, Some(rx));
                                    joined = joined.map(|(link, _)| (link, self.now()));
                                }
                                Err(why) => return why,
                            }
                            continue;
                        }
                        let Some((_, live_at)) = joined.filter(|_| number != 0) else {
                            continue;
                        };
                        if OWN.contains(&name)
                            || (self.now() < live_at + SETTLE.as_millis() as Ms
                                && LOGIN_NOISE.contains(&name))
                        {
                            continue;
                        }
                        let Some(message) = message else {
                            continue;
                        };
                        let mut state = self.state.lock().unwrap();
                        if let Message::MoveRequest(m) = &message {
                            let now = self.now();
                            state.journal.hero_to((m.targetX, m.targetY), now);
                        }
                        if let Some(to_server) = &state.to_server {
                            let _ = to_server.send(message);
                        }
                    }
                    if write.flush().await.is_err() {
                        return "the client left".into();
                    }
                }
                frame = async { frames.as_mut()?.recv().await }, if frames.is_some() => {
                    let Some(frame) = frame else {
                        return "the bot's connection ended, the client fell behind or another took its place".into();
                    };
                    if send(&mut write, &frame).await.is_err() {
                        return "the client left".into();
                    }
                    // Everything waiting, then out.
                    while let Some(Ok(frame)) = frames.as_mut().map(mpsc::Receiver::try_recv) {
                        if send(&mut write, &frame).await.is_err() {
                            return "the client left".into();
                        }
                    }
                    if write.flush().await.is_err() {
                        return "the client left".into();
                    }
                }
                _ = poll.tick(), if seen >= 1 && joined.is_none() => {}
            }
        }
    }

    /// The client logged in on `link`: it becomes the viewer's client (any other one let go),
    /// with the journal to start from.
    #[allow(clippy::type_complexity)]
    fn attach(
        &self,
        link: Option<u64>,
    ) -> Result<(u32, mpsc::Receiver<Vec<u8>>, Vec<Vec<u8>>), String> {
        let mut state = self.state.lock().unwrap();
        if link != Some(state.link) || state.journal.overflowed() {
            return Err("the bot's connection changed meanwhile".into());
        }
        state.clients += 1;
        let number = state.clients;
        let (tx, rx) = mpsc::channel(BACKLOG);
        state.client = Some(tx);
        let mut snapshot = state.journal.snapshot(self.now());
        // The `VersionCommand` went already.
        if snapshot.first() == state.journal.first.as_ref() {
            snapshot.remove(0);
        }
        Ok((number, rx, snapshot))
    }
}

/// Writes a frame: a 3-byte length and the body.
async fn send<W: AsyncWrite + Unpin>(write: &mut W, body: &[u8]) -> std::io::Result<()> {
    write
        .write_all(&(body.len() as u32).to_be_bytes()[1..])
        .await?;
    write.write_all(body).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiter_protocol::frame::FrameEncoder;
    use orbiter_protocol::{
        AddBoxCommand, AttackLaserRunCommand, AttributeHitpointUpdateCommand, KeepAlive,
        LegacyModule, LoginRequest, MoveRequest, QuestListRequest, ReadyRequest,
        RemoveCollectableCommand, ShipCreateCommand, ShipInitializationCommand, ShipRemoveCommand,
        VersionCommand, VersionRequest,
    };
    use std::sync::Arc;
    use tokio::io::DuplexStream;

    fn version() -> Message {
        Message::VersionCommand(VersionCommand {
            version: "hash".into(),
            equal: true,
        })
    }

    fn hero(map: i32) -> Message {
        Message::ShipInitializationCommand(ShipInitializationCommand {
            userId: 1,
            speed: 100,
            mapId: map,
            ..Default::default()
        })
    }

    fn ship(id: i32, x: i32, y: i32) -> Message {
        Message::ShipCreateCommand(ShipCreateCommand {
            userId: id,
            x,
            y,
            ..Default::default()
        })
    }

    fn moving(id: i32, x: i32, y: i32, ms: i32) -> Message {
        Message::MoveCommand(MoveCommand {
            userId: id,
            x,
            y,
            timeToTarget: ms,
        })
    }

    fn a_box(hash: &str) -> Message {
        Message::AddBoxCommand(AddBoxCommand {
            hash: hash.into(),
            boxType: "BONUS_BOX".into(),
            ..Default::default()
        })
    }

    fn hp(now: i32) -> Message {
        Message::AttributeHitpointUpdateCommand(AttributeHitpointUpdateCommand {
            hitpointsNow: now,
            hitpointsMax: 1000,
        })
    }

    fn legacy(message: &str) -> Message {
        Message::LegacyModule(LegacyModule {
            message: message.into(),
        })
    }

    fn decoded(frames: &[Vec<u8>]) -> Vec<Message> {
        frames.iter().map(|f| Message::decode(f).unwrap()).collect()
    }

    fn journal(messages: &[(Ms, Message)]) -> Journal {
        let mut journal = Journal::default();
        for (at, message) in messages {
            journal.take(&message.encode(), *at);
        }
        journal
    }

    #[test]
    fn keeps_the_world_as_it_stands() {
        let journal = journal(&[
            (0, version()),
            (0, legacy("0|A|SET|1")),
            (0, hero(1)),
            (0, ship(2, 100, 100)),
            (0, moving(2, 1100, 100, 10_000)),
            (0, a_box("kept")),
            (0, a_box("taken")),
            (10, hp(10)),
            (
                20,
                Message::AttackLaserRunCommand(AttackLaserRunCommand::default()),
            ),
            (30, ship(3, 5, 5)),
            (40, hp(20)),
            (
                50,
                Message::RemoveCollectableCommand(RemoveCollectableCommand {
                    hash: "taken".into(),
                    collected: true,
                }),
            ),
            (
                60,
                Message::ShipRemoveCommand(ShipRemoveCommand { userId: 3 }),
            ),
        ]);
        assert_eq!(
            decoded(&journal.snapshot(5_000)),
            vec![
                version(),
                legacy("0|A|SET|1"),
                hero(1),
                ship(2, 600, 100),
                moving(2, 1100, 100, 5_000),
                a_box("kept"),
                hp(20),
            ]
        );
        // Arrived, it's just there.
        assert_eq!(
            decoded(&journal.snapshot(20_000))[3..5],
            [ship(2, 1100, 100), a_box("kept")]
        );
    }

    #[test]
    fn a_new_map_drops_the_old_one() {
        let mut journal = journal(&[
            (0, version()),
            (0, legacy("0|A|SET|1")),
            (0, hero(1)),
            (0, ship(2, 100, 100)),
            (0, a_box("old")),
            (0, hp(10)),
            (0, Message::ReadyRequest(ReadyRequest::default())), // Unkeyed, after the login.
        ]);
        journal.take(&hero(2).encode(), 100);
        journal.take(&a_box("new").encode(), 100);
        assert_eq!(
            decoded(&journal.snapshot(200)),
            vec![
                version(),
                legacy("0|A|SET|1"),
                hp(10),
                hero(2),
                a_box("new")
            ]
        );
    }

    #[test]
    fn the_client_moves_the_hero_at_once() {
        let mut journal = journal(&[(0, version()), (0, hero(1))]);
        // The server never says where the hero flies: the move is told as of any ship.
        assert_eq!(
            journal.hero_to((1000, 0), 0).map(Message::MoveCommand),
            Some(moving(1, 1000, 0, 10_000))
        );
        assert_eq!(
            decoded(&journal.snapshot(5_000))[1..],
            [
                Message::ShipInitializationCommand(ShipInitializationCommand {
                    x: 500,
                    ..match hero(1) {
                        Message::ShipInitializationCommand(h) => h,
                        _ => unreachable!(),
                    }
                }),
                moving(1, 1000, 0, 5_000),
            ]
        );
    }

    #[test]
    fn too_much_waits_for_the_next_map() {
        let mut journal = journal(&[(0, version()), (0, hero(1))]);
        // Not a message Orbiter reads: kept as it came.
        let big = [vec![0xff, 0xfe], vec![0; 1024 * 1024]].concat();
        for _ in 0..25 {
            journal.take(&big, 0);
        }
        assert!(journal.overflowed());
        journal.take(&hero(2).encode(), 0);
        assert!(!journal.overflowed());
        assert_eq!(decoded(&journal.snapshot(0)), vec![version(), hero(2)]);
    }

    #[test]
    fn stays_small_however_often_a_state_changes() {
        let mut journal = journal(&[(0, version()), (0, hero(1)), (0, a_box("b"))]);
        for n in 0..5000 {
            journal.take(&hp(n).encode(), 0);
        }
        assert!(journal.slots.len() < 2100);
        assert_eq!(
            decoded(&journal.snapshot(0)),
            vec![version(), hero(1), a_box("b"), hp(4999)]
        );
    }

    #[test]
    fn legacy_kinds() {
        assert_eq!(legacy_kind("0|A|STD|hello"), "0|A");
        assert_eq!(legacy_kind("0|n|s|1|2"), "0|n|s");
        assert_eq!(legacy_kind("0|n|12|x"), "0|n");
        assert_eq!(legacy_kind("0|n|LSH|7|8"), "0|n|LSH|7");
        assert_eq!(legacy_kind("0"), "0");
    }

    /// A game client on the other end of a pipe.
    struct Client {
        io: DuplexStream,
        encoder: FrameEncoder,
        decoder: FrameDecoder,
    }

    impl Client {
        async fn send(&mut self, message: Message) {
            let frame = self.encoder.frame(&message);
            self.io.write_all(&frame).await.unwrap();
        }

        async fn read(&mut self) -> Message {
            tokio::time::timeout(Duration::from_secs(5), async {
                loop {
                    if let Some(message) = self.decoder.next_message().unwrap() {
                        return message;
                    }
                    assert_ne!(self.io.read_buf(self.decoder.buf_mut()).await.unwrap(), 0);
                }
            })
            .await
            .expect("a frame")
        }

        /// The viewer let it go: the pipe is closed.
        async fn closed(&mut self) {
            assert_eq!(self.io.read_buf(self.decoder.buf_mut()).await.unwrap(), 0);
        }
    }

    fn client(viewer: &Arc<Viewer>) -> (Client, tokio::task::JoinHandle<String>) {
        let (ours, theirs) = tokio::io::duplex(1 << 20);
        let viewer = Arc::clone(viewer);
        let served = tokio::spawn(async move { viewer.serve(theirs).await });
        let client = Client {
            io: ours,
            encoder: FrameEncoder::default(),
            decoder: FrameDecoder::default(),
        };
        (client, served)
    }

    async fn join(client: &mut Client) {
        client
            .send(Message::VersionRequest(VersionRequest {
                version: "hash".into(),
            }))
            .await;
        assert_eq!(client.read().await, version());
        client
            .send(Message::LoginRequest(LoginRequest::default()))
            .await;
    }

    #[tokio::test]
    async fn shows_the_bot_its_connection_and_passes_on_what_it_does() {
        let viewer = Arc::new(Viewer::new("a"));
        let (to_server, mut server) = mpsc::unbounded_channel();
        viewer.reset(to_server);
        for message in [version(), hero(1), ship(2, 100, 100), hp(5)] {
            viewer.push(&message.encode());
        }
        let (mut client, served) = client(&viewer);
        join(&mut client).await;
        for expected in [hero(1), ship(2, 100, 100), hp(5)] {
            assert_eq!(client.read().await, expected);
        }

        // Live from now on, the server's keepalive answer aside.
        viewer.push(&a_box("live").encode());
        viewer.push(&Message::StayinAlive(StayinAlive {}).encode());
        viewer.push(&hp(6).encode());
        assert_eq!(client.read().await, a_box("live"));
        assert_eq!(client.read().await, hp(6));

        // Its keepalive is answered here, its login chatter dropped.
        client.send(Message::KeepAlive(KeepAlive::default())).await;
        assert_eq!(client.read().await, Message::StayinAlive(StayinAlive {}));
        client
            .send(Message::ReadyRequest(ReadyRequest::default()))
            .await;
        client
            .send(Message::QuestListRequest(QuestListRequest {}))
            .await;
        // A click goes to the server, and the hero heads there in the journal.
        let click = Message::MoveRequest(MoveRequest {
            targetX: 1000,
            targetY: 0,
            ..Default::default()
        });
        client.send(click.clone()).await;
        let got = tokio::time::timeout(Duration::from_secs(5), server.recv()).await;
        assert_eq!(got.unwrap(), Some(click));
        assert!(server.try_recv().is_err());
        assert!(viewer.attached());

        // A new connection lets the client go.
        let (to_server, _server) = mpsc::unbounded_channel();
        viewer.reset(to_server);
        assert!(served.await.unwrap().contains("connection ended"));
        assert!(!viewer.attached());
    }

    #[tokio::test]
    async fn a_new_client_takes_the_place_of_the_old() {
        let viewer = Arc::new(Viewer::new("a"));
        viewer.reset(mpsc::unbounded_channel().0);
        viewer.push(&version().encode());
        viewer.push(&hero(1).encode());
        let (mut first, first_served) = client(&viewer);
        join(&mut first).await;
        assert_eq!(first.read().await, hero(1));
        let (mut second, _) = client(&viewer);
        join(&mut second).await;
        assert_eq!(second.read().await, hero(1));
        assert!(first_served.await.unwrap().contains("took its place"));
        viewer.push(&hp(1).encode());
        assert_eq!(second.read().await, hp(1));
        first.closed().await;
    }

    #[tokio::test]
    async fn a_client_waits_for_the_bot_to_connect() {
        let viewer = Arc::new(Viewer::new("a"));
        let (mut client, served) = client(&viewer);
        client
            .send(Message::VersionRequest(VersionRequest::default()))
            .await;
        tokio::time::sleep(Duration::from_millis(300)).await;
        viewer.reset(mpsc::unbounded_channel().0);
        viewer.push(&version().encode());
        assert_eq!(client.read().await, version());
        drop(client);
        assert_eq!(served.await.unwrap(), "the client left");
    }
}
