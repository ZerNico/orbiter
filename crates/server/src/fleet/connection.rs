//! An account in the game: the connection's [`GameEvents`] (its world, its way to the server and
//! the UI's view of it), and the bot's task ticking the profile's module on it.

use std::fs::File;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use tokio::sync::mpsc;

use super::{Account, Connection, Fleet, HoldWhy, Live, State, Status, files, find_loadout};
use crate::AbortOnDrop;
use crate::api::{GameDetails, GameView, LoadoutTemplate, Profile, RotationPlan};
use crate::clock::unix_ms;
use crate::game::{self, Credentials, Events};
use crate::login::GameSession;

/// The repair bot on the item bar.
pub(super) const REPAIR_BOT: &str = "equipment_extra_repbot_rep";

/// How often the bot thinks in the game: 60 times a second.
pub(super) const BOT_TICK: Duration = Duration::from_micros(16_667);

/// How often it looks while not in the game.
pub(super) const BOT_IDLE_TICK: Duration = Duration::from_millis(250);

/// Takes the account's posts off the hub once its bot's task ends, however that ends: stopped,
/// paused, crashed, or the account closed or removed (see [`game::hub::Hub::leave`]). Part of the
/// task's future, so it's dropped with it, inside the task (which tokio identifies then).
struct OffHub {
    fleet: std::sync::Weak<Fleet>,
    id: String,
}

impl Drop for OffHub {
    fn drop(&mut self) {
        if let Some(fleet) = self.fleet.upgrade() {
            fleet.bot_ended(&self.id, tokio::task::try_id());
        }
    }
}

/// What a bot tick plays with (see [`Fleet::bot_game`]).
pub(super) struct BotGame {
    pub(super) events: Arc<GameEvents>,
    /// The account's name and its profile's.
    pub(super) account: String,
    pub(super) profile_name: String,
    pub(super) profile: Profile,
    /// The library's template the profile's Auto Loadout names.
    pub(super) loadout: Option<LoadoutTemplate>,
    /// The library's template Palladium's sell ship wears.
    pub(super) sell_loadout: Option<LoadoutTemplate>,
    pub(super) rotation: game::behaviours::rotation::Setup,
    pub(super) atlas: Arc<game::atlas::Atlas>,
    pub(super) logging_out: bool,
    /// Logging out where the ship stands, for a hangar switch that asked so.
    pub(super) logout_here: bool,
    /// Running, not only ticking for a jump asked for on the map by hand.
    pub(super) running: bool,
    /// The connection's number, to tell it from a later one.
    pub(super) connection: u64,
    /// The hub, as this account sees it.
    pub(super) hub: game::hub::View,
    /// Its part in a fleet's group.
    pub(super) pact: Option<game::behaviours::group::PactRole>,
}

/// How often the UI hears about a moving hero; more than this isn't worth a repaint.
pub(super) const GAME_PUSH: Duration = Duration::from_millis(250);

/// Where the game's log lines go, as the profile has it: the account's log, its own file (named
/// by the account).
#[derive(Clone)]
pub(super) struct GameLogTo {
    pub(super) account_log: bool,
    pub(super) file: bool,
    pub(super) account: String,
}

/// Folds the game's messages into the world; [`GameEvents::push_changes`] tells the UI.
pub(super) struct GameEvents {
    /// Weak, so a live connection doesn't keep a closed fleet around.
    pub(super) fleet: std::sync::Weak<Fleet>,
    /// Messages to send to the game server.
    pub(super) send: mpsc::UnboundedSender<orbiter_protocol::Message>,
    pub(super) id: String,
    /// Which connection this is, for [`State::is_current`].
    pub(super) connection: u64,
    pub(super) world: Mutex<game::world::World>,
    /// When the account's first connection started: the world's, the bot's and the recording's
    /// clock.
    pub(super) started: Instant,
    /// The account's session stats, which every message adds to.
    pub(super) stats: Arc<Mutex<game::stats::Stats>>,
    /// The world changed since the UI last heard.
    pub(super) changed: AtomicBool,
    /// The game's events, as they're logged.
    pub(super) event_log: Mutex<game::event_log::EventLog>,
    pub(super) game_log: Mutex<GameLogTo>,
    /// Dropped after the first failed write, so a full disk is reported once.
    pub(super) record: Mutex<Option<File>>,
    /// The frames for a death replay.
    pub(super) ring: Mutex<crate::replay::FrameRing>,
    /// The game window's viewer, which sees every frame.
    pub(super) viewer: Option<Arc<game::viewer::Viewer>>,
    /// The box types, and NPCs by map (`npc:<name>:<map>`), this connection told the fleet about.
    pub(super) told: Mutex<std::collections::HashSet<String>>,
}

