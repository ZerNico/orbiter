//! The connection to a game server: the handshake, the login, the keepalive and the frames in
//! between.
//!
//! The client opens a plain TCP socket and writes one raw `0x00` byte, then `VersionRequest` with
//! its protocol hash. The server answers `VersionCommand`; if `equal` is false the protocol
//! changed and there is nothing to do but stop. Otherwise `LoginRequest` follows, then a
//! `LoginResponse` with the status and `ShipInitializationCommand` with the ship; only then is the
//! account actually in the game. `ReadyRequest` (2D, then UI) says the map is loaded, and a
//! `KeepAlive` goes out every 15 seconds. From then on, what the caller sends on its channel goes
//! out too, a hero's `MoveRequest` say.
//!
//! Logging out is the client's: [`logout_request`] is its menu's logout button, after which the
//! server counts down and says the logout is done (legacy `0|l`, or `LogoutCommand`), and the
//! connection ends with [`Problem::LoggedOut`]. When the server breaks it off (`0|t`, the ship was
//! attacked say), the bot decides what's next (see [`super::behaviours::logout`]).
//!
//! Until the ship is there, anything unexpected ends the connection. After the login, a message
//! that doesn't decode is logged and skipped: frames carry their length, so the next one is
//! still whole, and one message Orbiter can't read shouldn't cost the session. A broken frame or
//! 60 seconds of silence still ends it.

use std::collections::HashSet;
use std::io;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::tcp::{OwnedReadHalf, OwnedWriteHalf};
use tokio::sync::mpsc;

use orbiter_protocol::compression;
use orbiter_protocol::frame::{FrameDecoder, FrameEncoder};
use orbiter_protocol::{
    ChannelCloseRequest, CommandType, LoginRequest, LoginResponse, LoginResponseStatus,
    LogoutCommand, Message, ModuleBody, MoveRequest, PROTOCOL_HASH, ReadyMessage, ReadyRequest,
    ShipInitializationCommand, UIButtonTriggerRequest, UIWindowUpdateRequest, VersionCommand,
    VersionRequest,
};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);
const HANDSHAKE_TIMEOUT: Duration = Duration::from_secs(5);
const LOGIN_TIMEOUT: Duration = Duration::from_secs(10);
const KEEPALIVE: Duration = Duration::from_secs(15);
/// The client sends at most one `MoveRequest` this often (`MoveHelper.QueueMoveRequest`); one
/// asked for sooner waits until then, the latest winning.
const MOVE_GAP: Duration = Duration::from_millis(200);
/// Silence for this long means the connection is dead.
const SILENCE: Duration = Duration::from_secs(60);

/// How long the closing channel gets to drain before the next server is joined.
const CHANNEL_CLOSE_DRAIN: Duration = Duration::from_millis(250);

/// Why a game connection ended; shown to the user.
#[derive(Debug)]
pub enum Problem {
    /// The TCP connection failed.
    Connect(io::Error),
    /// The connection dropped.
    Closed,
    /// Reading failed: the connection broke.
    Read(io::Error),
    /// Nothing arrived for this long (Reconnect after server silence).
    Silent(Duration),
    /// The server didn't answer a step of the join in time.
    NoAnswer(&'static str),
    /// The server speaks a different protocol version.
    Version { ours: String, theirs: String },
    /// The login was turned down.
    Login(LoginResponseStatus),
    /// A frame didn't decode, or didn't belong.
    Protocol(orbiter_protocol::Error),
    /// Writing failed.
    Write(io::Error),
    /// The server logged the account out, as asked.
    LoggedOut,
    /// The server kicked the ship (legacy `0|KIK`): five minutes without doing anything.
    Kicked,
    /// A jump to a map on another game server (legacy `0|i|<map>`): the account joins that
    /// server's map anew.
    ServerChange(u32),
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Connect(e) => write!(f, "Could not reach the game server: {e}"),
            Self::Closed => f.write_str("The game server closed the connection"),
            Self::Read(e) => write!(f, "The connection to the game server broke: {e}"),
            Self::Silent(after) => {
                write!(f, "The game server went quiet for {} s", after.as_secs())
            }
            Self::NoAnswer(step) => write!(f, "The game server did not answer the {step} in time"),
            Self::Version { ours, theirs } => write!(
                f,
                "DarkOrbit updated its protocol: Orbiter speaks {ours}, the server wants {theirs}. Run `pnpm proto:update` and rebuild."
            ),
            Self::Login(status) => f.write_str(match status {
                LoginResponseStatus::InvalidSessionId => "The game session expired: connect again",
                LoginResponseStatus::InvalidData => "The game refused the login data",
                LoginResponseStatus::WrongServer => "The account is on another server",
                LoginResponseStatus::WrongInstanceId => "The game wants a different instance",
                LoginResponseStatus::ShuttingDown => "The server is shutting down",
                LoginResponseStatus::PlayerIsLoggedOut => {
                    "The account was logged out on another client"
                }
                LoginResponseStatus::IPRestricted => "This IP is restricted",
                LoginResponseStatus::ShipIsDestroyed => "The ship is destroyed",
                LoginResponseStatus::Error => "The game refused the login",
                LoginResponseStatus::Success => "The login succeeded, strangely",
            }),
            Self::Protocol(e) => write!(f, "Unexpected game data: {e}"),
            Self::Write(e) => write!(f, "Sending to the game server failed: {e}"),
            Self::LoggedOut => f.write_str("Logged out"),
            Self::Kicked => f.write_str("The game server kicked the ship for doing nothing"),
            Self::ServerChange(map) => write!(f, "Jumped to map {map} on another game server"),
        }
    }
}

