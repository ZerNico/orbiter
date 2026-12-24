//! The bot's server: accounts, auth and the API. The headless binary and the desktop app both
//! run it.
//!
//! HTTP serves the UI (`ui`), health and login; everything else goes over the WebSocket (`ws`).

pub mod api;
mod auth;
mod backup;
pub mod captcha;
mod clock;
mod feed;
mod fleet;
pub mod game;
mod icons;
mod login;
mod nana;
pub mod proxy;
mod replay;
mod replay_view;
mod schedule;
mod store;
mod ui;
mod usernames;
mod ws;

use std::io;
use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{FromRequestParts, Path, Query, State};
use axum::http::header::{CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, LOCATION, SET_COOKIE};
use axum::http::request::Parts;
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use tokio::net::TcpListener;

use crate::api::{Health, LoginRequest};
use crate::auth::Auth;
use crate::fleet::Fleet;
use crate::store::DataDir;

/// Logs to stderr at `RUST_LOG`'s level (default `info`); each account's lines are also kept a
/// while, for its death replays.
pub fn init_logging() {
    use tracing_subscriber::layer::SubscriberExt;
    use tracing_subscriber::util::SubscriberInitExt;
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env().unwrap_or_else(|_| "info".into()),
        )
        .with(tracing_subscriber::fmt::layer())
        .with(replay::AccountLog)
        .init();
}

pub struct Config {
    /// Where accounts and the secret key live. Only one Orbiter may use it at a time.
    pub data_dir: PathBuf,
    /// The operator password (`ORBITER_PASSWORD`). Without one, only login codes work.
    pub password: Option<String>,
    /// No login: a reverse proxy in front does it (`ORBITER_AUTH=none`).
    pub without_login: bool,
    /// A captcha window for someone at this PC to solve a login's captcha in (the desktop
    /// app's); without one, only a captcha service can.
    pub manual_captcha: Option<Arc<dyn captcha::ManualSolver>>,
    /// Runs on the user's own computer (the desktop app): NaNaClient can open its window here.
    pub desktop: bool,
}

pub struct Server {
    app: Arc<App>,
}

struct App {
    auth: Auth,
    fleet: Arc<Fleet>,
    icons: icons::Icons,
}

/// A task stopped when this is dropped, unless disarmed.
pub(crate) struct AbortOnDrop(Option<tokio::task::AbortHandle>);

impl AbortOnDrop {
    pub(crate) fn new(task: tokio::task::AbortHandle) -> Self {
        Self(Some(task))
    }

    /// The task's id, while armed.
    pub(crate) fn id(&self) -> Option<tokio::task::Id> {
        self.0.as_ref().map(|t| t.id())
    }

    /// Lets the task run on when this is dropped.
    pub(crate) fn disarm(&mut self) {
        self.0 = None;
    }
}

impl Drop for AbortOnDrop {
    fn drop(&mut self) {
        if let Some(task) = self.0.take() {
            task.abort();
        }
    }
}

/// The request carries a valid session; one without is answered 401.
struct Authed;

impl FromRequestParts<Arc<App>> for Authed {
    type Rejection = StatusCode;

    async fn from_request_parts(parts: &mut Parts, app: &Arc<App>) -> Result<Self, StatusCode> {
        if app.auth.is_authed(&parts.headers) {
            Ok(Self)
        } else {
            Err(StatusCode::UNAUTHORIZED)
        }
    }
}

impl Server {
    pub fn open(config: Config) -> io::Result<Self> {
        let data = DataDir::open(&config.data_dir)?;
        let auth = Auth::new(data.secret_key()?, config.password);
        let auth = if config.without_login {
            auth.without_login()
        } else {
            auth
        };
        let icons = icons::Icons::new(data.path());
        let fleet = Arc::new(Fleet::open(data, config.manual_captcha, config.desktop)?);
        Ok(Self {
            app: Arc::new(App { auth, fleet, icons }),
        })
    }

    /// A one-time login code, replacing the previous one.
    pub fn issue_code(&self) -> String {
        self.app.auth.issue_code()
    }

    /// Saves what's kept over a restart and only saved now and again (the session stats): the
    /// app is stopping.
    pub fn stopping(&self) {
        self.app.fleet.save_stats();
    }

    /// Connects the accounts set to connect on launch, then serves the API on `listener` until
    /// the process ends.
    pub async fn serve(&self, listener: TcpListener) -> io::Result<()> {
        self.app.fleet.launch();
        let router = Router::new()
            .route("/api/health", get(health))
            .route("/api/auth/login", post(login))
            .route("/api/auth/code", get(code_link))
            .route("/api/ws", get(ws::upgrade))
            .route("/api/recordings/{name}", get(recording))
            .route("/api/recordings/{name}/replay", get(replay))
            .route("/api/recordings/{name}/packets/{n}", get(replay_packet))
            .route("/api/icons/item/{id}", get(item_icon))
            .route("/api/icons/gate/{id}", get(gate_icon))
            .fallback(ui::serve)
            .with_state(Arc::clone(&self.app));
        axum::serve(listener, router).await
    }
}