impl game::chat::GameLink for GameEvents {
    fn with_world<R>(&self, f: impl FnOnce(&mut game::world::World, game::world::Ms) -> R) -> R {
        // The chat isn't in the pushed view: the page reads it.
        let now = self.now();
        f(&mut self.world(), now)
    }

    fn send_game(&self, message: orbiter_protocol::Message) {
        self.send_all([message]);
    }
}

impl GameEvents {
    /// Something in the view changed: pushed at the next push.
    pub(super) fn touch(&self) {
        self.changed.store(true, Ordering::Relaxed);
    }

    /// Sends `messages` to the game server.
    pub(super) fn send_all(&self, messages: impl IntoIterator<Item = orbiter_protocol::Message>) {
        for message in messages {
            self.stats.lock().unwrap().sent(&message, unix_ms());
            // A closed channel means the connection is ending, which will say so itself.
            let _ = self.send.send(message);
        }
    }

    /// The world, even after a panic while it was held: it's only ever left mid-update by a
    /// bug, and the next message puts it right.
    pub(super) fn world(&self) -> std::sync::MutexGuard<'_, game::world::World> {
        self.world
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Milliseconds since the connection started.
    pub(super) fn now(&self) -> game::world::Ms {
        self.started.elapsed().as_millis() as game::world::Ms
    }

    /// The game's log lines: in the account's log, its own file, both or neither.
    pub(super) fn game_log(&self, lines: impl IntoIterator<Item = String>) {
        let to = self.game_log.lock().unwrap().clone();
        for line in lines {
            if to.account_log {
                tracing::info!(account = %self.id, "{line}");
            }
            if to.file
                && let Some(fleet) = self.fleet.upgrade()
            {
                fleet.log_side(&to.account, "game", &line);
            }
        }
    }

    pub(super) fn push(&self) {
        let now = self.now();
        let (view, details) = {
            let world = self.world();
            (world.view(now), world.details(now))
        };
        if let Some(view) = view
            && let Some(fleet) = self.fleet.upgrade()
        {
            fleet.game_state(&self.id, self.connection, view, details);
        }
    }

    /// Sends the world to the UI at most every [`GAME_PUSH`], when it changed or something on it
    /// is moving; runs forever.
    pub(super) async fn push_changes(&self) {
        let mut tick = tokio::time::interval(GAME_PUSH);
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tick.tick().await;
            let rewards = self.event_log.lock().unwrap().tick(self.now());
            if let Some(line) = &rewards {
                self.world().note_log(line.clone(), self.now());
                self.touch();
            }
            self.game_log(rewards);
            let moving = self.world().moving(self.now());
            if self.changed.swap(false, Ordering::Relaxed) || moving {
                self.push();
            }
        }
    }
}

impl Events for GameEvents {
    fn ready(&self, ship: Option<&orbiter_protocol::ShipInitializationCommand>) {
        if let Some(ship) = ship {
            self.ring.lock().unwrap().ship();
            self.world().apply(
                &orbiter_protocol::Message::ShipInitializationCommand(ship.clone()),
                self.now(),
            );
        }
        if let Some(fleet) = self.fleet.upgrade() {
            fleet.in_game(&self.id, self.connection);
        }
        self.changed.store(false, Ordering::Relaxed);
        self.push();
    }