/// The client's logout button, `UIMainCenterNewSystem.SendButtonTriggerRequest` for the menu's
/// `logout` item: the server starts counting down.
pub fn logout_request() -> Message {
    Message::UIButtonTriggerRequest(UIButtonTriggerRequest {
        itemId: "logout".into(),
    })
}

/// The logout window opened (`open`) or closed, said around the logout button and its cancel.
pub fn logout_window(open: bool) -> Message {
    Message::UIWindowUpdateRequest(UIWindowUpdateRequest {
        itemId: "logout".into(),
        height: 200,
        width: 200,
        posX: 677,
        posY: -440,
        maximized: open,
    })
}

/// The map the ship goes to on another game server: `ReloginCommand`'s (after
/// `JumpToServerCommand`, whose delay is only logged), or a legacy `0|i|<map>`, as the
/// client's `NetConnectionHelper.OnData` follows that.
fn server_change(message: &Message) -> Option<u32> {
    match message {
        Message::ReloginCommand(relogin) => u32::try_from(relogin.mapID).ok(),
        Message::LegacyModule(legacy) => {
            let mut parts = legacy.message.split('|');
            (parts.nth(1) == Some("i")).then(|| parts.next()?.parse().ok())?
        }
        _ => None,
    }
}

/// Whether `message` says the logout asked for is done.
fn logged_out(message: &Message) -> bool {
    match message {
        Message::LogoutCommand(LogoutCommand { command }) => *command == CommandType::LOGOUT_DONE,
        // The client's `NetConnectionHelper.OnData`: `l` logs out.
        Message::LegacyModule(legacy) => legacy.message.split('|').nth(1) == Some("l"),
        _ => false,
    }
}

/// What the caller made of the session: the owner's user id and its session id, from the login.
pub struct Credentials {
    pub user_id: i32,
    pub session_id: String,
    pub instance_id: i32,
    /// Whether to say the login comes from the Unity client, as login.php's platform says.
    pub mini_client: bool,
    /// The ship's faction: 0 on a first login, the ship's after a jump to another server.
    pub faction_id: i32,
    /// In the game, a silence this long ends the connection (Reconnect after server silence);
    /// at most [`SILENCE`], which also holds before the ship is there.
    pub silence: Duration,
    /// The account's proxy: the game server is reached through it.
    pub proxy: Option<crate::proxy::Proxy>,
}

/// Where the game's messages go.
pub trait Events: Send + Sync {
    /// The ship arrived: the account is in the game. `None`: it's in the game destroyed, on the
    /// kill screen; the ship comes with the revive.
    fn ready(&self, ship: Option<&ShipInitializationCommand>);
    /// Every other message, from the login on, including those before the ship.
    fn message(&self, message: &Message);
    /// The message's raw body, before decoding, for recordings.
    fn frame(&self, payload: &[u8]);
    /// A move went to the server (the server never says where the hero flies; the game window
    /// viewer and the death replay are told this way).
    fn moved(&self, _move: &MoveRequest) {}
}

/// Tells `events` where a move sent to the server goes.
fn moved(events: &dyn Events, message: &Message) {
    if let Message::MoveRequest(m) = message {
        events.moved(m);
    }
}