async fn health(State(app): State<Arc<App>>, headers: HeaderMap) -> Json<Health> {
    Json(Health {
        version: env!("CARGO_PKG_VERSION").into(),
        authed: app.auth.is_authed(&headers),
    })
}

/// `/api/recordings/<name>`: a death replay or its log, to download.
async fn recording(_: Authed, State(app): State<Arc<App>>, Path(name): Path<String>) -> Response {
    match app.fleet.death_file(&name) {
        Some(body) => (
            [(
                CONTENT_DISPOSITION,
                format!("attachment; filename=\"{name}\""),
            )],
            body,
        )
            .into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// `/api/recordings/<name>.rec/replay`: a death replay read for the replay window (see
/// [`replay_view::read`]), with its log.
async fn replay(_: Authed, State(app): State<Arc<App>>, Path(name): Path<String>) -> Response {
    let (Some(stem), Some(bytes)) = (name.strip_suffix(".rec"), app.fleet.death_file(&name)) else {
        return StatusCode::NOT_FOUND.into_response();
    };
    let log = app
        .fleet
        .death_file(&format!("{stem}.log"))
        .unwrap_or_default();
    let saved_ms = replay::death_seconds(stem).map_or(0, |s| s * 1000);
    let read = tokio::task::spawn_blocking(move || {
        replay_view::read(&bytes, &String::from_utf8_lossy(&log), saved_ms)
    })
    .await;
    match read {
        Ok(Ok(view)) => Json(view).into_response(),
        Ok(Err(e)) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}

/// `/api/recordings/<name>.rec/packets/<n>`: the recording's `n`th packet with its fields.
async fn replay_packet(
    _: Authed,
    State(app): State<Arc<App>>,
    Path((name, n)): Path<(String, usize)>,
) -> Response {
    let text = (name.ends_with(".rec"))
        .then(|| app.fleet.death_file(&name))
        .flatten()
        .and_then(|bytes| replay_view::packet(&bytes, n));
    match text {
        Some(text) => text.into_response(),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

#[derive(Deserialize)]
struct IconSize {
    size: Option<u8>,
}

/// `/api/icons/item/<loot id>?size=30|100`: the game's icon for an item.
async fn item_icon(
    _: Authed,
    State(app): State<Arc<App>>,
    Path(id): Path<String>,
    Query(size): Query<IconSize>,
) -> Response {
    let size = size.size.unwrap_or(30);
    if !icons::valid_id(&id) || !matches!(size, 30 | 100) {
        return StatusCode::BAD_REQUEST.into_response();
    }
    icon(&app, icons::Icon::Item(&id, size)).await
}

/// `/api/icons/gate/<gate id>`: the game's icon for a galaxy gate.
async fn gate_icon(_: Authed, State(app): State<Arc<App>>, Path(id): Path<String>) -> Response {
    match id.parse() {
        Ok(n) if icons::valid_id(&id) => icon(&app, icons::Icon::Gate(n)).await,
        _ => StatusCode::BAD_REQUEST.into_response(),
    }
}

/// The icon, kept by the browser for a month. An item the CDN lacks gets the transparent
/// placeholder, kept for an hour; a gate it lacks, a 404 kept for a day.
async fn icon(app: &App, icon: icons::Icon<'_>) -> Response {
    match app.icons.get(icon).await {
        Ok(Some(png)) => (
            [
                (CONTENT_TYPE, "image/png"),
                (CACHE_CONTROL, "private, max-age=2592000, immutable"),
            ],
            png,
        )
            .into_response(),
        Ok(None) if matches!(icon, icons::Icon::Item(..)) => (
            [
                (CONTENT_TYPE, "image/png"),
                (CACHE_CONTROL, "private, max-age=3600"),
            ],
            icons::NONE,
        )
            .into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            [(CACHE_CONTROL, "private, max-age=86400")],
        )
            .into_response(),
        Err(e) => {
            tracing::debug!("icon {icon:?}: {e}");
            StatusCode::BAD_GATEWAY.into_response()
        }
    }
}

/// JSON only: browsers can't send JSON cross-site without a CORS preflight, which fails here.
async fn login(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Json(request): Json<LoginRequest>,
) -> Response {
    match app.auth.login(&request.secret, &headers).await {
        Some(cookie) => (StatusCode::NO_CONTENT, [(SET_COOKIE, cookie)]).into_response(),
        None => StatusCode::UNAUTHORIZED.into_response(),
    }
}

#[derive(Deserialize)]
struct CodeLink {
    c: String,
}

/// `/api/auth/code?c=<code>`: logs in with a one-time code and goes to the UI. The desktop app
/// opens its window here. Only codes work, never the password: a code is random and works once,
/// so another site can't make a working link.
async fn code_link(
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    Query(link): Query<CodeLink>,
) -> Response {
    match app.auth.login_with_code(&link.c, &headers).await {
        Some(cookie) => (
            StatusCode::SEE_OTHER,
            [
                (SET_COOKIE, cookie),
                (LOCATION, HeaderValue::from_static("/")),
            ],
        )
            .into_response(),
        None => (
            StatusCode::UNAUTHORIZED,
            "This login link was already used.",
        )
            .into_response(),
    }
}