    fn message(&self, message: &orbiter_protocol::Message) {
        if let orbiter_protocol::Message::ShipInitializationCommand(_) = message {
            self.ring.lock().unwrap().ship();
        }
        let (learned, events, clan, schedule) = {
            let mut world = self.world();
            let now = self.now();
            let clan_read = world.clan.read_stamp();
            // Read against the world before the message: the box taken is still in it.
            let unix = unix_ms();
            let mut stats = self.stats.lock().unwrap();
            stats.apply(&world, message, unix);
            let events = self.event_log.lock().unwrap().apply(&world, message, now);
            world.apply(message, now);
            stats.seen(&world, message, unix);
            drop(stats);
            for line in &events {
                world.note_log(line.clone(), now);
            }
            // Read anew or out of the clan: saved, so a restart shows it at once.
            let clan = (world.clan.read_stamp() != clan_read)
                .then(|| world.clan.saved(world.chat.wall_zero));
            let schedule = std::mem::take(&mut world.schedule_log);
            (std::mem::take(&mut world.learned), events, clan, schedule)
        };
        // The running events schedule, in the account log.
        for line in schedule {
            tracing::info!(account = %self.id, "{line}");
        }
        if let Some(clan) = clan
            && let Some(fleet) = self.fleet.upgrade()
        {
            fleet.save_clan(&self.id, clan.as_ref());
        }
        self.game_log(events);
        if !learned.is_empty()
            && let Some(fleet) = self.fleet.upgrade()
        {
            fleet.learn_gates(learned);
        }
        let box_type = match message {
            orbiter_protocol::Message::AddBoxCommand(found) => Some(found.boxType.clone()),
            // Ores are rows of the box table too.
            orbiter_protocol::Message::AddOreCommand(ore) => {
                Some(game::world::ore_name(ore.oreType.as_deref()))
            }
            _ => None,
        };
        if let Some(box_type) = box_type
            && self.told.lock().unwrap().insert(box_type.clone())
            && let Some(fleet) = self.fleet.upgrade()
        {
            fleet.saw_box_type(&box_type);
        }
        if let orbiter_protocol::Message::ShipCreateCommand(ship) = message
            && ship.npc
        {
            let map = self.world().map_id;
            let seen = format!("npc:{}:{}", ship.userName, map.unwrap_or(0));
            if self.told.lock().unwrap().insert(seen)
                && let Some(fleet) = self.fleet.upgrade()
            {
                fleet.saw_npc(&ship.userName, map);
            }
        }
        self.touch();
    }

    fn moved(&self, request: &orbiter_protocol::MoveRequest) {
        if let Some(viewer) = &self.viewer {
            viewer.hero_moved((request.targetX, request.targetY));
        }
        // The death replay flies the hero as the bot did: the server never says where to.
        let body = orbiter_protocol::Message::MoveRequest(request.clone()).encode();
        self.ring.lock().unwrap().push(self.now() as u32, &body);
    }

    fn frame(&self, payload: &[u8]) {
        if let Some(viewer) = &self.viewer {
            viewer.push(payload);
        }
        self.ring.lock().unwrap().push(self.now() as u32, payload);
        let mut record = self.record.lock().unwrap();
        if let Some(file) = record.as_mut()
            && let Err(e) = crate::replay::write_frame(file, self.now() as u32, payload)
        {
            tracing::warn!(account = %self.id, "recording stopped: {e}");
            *record = None;
        }
    }
}