/// Plays the connection to its end, sending what arrives on `outgoing` once in the game; the
/// [`Problem`] says why it ended.
pub async fn run(
    address: &str,
    credentials: &Credentials,
    events: &dyn Events,
    outgoing: mpsc::UnboundedReceiver<Message>,
) -> Problem {
    let silence = credentials.silence.min(SILENCE);
    let silence = if silence.is_zero() { SILENCE } else { silence };
    match inner(address, credentials, events, outgoing, KEEPALIVE, silence).await {
        Ok(()) => Problem::Closed,
        Err(problem) => problem,
    }
}

async fn inner(
    address: &str,
    credentials: &Credentials,
    events: &dyn Events,
    mut outgoing: mpsc::UnboundedReceiver<Message>,
    keepalive: Duration,
    silence_after: Duration,
) -> Result<(), Problem> {
    let connect = crate::proxy::connect(credentials.proxy.as_ref(), address);
    let stream = tokio::time::timeout(CONNECT_TIMEOUT, connect)
        .await
        .map_err(|_| Problem::Connect(io::Error::from(io::ErrorKind::TimedOut)))?
        .map_err(Problem::Connect)?;
    stream.set_nodelay(true).map_err(Problem::Connect)?;
    let (read, write) = stream.into_split();
    let mut game = Game {
        read,
        write,
        decoder: FrameDecoder::default(),
        encoder: FrameEncoder::default(),
        skipped: HashSet::new(),
    };

    game.send(&Message::VersionRequest(VersionRequest {
        version: PROTOCOL_HASH.to_owned(),
    }))
    .await?;

    let frame = game
        .next_within(HANDSHAKE_TIMEOUT, "version check", events)
        .await?;
    let command = match Message::decode(&frame).map_err(Problem::Protocol)? {
        Message::VersionCommand(command) => command,
        other => {
            return Err(Problem::Protocol(orbiter_protocol::Error::WrongId {
                expected: VersionCommand::ID,
                found: other.id(),
                what: "handshake",
            }));
        }
    };
    let VersionCommand { version, equal } = command;
    if !equal {
        return Err(Problem::Version {
            ours: PROTOCOL_HASH.to_owned(),
            theirs: version,
        });
    }

    game.send(&Message::LoginRequest(LoginRequest {
        userID: credentials.user_id,
        // As the client: 0 on the first login after login.php, the ship's `factionId` on a
        // login after a jump to another server.
        factionID: credentials.faction_id as i16,
        sessionID: credentials.session_id.clone(),
        // As the client, which always offers downstream compression here and from then on
        // unpacks what the server compresses.
        version: compression::CAPABILITY.to_owned(),
        instanceId: credentials.instance_id,
        isMiniClient: credentials.mini_client,
    }))
    .await?;
    game.decoder.offer_compression();

    // A turned-down login says so in a `LoginResponse`; an accepted one may not wait for it and
    // send the game straight away (a ship's visual modifiers, say). Either way the ship has to
    // come within the login timeout, however much else arrives first.
    let ship_by = tokio::time::Instant::now() + LOGIN_TIMEOUT;
    // A ship destroyed while away joins dead: the kill screen and a `ShipIsDestroyed` login, in
    // either order; the revive brings the ship.
    let (mut kill_screen, mut destroyed) = (false, false);
    loop {
        let wait = ship_by.saturating_duration_since(tokio::time::Instant::now());
        let frame = game
            .next_within(wait, "login with the ship", events)
            .await?;
        match game.decode(&frame) {
            Some(Message::ShipInitializationCommand(ship)) => {
                events.ready(Some(&ship));
                break;
            }
            Some(Message::LoginResponse(LoginResponse {
                status: LoginResponseStatus::ShipIsDestroyed,
            })) => destroyed = true,
            Some(Message::LoginResponse(LoginResponse { status }))
                if status != LoginResponseStatus::Success =>
            {
                return Err(Problem::Login(status));
            }
            Some(Message::LoginResponse(_)) => {}
            Some(other) => {
                kill_screen |= matches!(other, Message::KillScreenPostCommand(_));
                events.message(&other);
            }
            None => {}
        }
        if destroyed && kill_screen {
            events.ready(None);
            break;
        }
    }

    game.send(&Message::ReadyRequest(ReadyRequest {
        readyTypeStr: String::new(),
        readyType: ReadyMessage::MAP_LOADED_2D,
    }))
    .await?;
    game.send(&Message::ReadyRequest(ReadyRequest {
        readyTypeStr: String::new(),
        readyType: ReadyMessage::UI_READY,
    }))
    .await?;

    let mut keepalive = tokio::time::interval(keepalive);
    keepalive.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    keepalive.tick().await; // The first tick is immediate.
    // Reset only by what arrives, so sending keepalives doesn't hide a dead server.
    let silence = tokio::time::sleep(silence_after);
    // On the kill screen the server says nothing until the revive (seen live: a silence check
    // there logged in again and again), so silence counts only with the ship on the map.
    let mut dead = destroyed && kill_screen;
    tokio::pin!(silence);
    let mut moved_at: Option<tokio::time::Instant> = None;
    let mut held_move: Option<Message> = None;
    // Asked to log out, and not taken back.
    let mut logging_out = false;
    let move_due = tokio::time::sleep(Duration::ZERO);
    tokio::pin!(move_due);
    loop {
        tokio::select! {
            _ = keepalive.tick() => {
                game.send(&Message::KeepAlive(Default::default())).await?;
            }
            () = &mut silence, if !dead => return Err(Problem::Silent(silence_after)),
            // The sender going away is the caller ending the connection, which aborts it anyway.
            Some(message) = outgoing.recv() => {
                let now = tokio::time::Instant::now();
                let due = moved_at.map_or(now, |at| at + MOVE_GAP);
                // The kill screen's answer carries this session's login.
                let mut message = message;
                if let Message::KillScreenRepairRequest(revive) = &mut message
                    && let Some(login) = revive.requestModule.as_mut()
                {
                    login.sessionID = credentials.session_id.clone();
                    // Joined dead, the world has no hero to say who: the login's own.
                    if login.userID == 0 {
                        login.userID = credentials.user_id;
                        login.factionID = credentials.faction_id as i16;
                    }
                }
                // So does a config switch (`S|CFG|<n>|<user>|<session>`).
                if let Message::LegacyModule(legacy) = &mut message
                    && legacy.message.starts_with("S|CFG|")
                    && legacy.message.ends_with('|')
                {
                    legacy.message.push_str(&credentials.session_id);
                }
                if matches!(&message, Message::UIButtonTriggerRequest(b) if b.itemId == "logout") {
                    logging_out = true;
                } else if matches!(message, Message::LogoutCancelRequest(_)) {
                    logging_out = false;
                }
                if !matches!(message, Message::MoveRequest(_)) {
                    game.send(&message).await?;
                } else if due <= now {
                    game.send(&message).await?;
                    moved(events, &message);
                    moved_at = Some(now);
                } else {
                    held_move = Some(message);
                    move_due.as_mut().reset(due);
                }
            }
            () = &mut move_due, if held_move.is_some() => {
                if let Some(message) = held_move.take() {
                    game.send(&message).await?;
                    moved(events, &message);
                    moved_at = Some(tokio::time::Instant::now());
                }
            }
            frame = game.next_frame(events) => {
                let frame = frame?;
                silence.as_mut().reset(tokio::time::Instant::now() + silence_after);
                if let Some(message) = game.decode(&frame) {
                    if logging_out && logged_out(&message) {
                        return Err(Problem::LoggedOut);
                    }
                    // After a jump the ship arrives anew; the client loads the map scene again
                    // and says so (`SceneChangeTo("Map")`, then `SendMapLoadedRequest`).
                    match &message {
                        Message::KillScreenPostCommand(_) => dead = true,
                        Message::ShipInitializationCommand(_) => dead = false,
                        _ => {}
                    }
                    if matches!(message, Message::ShipInitializationCommand(_)) {
                        game.send(&Message::ReadyRequest(ReadyRequest {
                            readyTypeStr: String::new(),
                            readyType: ReadyMessage::MAP_LOADED_2D,
                        }))
                        .await?;
                    }
                    if matches!(&message, Message::LegacyModule(l) if l.message == "0|KIK") {
                        events.message(&message);
                        return Err(Problem::Kicked);
                    }
                    // The next map is on another server: close this channel, let it drain, and join
                    // that map's server.
                    if let Some(map) = server_change(&message) {
                        game.send(&Message::ChannelCloseRequest(ChannelCloseRequest { close: true }))
                            .await?;
                        events.message(&message);
                        tokio::time::sleep(CHANNEL_CLOSE_DRAIN).await;
                        return Err(Problem::ServerChange(map));
                    }
                    events.message(&message);
                }
            }
        }
    }
}

/// A joined connection: reads frames, writes frames.
struct Game {
    read: OwnedReadHalf,
    write: OwnedWriteHalf,
    decoder: FrameDecoder,
    encoder: FrameEncoder,
    /// Message ids that didn't decode, each logged once.
    skipped: HashSet<u16>,
}

impl Game {
    async fn write(&mut self, bytes: &[u8]) -> Result<(), Problem> {
        self.write.write_all(bytes).await.map_err(Problem::Write)
    }

    async fn send(&mut self, message: &Message) -> Result<(), Problem> {
        let frame = self.encoder.frame(message);
        self.write(&frame).await
    }

    /// The next frame, or [`Problem::NoAnswer`] for `step` if none arrives within `wait`.
    async fn next_within(
        &mut self,
        wait: Duration,
        step: &'static str,
        events: &dyn Events,
    ) -> Result<Vec<u8>, Problem> {
        tokio::time::timeout(wait, self.next_frame(events))
            .await
            .map_err(|_| Problem::NoAnswer(step))?
    }

    /// The message in `frame`, or `None` (logged once per id) if it doesn't decode.
    fn decode(&mut self, frame: &[u8]) -> Option<Message> {
        match Message::decode(frame) {
            Ok(message) => Some(message),
            Err(e) => {
                let id = frame
                    .get(..2)
                    .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
                if self.skipped.insert(id) {
                    tracing::warn!(
                        "connection: skipping game message {id}, which doesn't decode: {e}"
                    );
                }
                None
            }
        }
    }