/// One bot tick on the account's world: the messages to send, and whether the logout is overdue.
pub(super) fn tick_once(
    crew: &mut game::bot::Crew,
    module: &mut Box<dyn game::bot::Module>,
    logout: &mut Option<game::behaviours::logout::Logout>,
    play: &BotGame,
    now: game::world::Ms,
) -> (Vec<orbiter_protocol::Message>, bool) {
    let world = &mut play.events.world();
    game::bot::hub_tick(crew, module.as_ref(), world, &play.profile, now);
    // A captcha has the ship before a logout or with the bot stopped too; running, the bot's
    // tick has it first.
    if (play.logging_out || !play.running)
        && let Some(sent) = game::bot::captcha_tick(crew, world, &play.profile, now)
    {
        return (sent, false);
    }
    match logout.as_mut() {
        Some(logout) => game::bot::logout_tick(crew, logout, world, &play.profile, now),
        None if play.logging_out => {
            let logout = logout.insert(game::behaviours::logout::Logout::new(play.logout_here));
            game::bot::logout_tick(crew, logout, world, &play.profile, now)
        }
        // Stopped: a jump asked for on the map by hand, Custom Events' rules
        // with "Keep firing while paused", and the PvP Helper with "Attack while
        // the bot is paused".
        None if !play.running => {
            let mut sent = game::bot::manual_tick(
                crew,
                world,
                &play.profile,
                &play.atlas,
                (now, play.rotation.local),
            );
            let helper = &play.profile.behaviours.pvp_helper;
            if helper.enabled && helper.attack_with_bot_paused {
                sent.extend(game::bot::pvp_helper_paused_tick(
                    crew,
                    world,
                    &play.profile,
                    now,
                ));
            }
            let events = &play.profile.behaviours.custom_events;
            if events.enabled && events.run_while_paused {
                sent.extend(game::bot::paused_tick(
                    crew,
                    world,
                    (&play.profile, &play.profile_name),
                    now,
                ));
            }
            (sent, false)
        }
        None => {
            // Palladium's sell ship wears its own template, if one's set.
            let on_sell = play.profile.module == crate::api::ModuleKind::Palladium
                && (game::modules::palladium::role(world, &play.profile, now))
                    == game::modules::palladium::Role::Sell;
            let loadout = match &play.sell_loadout {
                Some(sell) if on_sell => Some(sell),
                _ => play.loadout.as_ref(),
            };
            let sent = game::bot::tick(
                crew,
                module.as_mut(),
                world,
                (&play.profile, &play.profile_name),
                loadout,
                &play.rotation,
                &play.atlas,
                now,
            );
            (sent, false)
        }
    }
}

impl Fleet {
    /// Starts the game connection for a signed-in account; Online only once the ship is there.
    pub(super) fn join(
        self: &Arc<Self>,
        account: &Account,
        session: &GameSession,
        live: &mut Live,
        silence: Duration,
        switch_blocked: Option<Instant>,
    ) {
        let Ok(user_id) = session.user_id.parse::<i32>() else {
            live.stop_bot();
            live.status = Status::Offline;
            live.problem = Some(format!("The login returned user id {:?}", session.user_id));
            return;
        };
        let address = session.map_server.clone();
        let credentials = Credentials {
            user_id,
            session_id: session.session_id.clone(),
            instance_id: session.instance_id,
            mini_client: session.mini_client,
            faction_id: live.faction,
            silence,
            proxy: account.route(),
        };
        let number = self.connections.fetch_add(1, Ordering::Relaxed);
        live.drop_connection();
        let (send, outgoing) = mpsc::unbounded_channel();
        // The game window's journal starts with the connection, once NaNaClient is set up.
        let viewer = (self.desktop && !self.nana.lock().unwrap().path.is_empty()).then(|| {
            let mut viewers = self.viewers.lock().unwrap();
            let viewer = viewers
                .entry(account.id.clone())
                .or_insert_with(|| Arc::new(game::viewer::Viewer::new(&account.id)));
            viewer.reset(send.clone());
            Arc::clone(viewer)
        });
        let started = *live.clock.get_or_insert_with(Instant::now);
        // The epoch ms at the connection's time 0, for the chat's lines.
        let wall_zero = unix_ms() - started.elapsed().as_millis() as i64;
        let language =
            (live.session.as_ref()).map_or("en", |(server, _)| game::chat::language_for(server));
        let events = Arc::new(GameEvents {
            fleet: Arc::downgrade(self),
            viewer,
            send,
            id: account.id.clone(),
            connection: number,
            world: Mutex::new(game::world::World {
                hangar: session.active_hangar(),
                hangars: (session.hangars.iter())
                    .map(|h| (h.id, h.ship.clone()))
                    .collect(),
                hangar_blocked_until: switch_blocked.map(|until| {
                    until.saturating_duration_since(started).as_millis() as game::world::Ms
                }),
                ranges: self.ranges(&account.id),
                bl_times: self.bl_times(&account.id),
                paid_rerolls: self.paid_rerolls(&account.id),
                clan_paid: self.clan_paid(&account.id),
                chat: game::chat::Chat::new(session.instance_id, language, wall_zero),
                ..Default::default()
            }),
            started,
            stats: Arc::clone(&live.stats),
            changed: AtomicBool::new(false),
            event_log: Mutex::default(),
            game_log: Mutex::new(GameLogTo {
                account_log: true,
                file: false,
                account: String::new(),
            }),
            told: Mutex::default(),
            ring: Mutex::default(),
            record: Mutex::new(
                account
                    .options
                    .record
                    .then(|| files::recording(&self.data, &account.id))
                    .transpose()
                    .unwrap_or_else(|e| {
                        tracing::warn!("recording the session: {e}");
                        None
                    }),
            ),
        });
        // What was asked for by hand goes on, on the new map's server; the first connection (or
        // one after being offline) starts with the clan as last read, read again from there.
        let mut carried = std::mem::take(&mut live.carried);
        if carried.clan == game::clan::Clan::default() {
            carried.clan = self.saved_clan(&account.id, wall_zero);
        }
        (events.world()).carry_on(carried);
        let task_events = Arc::clone(&events);
        let task = tokio::spawn(tracing::Instrument::instrument(
            async move {
                let events = task_events;
                // The chat client lives as long as the connection, through its proxy.
                let proxy = credentials.proxy.clone();
                tokio::select! {
                    problem = game::run(&address, &credentials, events.as_ref(), outgoing) => {
                        if let Some(fleet) = events.fleet.upgrade() {
                            fleet.game_ended(&events.id, events.connection, problem);
                        }
                    }
                    () = events.push_changes() => {}
                    () = game::chat::run(events.as_ref(), proxy.as_ref()) => {}
                }
            },
            tracing::info_span!(parent: None, "game", account = %account.id),
        ));
        live.connection = Some(Connection {
            number,
            _task: AbortOnDrop::new(task.abort_handle()),
            events,
        });
    }