    /// The next frame's body, offered to [`Events::frame`] first. Cancel-safe: a partial frame
    /// stays in the decoder.
    async fn next_frame(&mut self, events: &dyn Events) -> Result<Vec<u8>, Problem> {
        loop {
            if let Some(payload) = self.decoder.next_body().map_err(Problem::Protocol)? {
                events.frame(&payload);
                return Ok(payload);
            }
            let read = self
                .read
                .read_buf(self.decoder.buf_mut())
                .await
                .map_err(Problem::Read)?;
            if read == 0 {
                return Err(Problem::Closed);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::future::Future;
    use std::pin::Pin;
    use std::sync::Mutex;

    use super::*;
    use orbiter_protocol::{
        JumpInitiatedCommand, JumpToServerCommand, LegacyModule, LoginResponse, MoveRequest,
        ReloginCommand, ShipDeselectionCommand, VersionCommand,
    };

    use tokio::net::TcpStream;

    /// Stands in for the game server; answers and records in order.
    struct Server {
        socket: TcpStream,
        decoder: FrameDecoder,
        encoder: FrameEncoder,
    }

    impl Server {
        async fn accept(listener: &tokio::net::TcpListener) -> Self {
            let (socket, _) = listener.accept().await.unwrap();
            let mut this = Self {
                socket,
                decoder: FrameDecoder::default(),
                encoder: FrameEncoder::following(),
            };
            // The first frame's length has a leading zero byte.
            let mut zero = [1];
            this.socket.read_exact(&mut zero).await.unwrap();
            assert_eq!(zero[0], 0);
            this
        }

        async fn read(&mut self) -> Message {
            loop {
                if let Some(message) = self.decoder.next_message().unwrap() {
                    return message;
                }
                if self.socket.read_buf(self.decoder.buf_mut()).await.unwrap() == 0 {
                    panic!("client closed");
                }
            }
        }

        async fn send(&mut self, message: Message) {
            let frame = self.encoder.frame(&message);
            self.socket.write_all(&frame).await.unwrap();
        }
    }

    #[derive(Default)]
    struct Got {
        ship: Mutex<Option<ShipInitializationCommand>>,
        frames: Mutex<Vec<Vec<u8>>>,
        messages: Mutex<Vec<&'static str>>,
    }

    impl Events for Got {
        fn ready(&self, ship: Option<&ShipInitializationCommand>) {
            *self.ship.lock().unwrap() = ship.cloned();
        }

        fn message(&self, message: &Message) {
            // A revive brings the ship as the game's message, as on the map.
            if let Message::ShipInitializationCommand(ship) = message {
                *self.ship.lock().unwrap() = Some(ship.clone());
            }
            self.messages.lock().unwrap().push(message.name());
        }

        fn frame(&self, payload: &[u8]) {
            self.frames.lock().unwrap().push(payload.to_vec());
        }
    }

    fn credentials() -> Credentials {
        Credentials {
            user_id: 42,
            session_id: "session".into(),
            instance_id: 3,
            mini_client: true,
            faction_id: 0,
            silence: SILENCE,
            proxy: None,
        }
    }

    type Handler = for<'a> fn(&'a mut Server) -> Pin<Box<dyn Future<Output = ()> + Send + 'a>>;

    /// Runs a connection against `handler` and gives back what `run` said. `MoveRequest`s to 1/2,
    /// 3/4 and 5/6 are waiting to go out from the start.
    async fn play(handler: Handler) -> (Problem, std::sync::Arc<Got>) {
        let moves = [(1, 2), (3, 4), (5, 6)].map(|(x, y)| {
            Message::MoveRequest(MoveRequest {
                targetX: x,
                targetY: y,
                ..Default::default()
            })
        });
        play_sending(handler, &moves).await
    }

    /// [`play`], with `queued` waiting to go out from the start.
    async fn play_sending(handler: Handler, queued: &[Message]) -> (Problem, std::sync::Arc<Got>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        tokio::spawn(async move {
            let mut server = Server::accept(&listener).await;
            handler(&mut server).await;
        });
        let got = std::sync::Arc::new(Got::default());
        let events = std::sync::Arc::clone(&got);
        let (send, outgoing) = mpsc::unbounded_channel();
        for message in queued {
            send.send(message.clone()).unwrap();
        }
        let problem = tokio::time::timeout(
            Duration::from_secs(10),
            inner(
                &address,
                &credentials(),
                events.as_ref(),
                outgoing,
                Duration::from_millis(100),
                Duration::from_millis(500),
            ),
        )
        .await
        .expect("the connection never ended");
        let problem = problem.err().unwrap_or(Problem::Closed);
        assert_eq!(
            got.ship.lock().unwrap().is_some(),
            matches!(
                problem,
                Problem::Closed
                    | Problem::Silent(_)
                    | Problem::LoggedOut
                    | Problem::ServerChange(_)
            ),
            "{problem}"
        );
        (problem, got)
    }

    #[tokio::test]
    async fn plays_the_handshake_login_and_keepalive() {
        let (problem, got) = play(|server| {
            Box::pin(async move {
                assert!(matches!(server.read().await, Message::VersionRequest(_)));
                server
                    .send(Message::VersionCommand(VersionCommand {
                        version: PROTOCOL_HASH.into(),
                        equal: true,
                    }))
                    .await;
                match server.read().await {
                    Message::LoginRequest(login) => {
                        assert_eq!(login.userID, 42);
                        assert_eq!(login.sessionID, "session");
                        assert_eq!(login.instanceId, 3);
                        assert!(login.isMiniClient);
                        assert_eq!(login.factionID, 0);
                        assert_eq!(login.version, compression::CAPABILITY);
                    }
                    other => panic!("not a login: {}", other.name()),
                }
                // The server may send the game before its answer to the login.
                server
                    .send(Message::VisualModifierCommand(Default::default()))
                    .await;
                server
                    .send(Message::LoginResponse(LoginResponse {
                        status: LoginResponseStatus::Success,
                    }))
                    .await;
                // Whatever comes before the ship isn't lost.
                server
                    .send(Message::ShipCreateCommand(Default::default()))
                    .await;
                server
                    .send(Message::ShipInitializationCommand(Default::default()))
                    .await;
                for ready in [ReadyMessage::MAP_LOADED_2D, ReadyMessage::UI_READY] {
                    match server.read().await {
                        Message::ReadyRequest(request) => assert_eq!(request.readyType, ready),
                        other => panic!("not a ready: {}", other.name()),
                    }
                }
                // What the caller sends goes out once in the game; moves at most every 200 ms,
                // the latest of those asked for meanwhile.
                let mut moves = Vec::new();
                while moves.len() < 2 {
                    match server.read().await {
                        Message::MoveRequest(r) => moves.push((r.targetX, r.targetY)),
                        Message::KeepAlive(_) => {}
                        other => panic!("not a move: {}", other.name()),
                    }
                }
                assert_eq!(moves, [(1, 2), (5, 6)]);
                // In the game, a message that doesn't decode is skipped, not the end.
                server
                    .socket
                    .write_all(&[0, 0, 2, 0xff, 0xfe])
                    .await
                    .unwrap();
                server
                    .send(Message::ShipRemoveCommand(Default::default()))
                    .await;
                assert!(matches!(server.read().await, Message::KeepAlive(_)));
                // Dropping the socket ends the connection.
            })
        })
        .await;
        assert!(matches!(problem, Problem::Closed), "{problem}");
        assert_eq!(
            *got.messages.lock().unwrap(),
            [
                Message::VisualModifierCommand(Default::default()).name(),
                Message::ShipCreateCommand(Default::default()).name(),
                Message::ShipRemoveCommand(Default::default()).name(),
            ]
        );
        // Every server frame is offered raw for recordings.
        let frames = got.frames.lock().unwrap();
        assert!(
            frames.iter().any(|f| Message::decode(f)
                == Ok(Message::VersionCommand(VersionCommand {
                    version: PROTOCOL_HASH.into(),
                    equal: true,
                }))),
            "no version command frame"
        );
    }

    #[tokio::test]
    async fn a_server_that_goes_quiet_is_dropped_despite_keepalives() {
        let (problem, _got) = play(|server| {
            Box::pin(async move {
                server.read().await;
                server
                    .send(Message::VersionCommand(VersionCommand {
                        version: PROTOCOL_HASH.into(),
                        equal: true,
                    }))
                    .await;
                server.read().await;
                server
                    .send(Message::LoginResponse(LoginResponse {
                        status: LoginResponseStatus::Success,
                    }))
                    .await;
                server
                    .send(Message::ShipInitializationCommand(Default::default()))
                    .await;
                // Read the readies and keepalives, answer nothing.
                loop {
                    server.read().await;
                }
            })
        })
        .await;
        assert!(matches!(problem, Problem::Silent(_)), "{problem}");
    }

    #[tokio::test]
    async fn the_kill_screen_may_stay_quiet() {
        let started = tokio::time::Instant::now();
        let (problem, _got) = play(|server| {
            Box::pin(async move {
                server.read().await;
                server
                    .send(Message::VersionCommand(VersionCommand {
                        version: PROTOCOL_HASH.into(),
                        equal: true,
                    }))
                    .await;
                server.read().await;
                // Joined dead: nothing more from the server for four silences...
                server
                    .send(Message::LoginResponse(LoginResponse {
                        status: LoginResponseStatus::ShipIsDestroyed,
                    }))
                    .await;
                server
                    .send(Message::KillScreenPostCommand(Default::default()))
                    .await;
                let quiet = tokio::time::sleep(Duration::from_millis(2_000));
                tokio::pin!(quiet);
                loop {
                    tokio::select! {
                        () = &mut quiet => break,
                        _ = server.read() => {}
                    }
                }
                // ...then the revive, and silence counts again.
                server
                    .send(Message::ShipInitializationCommand(Default::default()))
                    .await;
                loop {
                    server.read().await;
                }
            })
        })
        .await;
        assert!(matches!(problem, Problem::Silent(_)), "{problem}");
        assert!(started.elapsed() >= Duration::from_millis(2_000));
    }

    #[tokio::test]
    async fn a_connection_reset_reads_as_broken_not_unreachable() {
        let (problem, _got) = play(|server| {
            Box::pin(async move {
                server.read().await;
                server.socket.set_zero_linger().unwrap();
            })
        })
        .await;
        assert!(matches!(problem, Problem::Read(_)), "{problem}");
    }

    #[tokio::test]
    async fn a_version_mismatch_stops_before_the_login() {
        let (problem, _got) = play(|server| {
            Box::pin(async move {
                server.read().await;
                server
                    .send(Message::VersionCommand(VersionCommand {
                        version: "ffffffffffffffffffffffffffffffff".into(),
                        equal: false,
                    }))
                    .await;
            })
        })
        .await;
        assert!(
            matches!(&problem, Problem::Version { ours, theirs }
                if ours == PROTOCOL_HASH && theirs.len() == 32),
            "{problem}"
        );
    }

    #[tokio::test]
    async fn logs_out_as_the_client_does() {
        let (problem, _got) = play_sending(
            |server| {
                Box::pin(async move {
                    server.read().await;
                    server
                        .send(Message::VersionCommand(VersionCommand {
                            version: PROTOCOL_HASH.into(),
                            equal: true,
                        }))
                        .await;
                    server.read().await;
                    server
                        .send(Message::ShipInitializationCommand(Default::default()))
                        .await;
                    // The logout button; a logout done the connection ends with.
                    loop {
                        match server.read().await {
                            Message::UIButtonTriggerRequest(r) => {
                                assert_eq!(r.itemId, "logout");
                                break;
                            }
                            Message::ReadyRequest(_) | Message::KeepAlive(_) => {}
                            other => panic!("not a logout: {}", other.name()),
                        }
                    }
                    server
                        .send(Message::LegacyModule(LegacyModule {
                            message: "0|l".into(),
                        }))
                        .await;
                    tokio::time::sleep(Duration::from_millis(200)).await;
                })
            },
            &[logout_request()],
        )
        .await;
        assert!(matches!(problem, Problem::LoggedOut), "{problem}");
    }

    #[tokio::test]
    async fn jumps_on_this_server_and_to_another() {
        let (problem, _got) = play_sending(
            |server| {
                Box::pin(async move {
                    server.read().await;
                    server
                        .send(Message::VersionCommand(VersionCommand {
                            version: PROTOCOL_HASH.into(),
                            equal: true,
                        }))
                        .await;
                    server.read().await;
                    server
                        .send(Message::ShipInitializationCommand(Default::default()))
                        .await;
                    for want in [ReadyMessage::MAP_LOADED_2D, ReadyMessage::UI_READY] {
                        assert_eq!(read_ready(server).await, want);
                    }
                    // A jump here: the ship arrives anew, and the map is loaded again.
                    server
                        .send(Message::ShipInitializationCommand(Default::default()))
                        .await;
                    assert_eq!(read_ready(server).await, ReadyMessage::MAP_LOADED_2D);
                    // Then to another server: the client closes this channel.
                    server
                        .send(Message::LegacyModule(LegacyModule {
                            message: "0|i|5".into(),
                        }))
                        .await;
                    loop {
                        match server.read().await {
                            Message::ChannelCloseRequest(r) => {
                                assert!(r.close);
                                break;
                            }
                            Message::KeepAlive(_) => {}
                            other => panic!("not a channel close: {}", other.name()),
                        }
                    }
                    tokio::time::sleep(Duration::from_millis(200)).await;
                })
            },
            &[],
        )
        .await;
        assert!(matches!(problem, Problem::ServerChange(5)), "{problem}");
    }

    #[tokio::test]
    async fn a_relogin_moves_to_the_other_server() {
        // As recorded jumping from 2-3 to 2-2: the server says the map is elsewhere and closes.
        let (problem, _got) = play_sending(
            |server| {
                Box::pin(async move {
                    server.read().await;
                    server
                        .send(Message::VersionCommand(VersionCommand {
                            version: PROTOCOL_HASH.into(),
                            equal: true,
                        }))
                        .await;
                    server.read().await;
                    server
                        .send(Message::ShipInitializationCommand(Default::default()))
                        .await;
                    for message in [
                        Message::JumpInitiatedCommand(JumpInitiatedCommand {
                            mapId: 6,
                            gateId: 150000176,
                        }),
                        Message::JumpToServerCommand(JumpToServerCommand {}),
                        Message::ReloginCommand(ReloginCommand {
                            delayInMillis: 0,
                            mapID: 6,
                        }),
                        Message::ShipDeselectionCommand(ShipDeselectionCommand {}),
                    ] {
                        server.send(message).await;
                    }
                    loop {
                        match server.read().await {
                            Message::ChannelCloseRequest(r) => {
                                assert!(r.close);
                                break;
                            }
                            Message::ReadyRequest(_) | Message::KeepAlive(_) => {}
                            other => panic!("not a channel close: {}", other.name()),
                        }
                    }
                    // Then the server closes; the change is known by now.
                })
            },
            &[],
        )
        .await;
        assert!(matches!(problem, Problem::ServerChange(6)), "{problem}");
    }

    /// The next `ReadyRequest`'s type, past keepalives.
    async fn read_ready(server: &mut Server) -> ReadyMessage {
        loop {
            match server.read().await {
                Message::ReadyRequest(r) => return r.readyType,
                Message::KeepAlive(_) => {}
                other => panic!("not a ready: {}", other.name()),
            }
        }
    }

    #[tokio::test]
    async fn a_refused_login_is_reported() {
        let (problem, _got) = play(|server| {
            Box::pin(async move {
                server.read().await;
                server
                    .send(Message::VersionCommand(VersionCommand {
                        version: PROTOCOL_HASH.into(),
                        equal: true,
                    }))
                    .await;
                server.read().await;
                server
                    .send(Message::LoginResponse(LoginResponse {
                        status: LoginResponseStatus::InvalidSessionId,
                    }))
                    .await;
                tokio::time::sleep(Duration::from_millis(100)).await;
            })
        })
        .await;
        assert!(
            matches!(
                problem,
                Problem::Login(LoginResponseStatus::InvalidSessionId)
            ),
            "{problem}"
        );
    }

    #[tokio::test]
    async fn junk_for_a_handshake_ends_the_connection() {
        let (problem, _got) = play(|server| {
            Box::pin(async move {
                server.read().await;
                // An id no message has, where the version command belongs.
                server
                    .socket
                    .write_all(&[0, 0, 2, 0xff, 0xfe])
                    .await
                    .unwrap();
                tokio::time::sleep(Duration::from_millis(200)).await;
            })
        })
        .await;
        assert!(
            matches!(
                problem,
                Problem::Protocol(orbiter_protocol::Error::UnknownId(0xfffe))
            ),
            "{problem}"
        );
    }
}