    /// The ship is in the game: the account is Online, and the bot starts if it should run.
    pub(super) fn in_game(self: &Arc<Self>, id: &str, connection: u64) {
        let mut state = self.state.lock().unwrap();
        if !state.is_current(id, connection) || state.status_of(id) != Status::Connecting {
            return;
        }
        let live = state.live_mut(id);
        live.status = Status::Online;
        live.lost_since = None;
        (live.reconnects, live.refusals) = (0, 0);
        live.restart_hold = None;
        live.problem = None;
        if live.running {
            self.start_bot(live, id);
        }
        self.upserted(&state, id);
    }

    /// Runs the bot for `id`.
    pub(super) fn start_bot(self: &Arc<Self>, live: &mut Live, id: &str) {
        live.running = true;
        self.spawn_bot(live, id);
    }

    /// The bot's task, unless there is one: the account's own, apart from any one connection,
    /// ticking the profile's module (or, logging out, [`game::behaviours::logout`]) every [`BOT_TICK`] while
    /// in the game and looking every [`BOT_IDLE_TICK`] otherwise.
    pub(super) fn spawn_bot(self: &Arc<Self>, live: &mut Live, id: &str) {
        if live.bot.is_some() {
            return;
        }
        // A new bot knows no event yet, nor what's due: the account's own profile until then.
        live.reset_overrides();
        live.rotation = None;
        // Weak, so a running bot doesn't keep a closed fleet around: upgraded for a tick at a time.
        let weak = Arc::downgrade(self);
        let id = id.to_owned();
        let account_id = id.clone();
        let seed = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(1, |d| d.as_nanos() as u64);
        // However the task ends, even before it first runs, the account's posts go with it.
        let off_hub = OffHub {
            fleet: weak.clone(),
            id: id.clone(),
        };
        let task = tokio::spawn(tracing::Instrument::instrument(
            async move {
                let mut kind = None;
                let mut joined = None;
                let mut module = game::bot::module(Default::default(), seed);
                let mut crew = game::bot::Crew::new(seed);
                let mut logout: Option<game::behaviours::logout::Logout> = None;
                let mut deaths = game::death_log::DeathLog::default();
                let _off_hub = off_hub;
                let mut tick = tokio::time::interval(BOT_TICK);
                tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
                loop {
                    tick.tick().await;
                    let Some(fleet) = weak.upgrade() else {
                        return;
                    };
                    let notes = std::mem::take(&mut crew.notes);
                    let Some(mut play) = fleet.bot_game(&id, notes) else {
                        drop(fleet);
                        tokio::time::sleep(BOT_IDLE_TICK).await;
                        continue;
                    };
                    {
                        let mut world = play.events.world();
                        if !world.hub.same(&play.hub) {
                            let board = game::behaviours::group::Board::of(&play.hub);
                            // The board is in the UI's view.
                            if world.board != board {
                                world.board = board;
                                play.events.touch();
                            }
                        }
                        world.hub = std::mem::take(&mut play.hub);
                        if world.pact != play.pact {
                            world.pact = play.pact.take();
                        }
                    }
                    let connection = play.connection;
                    let events = Arc::clone(&play.events);
                    if joined != Some(connection) {
                        joined = Some(connection);
                        crew.joined();
                        crew.auto_range.joined(&mut events.world());
                        module.joined();
                    }
                    // The profile chose another module: that one takes over.
                    if kind != Some(play.profile.module) {
                        kind = Some(play.profile.module);
                        module = game::bot::module(play.profile.module, seed);
                    }
                    let now = events.now();
                    if !play.logging_out {
                        logout = None;
                    }
                    crew.custom_events.gains = events.stats.lock().unwrap().gains();
                    // The world only for the tick: never held with the fleet's lock. A bug in it
                    // stops this bot, not the app.
                    let ticked = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                        tick_once(&mut crew, &mut module, &mut logout, &play, now)
                    }));
                    let BotGame {
                        account,
                        profile_name,
                        profile,
                        running,
                        ..
                    } = play;
                    let Ok((sent, overdue)) = ticked else {
                        fleet.bot_crashed(&id, tokio::task::id());
                        return;
                    };
                    if !sent.is_empty() {
                        events.touch();
                    }
                    if running {
                        events.stats.lock().unwrap().tick(now);
                    }
                    // An ask may stop this bot: what it told this tick (Anti Push acting on a
                    // killer, say) is handed over first, not lost with it.
                    if !crew.ask.is_empty() && !crew.notes.is_empty() {
                        fleet.hand_over(&id, std::mem::take(&mut crew.notes));
                    }
                    for ask in std::mem::take(&mut crew.ask) {
                        fleet.asked(&id, connection, ask);
                    }
                    if let Some(npcs) = crew.auto_range.to_save.take() {
                        fleet.save_ranges(&id, &npcs);
                    }
                    if let Some(times) = module.bl_times() {
                        fleet.save_bl_times(&id, &times);
                        events.world().bl_times = times;
                    }
                    if let Some(paid) = module.paid_rerolls() {
                        fleet.save_paid_rerolls(&id, &paid);
                        events.world().paid_rerolls = paid;
                    }
                    if let Some((hull, backup, keep)) = crew.auto_loadout.to_back_up.take() {
                        fleet.save_backup(&id, &hull, &backup, keep);
                    }
                    let doing = game::death_log::Doing {
                        module: profile.module.name(),
                        profile: &profile_name,
                    };
                    {
                        let misc = &profile.misc;
                        let mut to = events.game_log.lock().unwrap();
                        if (to.account_log, to.file)
                            != (misc.game_log_in_account_log, misc.game_log_file)
                            || to.account != account
                        {
                            *to = GameLogTo {
                                account_log: misc.game_log_in_account_log,
                                file: misc.game_log_file,
                                account: account.clone(),
                            };
                        }
                    }
                    let death = deaths.tick(&events.world(), &doing, now);
                    if death.is_some() && profile.misc.save_death_replay {
                        fleet.save_death_replay(&id, &events);
                    }
                    if let Some(entry) = death
                        && profile.misc.death_log
                    {
                        fleet.log_side(&account, "deaths", &entry);
                    }
                    // The payouts written down before they're sent: unwritten, none goes.
                    let mut sent = sent;
                    if let Some(ledger) = crew.tasks.clan_credits.to_save.take()
                        && !fleet.save_clan_paid(&id, &ledger)
                    {
                        let payout = |m: &orbiter_protocol::Message| {
                            matches!(m, orbiter_protocol::Message::PayoutClanRequest(_))
                        };
                        if sent.iter().any(payout) {
                            sent.retain(|m| !payout(m));
                            crew.tasks.clan_credits.halt();
                        }
                    }
                    events.send_all(sent);
                    if overdue {
                        fleet.logout_overdue(&id, connection);
                    }
                }
            },
            tracing::info_span!(parent: None, "bot", account = %account_id),
        ));
        live.bot = Some(AbortOnDrop::new(task.abort_handle()));
    }

    /// The bot hit a bug: it stops, and the account says so; the connection stays.
    pub(super) fn bot_crashed(self: &Arc<Self>, id: &str, task: tokio::task::Id) {
        let mut state = self.state.lock().unwrap();
        tracing::error!(account = %id, "the bot stopped on an error");
        // Only if it's still the account's bot: one started since goes on.
        let Some(live) = state
            .live
            .get_mut(id)
            .filter(|l| l.bot.as_ref().is_some_and(|b| b.id() == Some(task)))
        else {
            return;
        };
        live.stop_bot();
        // Nothing would finish the logout now: closed instead.
        if live.status == Status::LoggingOut {
            state.live.remove(id);
            self.relog_soon(&mut state, id);
            self.upserted(&state, id);
            return;
        }
        let live = state.live_mut(id);
        live.problem = Some("The bot stopped on an error; see the log".into());
        self.upserted(&state, id);
    }

    /// A paused account in the game whose profile's PvP Helper attacks with the bot paused, or
    /// that is in a fleet's group, gets a bot task to do it (see
    /// [`game::bot::pvp_helper_paused_tick`], [`game::bot::manual_tick`]).
    pub(super) fn watch_paused(self: &Arc<Self>, state: &mut State) {
        let ids: Vec<String> = (state.accounts.iter())
            .filter(|a| {
                (state.profiles.get(&a.profile)).is_some_and(|p| {
                    let h = &p.behaviours.pvp_helper;
                    h.enabled && h.attack_with_bot_paused
                }) || state.pact_role(&a.id).is_some()
            })
            .map(|a| a.id.clone())
            .collect();
        for id in ids {
            if let Some(live) = state.live.get_mut(&id)
                && live.status == Status::Online
                && !live.running
                && live.bot.is_none()
            {
                self.spawn_bot(live, &id);
            }
        }
    }

    /// What a bot plays with: only while the account is in the game, and running or logging
    /// out, or stopped for a jump by hand, Keep firing while paused or the PvP Helper's Attack
    /// with bot paused. `notes`: what it tells the hub, from its last tick (see
    /// [`State::exchange`]).
    pub(super) fn bot_game(&self, id: &str, notes: game::hub::Notes) -> Option<BotGame> {
        let mut state = self.state.lock().unwrap();
        let wall = unix_ms();
        state.lapse_instead(id, wall);
        let hub = state.exchange(id, notes, self.stamp());
        self.settle_pact(&mut state, id);
        let pact = state.pact_role(id);
        let state = &*state;
        let live = state.live.get(id)?;
        let logging_out = live.status == Status::LoggingOut;
        let connection = live.connection.as_ref()?;
        // Stopped in the game, it ticks for what's asked for on the map by hand, or for Custom
        // Events' "Keep firing while paused" (checked below, with the profile).
        let stopped = !logging_out && !live.running && live.status == Status::Online;
        let manual = connection.events.world().by_hand.is_some();
        if !(logging_out || stopped || live.running && live.status == Status::Online) {
            return None;
        }
        let (events, number) = (Arc::clone(&connection.events), connection.number);
        let account = state.find(id).ok()?;
        // A scheduled hour may run another profile, module or map.
        let (profile_name, profile) = state.flown(account);
        let rotation = &account.rotation;
        let rotation = game::behaviours::rotation::Setup {
            plan: (rotation.plan.as_ref())
                .filter(|_| rotation.running)
                .and_then(|name| state.rotation_plans.get(name))
                .cloned(),
            account: rotation.clone(),
            profiles: state.profiles.keys().cloned().collect(),
            active_hangar: live.session.as_ref().and_then(|(_, s)| s.active_hangar()),
            hangars: (live.session.iter())
                .flat_map(|(_, s)| s.hangars.iter().map(|h| h.id))
                .collect(),
            hangar_ships: (live.session.iter())
                .flat_map(|(_, s)| s.hangars.iter().map(|h| (h.id, h.ship.clone())))
                .collect(),
            hangar_failed: (state.switch_failed.get(id)).is_some_and(|f| Instant::now() < f.until),
            command: state.commands.get(id).copied(),
            // The chosen plan's hold, running or not.
            command_hold_min: (rotation.plan.as_ref())
                .and_then(|name| state.rotation_plans.get(name))
                .map_or(RotationPlan::default().command_timeout_min, |p| {
                    p.command_timeout_min
                }),
            ..game::behaviours::rotation::Setup::default()
        };
        // The gates, on the wall clock; the server's is this one plus the plan's offset.
        let rotation = {
            let gates = state.gates.get(id).cloned().unwrap_or_default();
            let local = chrono::Local::now().offset().local_minus_utc();
            let server = rotation.plan.as_ref().map_or(0, |p| p.server_offset_h);
            game::behaviours::rotation::Setup {
                next_reset: gates.next_daily_reset(wall, local, server),
                gates,
                wall,
                local: chrono::Local::now().naive_local(),
                apotheosis: profile.kristallon_apotheosis.clone(),
                ..rotation
            }
        };
        let events_paused = &profile.behaviours.custom_events;
        let helper = &profile.behaviours.pvp_helper;
        let ticks_stopped = manual
            || (events_paused.enabled && events_paused.run_while_paused)
            || (helper.enabled && helper.attack_with_bot_paused)
            || pact.is_some();
        if stopped && !ticks_stopped {
            return None;
        }
        let loadout = (profile.behaviours.auto_loadout.binding(profile.module).0)
            .and_then(|name| find_loadout(&state.loadouts, name))
            .cloned();
        let sell_loadout = (profile.palladium.sell_loadout.as_deref())
            .and_then(|name| find_loadout(&state.loadouts, name))
            .cloned();
        Some(BotGame {
            events,
            account: account.name.clone(),
            profile_name,
            profile,
            loadout,
            sell_loadout,
            rotation,
            atlas: Arc::clone(&state.atlas),
            logging_out,
            logout_here: (state.holds.get(id))
                .is_some_and(|h| matches!(h.why, HoldWhy::Hangar { here: true, .. })),
            running: live.running,
            connection: number,
            hub,
            pact,
        })
    }

    /// The bot's notes from its last tick handed to the hub now, before an ask that may stop it.
    pub(super) fn hand_over(&self, id: &str, notes: game::hub::Notes) {
        let mut state = self.state.lock().unwrap();
        state.exchange(id, notes, self.stamp());
    }

    /// A bot's task ended (`task`, if known): its account's posts leave the hub, unless another
    /// bot of the account's runs by now.
    pub(super) fn bot_ended(&self, id: &str, task: Option<tokio::task::Id>) {
        let mut state = self.state.lock().unwrap();
        let bot = state.live.get(id).and_then(|l| l.bot.as_ref());
        if bot.is_none_or(|b| task.is_some() && b.id() == task) {
            state.hub.leave(id);
        }
    }

    /// Passes the hero's new state to the UI.
    pub(super) fn game_state(
        self: &Arc<Self>,
        id: &str,
        connection: u64,
        view: GameView,
        details: GameDetails,
    ) {
        let mut state = self.state.lock().unwrap();
        if !state.is_current(id, connection)
            || !matches!(state.status_of(id), Status::Online | Status::LoggingOut)
        {
            return;
        }
        let mut view = view;
        for q in &mut view.quests {
            q.name = (state.quest_text.data.titles.get(&q.id))
                .cloned()
                .unwrap_or_default();
        }
        self.learn_quests(&mut state, &view.quests);
        let live = state.live_mut(id);
        live.game = Some(view);
        live.details = Some(details);
        self.watch_honor(&mut state, id);
        self.watch_hangar(&mut state, id);
        self.upserted(&state, id);
    }
}
