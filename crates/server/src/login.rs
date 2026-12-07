//! Signing in to DarkOrbit over HTTP, the way its web page does:
//!
//! 1. `GET www.darkorbit.com` for the login form; its `action` carries a fresh token.
//! 2. `POST` username and password there. Bigpoint redirects to the account's server, which sets
//!    the session cookie `dosid` on the way.
//! 3. With the `dosid`, `unityApi/login.php` on that server gives the game session, and
//!    `spacemap/xml/maps.php` the address of the map's game server.
//!
//! A session id login starts at step 3. Bigpoint sometimes puts an hCaptcha on the form at step 1:
//! then a solver ([`crate::captcha`]) gives a token, posted with the username and password; if it
//! can't, the login stops with [`LoginError::Captcha`].
//!
//! Bigpoint binds a session to the user agent that made it: `login.php` sends any other one back to
//! the front page (`loginError=95`). A password login is made as the Unity client makes it, its
//! own agent on every request: then `login.php`'s platform is `UNITY_CLIENT`,
//! which the game wants for the hangar's equipment (it answers `AllowUnityOnlyCommand`
//! otherwise). A session id comes from a browser, so it's asked with the agent of the client's
//! embedded Chromium.

use std::collections::BTreeMap;
use std::fmt;
use std::time::Duration;

use reqwest::header::{
    ACCEPT, ACCEPT_ENCODING, ACCEPT_LANGUAGE, COOKIE, HeaderMap, HeaderName, HeaderValue, LOCATION,
    SET_COOKIE, UPGRADE_INSECURE_REQUESTS, USER_AGENT,
};
use reqwest::redirect::Policy;
use reqwest::{Client, RequestBuilder, Response, Url};
use serde_json::Value;

use crate::captcha::{self, Captcha};
use crate::proxy::Proxy;

const HOME: &str = "https://www.darkorbit.com/";
/// The client opens its pages in an embedded Chromium (CEF 100.0.4896.127); this is the user agent
/// the pages see, and the header set below is the one that browser sends.
const BROWSER_USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 \
                                  (KHTML, like Gecko) Chrome/100.0.0.0 Safari/537.36";
/// The Unity client's own agent (its version, `DarkOrbit Unity Client 1.1.119` in its metadata) and
/// engine version.
const UNITY_USER_AGENT: &str = "DarkOrbit Unity Client 1.1.119";
const UNITY_VERSION: &str = "2022.3.58f1";
const MAX_REDIRECTS: usize = 10;
/// A server's start page, where a signed-in browser lands.
const START_PAGE: &str = "indexInternal.es?action=internalStart";

/// Full logins from this Orbiter wait for each other and keep this far apart, so Bigpoint sees no
/// burst from one IP, which is what brings the captcha.
const LOGIN_GAP: Duration = Duration::from_secs(10);
static LAST_LOGIN: tokio::sync::Mutex<Option<tokio::time::Instant>> =
    tokio::sync::Mutex::const_new(None);

/// A signed-in session: the server the account is on and its `dosid` cookie; made as the Unity
/// client (a password login), or by a browser (a session id). Its calls go through the account's
/// proxy, if it has one.
#[derive(Clone, Debug, PartialEq)]
pub struct Dosid {
    pub server: String,
    pub dosid: String,
    pub unity: bool,
    pub proxy: Option<Proxy>,
}

/// What the game needs to connect, from `login.php` and `maps.php`.
#[derive(Clone, Debug, PartialEq)]
pub struct GameSession {
    pub user_id: String,
    pub session_id: String,
    /// The account's instance id (`pid`), which the game login echoes back.
    pub instance_id: i32,
    /// `login.php`'s platform is the Unity client's: the game login says so as `isMiniClient`.
    pub mini_client: bool,
    pub map_id: u32,
    /// The map's game server, `host:port`.
    pub map_server: String,
    /// The account's hangars (`hangars.data.hangars`), as login.php lists them.
    pub hangars: Vec<Hangar>,
}

impl GameSession {
    /// The active hangar (the last one marked).
    pub fn active_hangar(&self) -> Option<i64> {
        self.hangars.iter().rev().find(|h| h.active).map(|h| h.id)
    }
}

/// A hangar: its id, slot, ship (`ship_…`) and name, and whether it's the active one.
#[derive(Clone, Debug, PartialEq, Default)]
pub struct Hangar {
    pub id: i64,
    pub slot: i32,
    pub ship: String,
    pub name: String,
    pub active: bool,
}

#[derive(Clone, Debug, PartialEq)]
pub enum LoginError {
    /// Bigpoint turned the login down, usually a wrong username or password. The code comes from
    /// `loginError` when the redirect carries one; a plain return to the front page has none.
    Rejected {
        code: Option<String>,
    },
    /// The login form wants an hCaptcha solved, and it wasn't: why.
    Captcha(String),
    /// The account has to accept new terms in a browser first.
    Terms,
    /// DarkOrbit is down for maintenance.
    Maintenance,
    /// The `dosid` no longer works.
    Expired,
    /// A page didn't look as expected; Bigpoint may have changed it.
    Unexpected(String),
    Network(String),
}

impl fmt::Display for LoginError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Rejected { code: Some(code) } => write!(
                f,
                "Bigpoint rejected the login (code {code}). Check the username and password."
            ),
            Self::Rejected { code: None } => write!(
                f,
                "Bigpoint rejected the login. Check the username and password."
            ),
            Self::Captcha(why) => write!(f, "{why}"),
            Self::Terms => write!(
                f,
                "The account has to accept new terms: log in once on darkorbit.com."
            ),
            Self::Expired => write!(f, "The session expired."),
            Self::Maintenance => write!(f, "DarkOrbit is down for maintenance. Try again later."),
            Self::Unexpected(what) => write!(f, "DarkOrbit's login changed: {what}."),
            Self::Network(error) => write!(f, "Couldn't reach DarkOrbit: {error}."),
        }
    }
}

impl From<reqwest::Error> for LoginError {
    fn from(error: reqwest::Error) -> Self {
        // With its causes: "error sending request" alone doesn't say a proxy refused.
        let error = error.without_url();
        let mut text = error.to_string();
        let mut cause = std::error::Error::source(&error);
        while let Some(e) = cause {
            let more = e.to_string();
            if !text.contains(&more) {
                text = format!("{text}: {more}");
            }
            cause = e.source();
        }
        Self::Network(text)
    }
}

/// `ORBITER_TEST_SERVER`: a local test server's game address (`127.0.0.1:8081`, OpenOrbit's). Set,
/// nothing goes to DarkOrbit: the website's calls go to [`test_website`], and sign-in falls back to
/// [`test_session`] when that has no game session to give.
pub const TEST_SERVER_VAR: &str = "ORBITER_TEST_SERVER";
/// `ORBITER_TEST_WEBSITE`: the test server's simulated website (`http://127.0.0.1:8081/`); by
/// default the game address, where OpenOrbit answers the website's calls too.
pub const TEST_WEBSITE_VAR: &str = "ORBITER_TEST_WEBSITE";

pub fn test_server() -> Option<String> {
    std::env::var(TEST_SERVER_VAR)
        .ok()
        .filter(|v| !v.is_empty())
}

/// The test server's website, with the test server set.
fn test_website() -> Option<Result<Url, LoginError>> {
    let server = test_server()?;
    let website = std::env::var(TEST_WEBSITE_VAR)
        .ok()
        .filter(|v| !v.is_empty());
    Some(website_url(website.as_deref().unwrap_or(&server)))
}

/// `host:port` or a URL, as the base of the website's paths.
fn website_url(address: &str) -> Result<Url, LoginError> {
    let url = if address.contains("://") {
        address.to_owned()
    } else {
        format!("http://{address}")
    };
    let mut url: Url = (url.parse())
        .map_err(|_| LoginError::Unexpected(format!("odd {TEST_WEBSITE_VAR} {address:?}")))?;
    if !url.path().ends_with('/') {
        url.set_path(&format!("{}/", url.path()));
    }
    Ok(url)
}

/// The session for a test server at `address`: no website behind it. A session id login's id is
/// the game login's session id (OpenOrbit's multi-client tells its players apart by it).
pub fn test_session(address: &str, sid: Option<&str>, map: Option<u32>) -> (Dosid, GameSession) {
    let session_id = sid.unwrap_or("test").to_owned();
    let dosid = Dosid {
        server: "test".into(),
        dosid: session_id.clone(),
        unity: true,
        proxy: None,
    };
    let session = GameSession {
        user_id: "1".into(),
        session_id,
        instance_id: 0,
        mini_client: true,
        map_id: map.unwrap_or(1),
        map_server: address.to_owned(),
        hangars: Vec::new(),
    };
    (dosid, session)
}

/// The session for the test server at `address`: its website's, with the hangars, by the saved
/// session if any; else [`test_session`], made up without it (a test server with no website).
pub async fn test_sign_in(
    address: &str,
    sid: Option<&str>,
    saved: Option<Dosid>,
    map: Option<u32>,
) -> (Dosid, GameSession) {
    let (made_up, session) = test_session(address, sid, map);
    let dosid = saved.unwrap_or(made_up);
    let website = (test_website()).unwrap_or_else(|| website_url(address));
    let answer = match website.and_then(|base| Site::on(&dosid, base)) {
        Ok(site) => session_on(&site, map).await,
        Err(e) => Err(e),
    };
    match answer {
        Ok(session) => (dosid, session),
        Err(e) => {
            tracing::info!("no game session from the test website ({e}): signing in without it");
            (dosid, session)
        }
    }
}

/// Logs in with username and password, through `proxy` if given; returns the server the account
/// landed on and its `dosid`. A captcha on the form is solved by `captcha`, for `account` (its
/// name, to say so), through the same proxy.
pub async fn log_in(
    username: &str,
    password: &str,
    captcha: &Captcha,
    account: &str,
    proxy: Option<&Proxy>,
) -> Result<Dosid, LoginError> {
    if test_server().is_some() {
        return Err(LoginError::Unexpected(format!(
            "no website with {TEST_SERVER_VAR}"
        )));
    }
    let mut last = LAST_LOGIN.lock().await;
    if let Some(at) = *last {
        tokio::time::sleep_until(at + LOGIN_GAP).await;
    }
    *last = Some(tokio::time::Instant::now());

    let client = client(true, true, proxy)?;
    let home = client.get(HOME).send().await?.text().await?;
    let action = attribute_after(&home, "name=\"bgcdw_login_form\"", "action");
    let token = match captcha::detect(&home, HOME, account) {
        Ok(None) => None,
        Ok(Some(mut challenge)) => {
            challenge.proxy = proxy.cloned();
            // Other accounts log in meanwhile; this one's post keeps the gap after its solve.
            drop(last);
            let token = (captcha.solve(challenge).await).map_err(LoginError::Captcha)?;
            last = LAST_LOGIN.lock().await;
            *last = Some(tokio::time::Instant::now());
            Some(token)
        }
        Err(widget) => {
            tracing::warn!(
                widget,
                "hCaptcha widget present but no sitekey could be parsed: logging in without \
                 solving (the markup may have changed)"
            );
            None
        }
    };
    let action =
        action.ok_or_else(|| LoginError::Unexpected("no login form on the front page".into()))?;

    let mut response = client
        .post(unescape(&action))
        .form(&captcha::form_fields(username, password, token.as_deref()))
        .send()
        .await?;
    // Follow the redirects by hand, to take the `dosid` from the server that sets it.
    let mut dosid = None;
    for _ in 0..MAX_REDIRECTS {
        if let Some(server) = server_of(response.url())
            && let Some(value) = set_cookie(&response, "dosid")
        {
            dosid = Some(Dosid {
                server,
                dosid: value,
                unity: true,
                proxy: proxy.cloned(),
            });
        }
        let Some(next) = redirect_target(&response) else {
            break;
        };
        response = client.get(next).send().await?;
    }

    let landed = response.url();
    if is_maintenance(landed) {
        return Err(LoginError::Maintenance);
    }
    if let Some(code) = query(landed, "loginError") {
        return Err(LoginError::Rejected { code: Some(code) });
    }
    if landed.host_str() == Some("tac.bpsecure.com") {
        return Err(LoginError::Terms);
    }
    // A turned-down login goes back to the front page, where it started.
    if dosid.is_none() && landed.host_str() == Some("www.darkorbit.com") {
        return Err(LoginError::Rejected { code: None });
    }
    dosid.ok_or_else(|| {
        LoginError::Unexpected(format!(
            "no session cookie, ended at {}",
            without_query(landed)
        ))
    })
}

/// The game session for a `dosid`; [`LoginError::Expired`] if it no longer works, or
/// [`LoginError::Maintenance`] if the game is down. With `map`, the game server is that map's
/// (after a jump to another server, as the client's `ConnectToMap`); otherwise login.php's map.
pub async fn game_session(dosid: &Dosid, map: Option<u32>) -> Result<GameSession, LoginError> {
    session_on(&Site::new(dosid)?, map).await
}

/// [`game_session`] from the website at `base`.
async fn session_on(site: &Site, map: Option<u32>) -> Result<GameSession, LoginError> {
    let response = site.get("unityApi/login.php").send().await?;
    // Without a valid session, Bigpoint redirects to its front page; so it does during
    // maintenance, which the server's start page tells apart.
    if response.status().is_redirection() {
        let start = site.get(START_PAGE).send().await?;
        if redirect_target(&start).is_some_and(|to| is_maintenance(&to)) {
            return Err(LoginError::Maintenance);
        }
        return Err(LoginError::Expired);
    }
    let login: Value = response
        .json()
        .await
        .map_err(|_| LoginError::Unexpected("login.php didn't return JSON".into()))?;
    let mut session = parse_login(&login)?;
    if let Some(map) = map {
        session.map_id = map;
    }

    let maps = site.get("spacemap/xml/maps.php").send().await?;
    let maps = maps.text().await?;
    session.map_server = map_server(&maps, session.map_id).ok_or_else(|| {
        LoginError::Unexpected(format!("no game server for map {}", session.map_id))
    })?;
    Ok(session)
}

/// The headers the client's embedded Chromium sends with a page request.
fn browser_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(
        ACCEPT,
        HeaderValue::from_static(
            "text/html,application/xhtml+xml,application/xml;q=0.9,image/avif,image/webp,*/*;q=0.8",
        ),
    );
    headers.insert(ACCEPT_LANGUAGE, HeaderValue::from_static("en-US,en;q=0.9"));
    headers.insert(ACCEPT_ENCODING, HeaderValue::from_static("gzip, deflate"));
    headers.insert(UPGRADE_INSECURE_REQUESTS, HeaderValue::from_static("1"));
    headers.insert(
        HeaderName::from_static("sec-ch-ua"),
        HeaderValue::from_static("\" Not A;Brand\";v=\"99\", \"Chromium\";v=\"100\""),
    );
    headers.insert(
        HeaderName::from_static("sec-ch-ua-mobile"),
        HeaderValue::from_static("?0"),
    );
    headers.insert(
        HeaderName::from_static("sec-ch-ua-platform"),
        HeaderValue::from_static("\"Windows\""),
    );
    headers.insert(USER_AGENT, HeaderValue::from_static(BROWSER_USER_AGENT));
    headers
}

/// The headers the Unity client sends with its web requests.
fn unity_headers() -> HeaderMap {
    let mut headers = HeaderMap::new();
    headers.insert(ACCEPT, HeaderValue::from_static("*/*"));
    headers.insert(USER_AGENT, HeaderValue::from_static(UNITY_USER_AGENT));
    headers.insert(
        HeaderName::from_static("x-unity-version"),
        HeaderValue::from_static(UNITY_VERSION),
    );
    headers
}

/// A client for an account's calls: as the Unity client or its browser, through its proxy if
/// it has one (never around it).
pub(crate) fn client(
    cookies: bool,
    unity: bool,
    proxy: Option<&Proxy>,
) -> Result<Client, LoginError> {
    let builder = crate::proxy::client_builder(proxy)?
        .default_headers(if unity {
            unity_headers()
        } else {
            browser_headers()
        })
        .redirect(Policy::none())
        .cookie_store(cookies)
        .timeout(Duration::from_secs(20));
    Ok(builder.build()?)
}

/// An account's server website as its session (`dosid`) sees it: every call carries the cookie.
pub(crate) struct Site {
    client: Client,
    base: Url,
    cookie: String,
}

impl Site {
    pub(crate) fn new(dosid: &Dosid) -> Result<Self, LoginError> {
        Self::on(dosid, server_url(&dosid.server)?)
    }

    /// The website at `base`.
    fn on(dosid: &Dosid, base: Url) -> Result<Self, LoginError> {
        Ok(Self {
            client: client(false, dosid.unity, dosid.proxy.as_ref())?,
            base,
            cookie: format!("dosid={}", dosid.dosid),
        })
    }

    /// `path` on the server; an absolute URL stays itself.
    pub(crate) fn url(&self, path: &str) -> Url {
        self.base.join(path).expect("the path is valid")
    }

    pub(crate) fn get(&self, path: &str) -> RequestBuilder {
        (self.client.get(self.url(path))).header(COOKIE, &self.cookie)
    }

    pub(crate) fn post(&self, path: &str) -> RequestBuilder {
        (self.client.post(self.url(path))).header(COOKIE, &self.cookie)
    }
}

/// A redirect answers a call whose session no longer works (to the front page).
fn signed_in(response: &Response) -> Result<(), LoginError> {
    if response.status().is_redirection() {
        return Err(LoginError::Expired);
    }
    Ok(())
}

/// `https://<server>.darkorbit.com/`, for a server name that is only letters and digits; with a
/// test server, its website whatever the name.
pub(crate) fn server_url(server: &str) -> Result<Url, LoginError> {
    if let Some(website) = test_website() {
        return website;
    }
    if server.is_empty() || !server.chars().all(|c| c.is_ascii_alphanumeric()) {
        return Err(LoginError::Unexpected(format!(
            "odd server name {server:?}"
        )));
    }
    Ok(format!("https://{server}.darkorbit.com/")
        .parse()
        .expect("the URL is valid"))
}

/// `de2` for `https://de2.darkorbit.com/...`; `None` for `www` and other hosts.
fn server_of(url: &Url) -> Option<String> {
    let server = url.host_str()?.strip_suffix(".darkorbit.com")?;
    (server != "www" && !server.contains('.')).then(|| server.to_owned())
}

fn redirect_target(response: &Response) -> Option<Url> {
    if !response.status().is_redirection() {
        return None;
    }
    let location = response.headers().get(LOCATION)?.to_str().ok()?;
    response.url().join(location).ok()
}

fn set_cookie(response: &Response, name: &str) -> Option<String> {
    response
        .headers()
        .get_all(SET_COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .filter_map(|h| {
            h.split(';')
                .next()?
                .trim()
                .strip_prefix(name)?
                .strip_prefix('=')
        })
        .rfind(|value| !value.is_empty() && *value != "deleted")
        .map(str::to_owned)
}

/// During maintenance a server's pages send the browser to `indexInternal.es?action=maintenance`.
fn is_maintenance(url: &Url) -> bool {
    query(url, "action").as_deref() == Some("maintenance")
}

fn query(url: &Url, name: &str) -> Option<String> {
    url.query_pairs()
        .find(|(k, _)| k == name)
        .map(|(_, v)| v.into_owned())
}

fn without_query(url: &Url) -> String {
    format!("{}{}", url.host_str().unwrap_or(""), url.path())
}

/// The value of `attribute` on the first tag after `marker`, as written in the HTML.
fn attribute_after(html: &str, marker: &str, attribute: &str) -> Option<String> {
    let start = html.find(marker)?;
    let tag_end = start + html[start..].find('>')?;
    let tag_start = html[..start].rfind('<').unwrap_or(start);
    crate::captcha::attribute(&html[tag_start..tag_end], attribute)
}

fn unescape(html: &str) -> String {
    html.replace("&amp;", "&")
}

/// The game session in login.php's JSON, without the map server. The fields sit under `data`,
/// which Bigpoint sends as JSON written into a string. The client reads it as its
/// `LoginNodeData`, through Newtonsoft, which matches keys whatever their case; so does this.
fn parse_login(json: &Value) -> Result<GameSession, LoginError> {
    let decoded;
    let data = match json.get("data") {
        Some(Value::String(text)) => {
            decoded = serde_json::from_str::<Value>(text)
                .map_err(|_| LoginError::Unexpected("login.php's data isn't JSON".into()))?;
            &decoded
        }
        Some(data) => data,
        None => json,
    };
    let get = |key: &str| {
        data.as_object()?
            .iter()
            .find(|(k, _)| k.eq_ignore_ascii_case(key))
            .map(|(_, v)| v)
    };
    let text = |key: &str| match get(key) {
        Some(Value::String(s)) if !s.is_empty() => Some(s.clone()),
        Some(Value::Number(n)) => Some(n.to_string()),
        _ => None,
    };
    // Field names only, never values: enough to see what changed.
    let missing = |key: &str| {
        let keys = data
            .as_object()
            .map(|o| o.keys().cloned().collect::<Vec<_>>().join(", "))
            .unwrap_or_default();
        LoginError::Unexpected(format!("login.php has no {key}; it has {keys}"))
    };
    Ok(GameSession {
        user_id: text("userID").ok_or_else(|| missing("userID"))?,
        session_id: text("sessionID").ok_or_else(|| missing("sessionID"))?,
        // The client's `Settings.InstanceID` is this `pid`, and its login sends that.
        instance_id: text("pid").and_then(|p| p.parse().ok()).unwrap_or(0),
        // As the client: `isMiniClient` is `Settings.Platform == "UNITY_CLIENT"`, and the platform
        // is login.php's.
        mini_client: text("platform").as_deref() == Some("UNITY_CLIENT"),
        map_id: text("mapID")
            .and_then(|m| m.parse().ok())
            .ok_or_else(|| missing("mapID"))?,
        map_server: String::new(),
        hangars: hangars(data).or_else(|| hangars(json)).unwrap_or_default(),
    })
}

/// `hangars.data.hangars`.
fn hangars(root: &Value) -> Option<Vec<Hangar>> {
    let list = root
        .get("hangars")?
        .get("data")?
        .get("hangars")?
        .as_array()?;
    let int = |h: &Value, key: &str| h.get(key).and_then(json_i64);
    let text = |h: &Value, key: &str| h.get(key).and_then(Value::as_str).unwrap_or("").to_owned();
    let hangars: Vec<Hangar> = (list.iter())
        .filter_map(|h| {
            Some(Hangar {
                id: int(h, "hangarId")?,
                slot: int(h, "slotNumber").unwrap_or(0) as i32,
                ship: text(h, "shipId"),
                name: text(h, "shipName"),
                active: h.get("hangarActive").is_some_and(json_flag),
            })
        })
        .collect();
    (!hangars.is_empty()).then_some(hangars)
}

/// Makes `hangar` the active one, logged out:
/// `unityApi/activate.php`. `Ok(Err(answer))` when the server says no.
pub async fn activate_hangar(dosid: &Dosid, hangar: i64) -> Result<Result<(), String>, LoginError> {
    activate_on(&Site::new(dosid)?, hangar).await
}

async fn activate_on(site: &Site, hangar: i64) -> Result<Result<(), String>, LoginError> {
    let response = site
        .post("unityApi/activate.php")
        .header(
            reqwest::header::CONTENT_TYPE,
            "application/x-www-form-urlencoded",
        )
        .body(format!("hangarId={hangar}"))
        .send()
        .await?;
    signed_in(&response)?;
    let body = response.text().await?;
    let ok = serde_json::from_str::<Value>(&body)
        .ok()
        .is_some_and(|v| v.get("success").is_some_and(json_flag));
    Ok(if ok { Ok(()) } else { Err(snippet(&body, 200)) })
}

/// A number the website may also send as a numeric string.
pub(crate) fn json_i64(value: &Value) -> Option<i64> {
    match value {
        Value::Number(n) => n.as_i64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// [`json_i64`] for a fraction.
pub(crate) fn json_f64(value: &Value) -> Option<f64> {
    match value {
        Value::Number(n) => n.as_f64(),
        Value::String(s) => s.parse().ok(),
        _ => None,
    }
}

/// A flag the website sends as a bool or as 0/1.
fn json_flag(value: &Value) -> bool {
    match value {
        Value::Bool(b) => *b,
        v => v.as_i64().is_some_and(|n| n != 0),
    }
}

/// The first `n` characters of `text`, to quote an answer in an error.
pub(crate) fn snippet(text: &str, n: usize) -> String {
    text.chars().take(n).collect()
}

/// Redeems a voucher code on the website: a Unity session
/// posts it to `unityApi/evoucher.php` (`redeem=1&evoucher=<code>`), a website one to the
/// Vouchers page with that page's `reloadToken`. The answer read as
/// [`crate::game::windows::redeem_unity`] and [`crate::game::windows::redeem_page`] read it.
pub async fn redeem_voucher(
    dosid: &Dosid,
    code: &str,
) -> Result<(crate::game::windows::RedeemStatus, String), LoginError> {
    use crate::game::windows::{RedeemStatus, redeem_page, redeem_unity, reload_token};
    const PAGE: &str = "indexInternal.es?action=internalEvoucher";
    let site = Site::new(dosid)?;
    if dosid.unity {
        let response = (site.post("unityApi/evoucher.php"))
            .form(&[("redeem", "1"), ("evoucher", code)])
            .send()
            .await?;
        signed_in(&response)?;
        return Ok(redeem_unity(&response.text().await?));
    }
    let page = site.get(PAGE).send().await?;
    signed_in(&page)?;
    let page = page.text().await?;
    let Some(token) = reload_token(&page) else {
        return Ok((
            RedeemStatus::NoToken,
            "Could not extract reloadToken from voucher page (dosid may be expired)".into(),
        ));
    };
    let answer = (site.post(PAGE))
        .form(&[
            ("reloadToken", token),
            ("evoucher", code),
            ("redeem", "Redeem"),
        ])
        .send()
        .await?
        .text()
        .await?;
    Ok(redeem_page(&answer))
}

/// What a fresh account's start page asks of it before it can play, on a server it has no
/// company on yet.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Backpage {
    /// The company to answer the choice with (`factionID`: 1 MMO, 2 EIC, 3 VRU); none: not
    /// answered.
    pub company: Option<i32>,
    /// The backpage's language (`lang`); none: the server's.
    pub lang: Option<String>,
}

/// Redirects followed from the start page at most.
const START_HOPS: usize = 6;

/// Where a redirect from the start page leads.
#[derive(Debug, PartialEq)]
enum StartHop {
    /// The company choice: the account has none on this server.
    Company,
    Terms,
    Maintenance,
    /// Off the server, to another host.
    OffHost,
    /// On, within the server.
    Next,
}

fn start_hop(to: &Url, server: &Url) -> StartHop {
    if to.host_str() == Some("tac.bpsecure.com") {
        StartHop::Terms
    } else if is_maintenance(to) {
        StartHop::Maintenance
    } else if to.as_str().contains("internalCompanyChoose") {
        StartHop::Company
    } else if to.host_str() != server.host_str() {
        StartHop::OffHost
    } else {
        StartHop::Next
    }
}

/// Whether the account still has to choose a company on its server: its start page (in the
/// backpage language, if set) sends it to the choice.
async fn wants_company(site: &Site, dosid: &Dosid, lang: Option<&str>) -> Result<bool, LoginError> {
    let mut url = site.url(START_PAGE);
    if let Some(lang) = lang {
        url.query_pairs_mut().append_pair("lang", lang);
    }
    for _ in 0..START_HOPS {
        let response = site.get(url.as_str()).send().await?;
        let Some(to) = redirect_target(&response) else {
            return Ok(false);
        };
        match start_hop(&to, &site.base) {
            StartHop::Company => return Ok(true),
            StartHop::Terms => return Err(LoginError::Terms),
            StartHop::Maintenance => return Err(LoginError::Maintenance),
            StartHop::OffHost if to.host_str() == Some("www.darkorbit.com") => {
                return Err(LoginError::Expired);
            }
            StartHop::OffHost => {
                return Err(LoginError::Unexpected(format!(
                    "internalStart on {} redirected off-host to {}",
                    dosid.server,
                    without_query(&to)
                )));
            }
            StartHop::Next => url = to,
        }
    }
    Err(LoginError::Unexpected(format!(
        "internalStart on {} kept redirecting",
        dosid.server
    )))
}

/// A fresh account's company chosen on its server, if it has none there yet and one is set
/// (`backpage.company`): the choice page opened, then its `factionChoose` asked as the page
/// does, and the start page looked at again.
pub async fn ensure_company(dosid: &Dosid, backpage: &Backpage) -> Result<(), LoginError> {
    let Some(faction) = backpage.company else {
        return Ok(());
    };
    let site = Site::new(dosid)?;
    let lang = backpage.lang.as_deref();
    if !wants_company(&site, dosid, lang).await? {
        return Ok(());
    }
    const CHOOSE: &str = "indexInternal.es?action=internalCompanyChoose&from=internalStart";
    site.get(CHOOSE).send().await?;
    let pick = format!(
        "indexInternal.es?action=internalCompanyChoose&subaction=factionChoose&factionID={faction}"
    );
    let response = site
        .get(&pick)
        .header("X-Requested-With", "XMLHttpRequest")
        .header(reqwest::header::REFERER, site.url(CHOOSE).as_str())
        .send()
        .await?;
    let status = response.status();
    let body = response.text().await?;
    if !status.is_success() || !body.contains("\"OK\"") {
        return Err(LoginError::Unexpected(format!(
            "factionChoose factionID={faction} on {} answered HTTP {}: {}",
            dosid.server,
            status.as_u16(),
            snippet(&body, 200)
        )));
    }
    if wants_company(&site, dosid, lang).await? {
        return Err(LoginError::Unexpected(format!(
            "company choice did not stick on {}",
            dosid.server
        )));
    }
    tracing::info!(
        "train builder: no company on {} yet - chose factionID={faction}",
        dosid.server
    );
    Ok(())
}

/// A file the game client downloads at runtime, as last fetched: what was read from it, and the
/// validators the CDN sent with it (`ETag`, `Last-Modified`) for the next conditional GET.
#[derive(serde::Serialize, serde::Deserialize, Default)]
#[serde(default)]
pub struct Fetched<T> {
    pub validators: Validators,
    pub data: T,
}

/// The validators the CDN sent with a file, for a conditional GET of it.
#[derive(serde::Serialize, serde::Deserialize, Default, Clone)]
#[serde(default)]
pub struct Validators {
    pub etag: Option<String>,
    pub last_modified: Option<String>,
}

/// How long a fetch of a file the client downloads at runtime may take.
const FETCH_TIMEOUT: Duration = Duration::from_secs(120);

/// `url` fetched again, read by `parse`; `None` if unchanged since `cached` (the CDN answered
/// the conditional GET with 304). Only XML is taken: the CDN answers a path it doesn't have
/// with its front page (200, `text/html`).
async fn refetch<T>(
    url: &str,
    cached: &Validators,
    parse: impl FnOnce(&str) -> T,
) -> Result<Option<Fetched<T>>, LoginError> {
    // The CDN can be slow, and resource_quest.xml is over a megabyte: more than the 20 s of
    // the login calls.
    let client = Client::builder()
        .default_headers(browser_headers())
        .redirect(Policy::none())
        .timeout(FETCH_TIMEOUT)
        .build()?;
    let mut request = client.get(url);
    if let Some(etag) = &cached.etag {
        request = request.header(reqwest::header::IF_NONE_MATCH, etag);
    }
    if let Some(at) = &cached.last_modified {
        request = request.header(reqwest::header::IF_MODIFIED_SINCE, at);
    }
    let response = request.send().await?;
    if response.status() == reqwest::StatusCode::NOT_MODIFIED {
        return Ok(None);
    }
    let response = response.error_for_status()?;
    let header = |name| {
        (response.headers().get(name))
            .and_then(|v| v.to_str().ok())
            .map(str::to_owned)
    };
    let etag = header(reqwest::header::ETAG);
    let last_modified = header(reqwest::header::LAST_MODIFIED);
    let kind = header(reqwest::header::CONTENT_TYPE).unwrap_or_default();
    if !kind.contains("xml") {
        return Err(LoginError::Unexpected(format!(
            "{url} is {kind:?}, not XML"
        )));
    }
    let body = response.text().await?;
    Ok(Some(Fetched {
        validators: Validators {
            etag,
            last_modified,
        },
        data: parse(&body),
    }))
}

/// What Orbiter reads of the game's quest texts (`resource_quest.xml`).
#[derive(serde::Serialize, serde::Deserialize, Default, Clone, PartialEq, Debug)]
#[serde(default)]
pub struct QuestText {
    /// The quests' titles by id (`quest_title_<id>`); the server sends only ids.
    pub titles: BTreeMap<i32, String>,
    /// The ores' names by the id quest conditions name them by (`quest_task_matches_ore_<id>`).
    pub ores: BTreeMap<i32, String>,
}

impl QuestText {
    /// Nothing read: not the quest texts (an error page served as XML), not to replace a copy.
    pub fn is_empty(&self) -> bool {
        self.titles.is_empty() && self.ores.is_empty()
    }
}

/// DarkOrbit's CDN, where the client downloads its runtime files from.
pub(crate) const CDN: &str = "https://darkorbit-22.bpsecure.com";

/// The quest texts in a language (`en`), from the game's public `resource_quest.xml`, as the
/// client names quests and what they ask for. `None` if unchanged since `cached`.
pub async fn quest_text(
    lang: &str,
    cached: &Validators,
) -> Result<Option<Fetched<QuestText>>, LoginError> {
    if lang.is_empty() || !lang.chars().all(|c| c.is_ascii_alphabetic()) {
        return Err(LoginError::Unexpected(format!("odd language {lang:?}")));
    }
    let url = format!("{CDN}/spacemap/templates/{lang}/resource_quest.xml");
    refetch(&url, cached, |xml| QuestText {
        titles: items(xml, "quest_title_"),
        ores: items(xml, "quest_task_matches_ore_"),
    })
    .await
}

/// `<item name="<prefix><id>"><![CDATA[<text>]]></item>` of a resource file, by id.
fn items(xml: &str, prefix: &str) -> BTreeMap<i32, String> {
    const START: &str = "<![CDATA[";
    let key = format!("name=\"{prefix}");
    let mut items = BTreeMap::new();
    let mut rest = xml;
    while let Some(at) = rest.find(&key) {
        rest = &rest[at + key.len()..];
        let Some(id) = rest.split('"').next().and_then(|id| id.parse().ok()) else {
            continue;
        };
        let Some(text) = rest.find(START).map(|s| &rest[s + START.len()..]) else {
            break;
        };
        if let Some(end) = text.find("]]>") {
            items.insert(id, text[..end].trim().to_owned());
        }
    }
    items
}

/// The `<gameserverIP>` of `<map id="map_id">` in maps.php's XML.
fn map_server(xml: &str, map_id: u32) -> Option<String> {
    let map = xml.find(&format!("<map id=\"{map_id}\""))?;
    let rest = &xml[map..];
    let start = rest.find("<gameserverIP>")? + "<gameserverIP>".len();
    let end = rest[start..].find("</gameserverIP>")?;
    let server = rest[start..start + end].trim();
    (!server.is_empty()).then(|| server.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_session_goes_to_the_test_server() {
        let (dosid, session) = test_session("127.0.0.1:8081", None, None);
        assert_eq!(session.map_server, "127.0.0.1:8081");
        assert_eq!((session.map_id, session.session_id.as_str()), (1, "test"));
        assert_eq!(dosid.dosid, "test");
        let (_, session) = test_session("127.0.0.1:8081", Some("k"), Some(4));
        assert_eq!((session.map_id, session.session_id.as_str()), (4, "k"));
    }

    #[test]
    fn a_test_websites_address_is_a_base_url() {
        let url = |a: &str| website_url(a).unwrap().to_string();
        assert_eq!(url("127.0.0.1:8081"), "http://127.0.0.1:8081/");
        assert_eq!(
            url("http://localhost:9000/site"),
            "http://localhost:9000/site/"
        );
        assert_eq!(
            website_url("127.0.0.1:8081")
                .unwrap()
                .join("unityApi/login.php")
                .unwrap()
                .as_str(),
            "http://127.0.0.1:8081/unityApi/login.php"
        );
    }

    /// A test server's website (OpenOrbit's answers) on a free port: login.php with its two
    /// hangars, the active one as `activate.php` last set it, and maps.php. Each request's line,
    /// cookie and body go to the channel.
    async fn test_website() -> (String, tokio::sync::mpsc::UnboundedReceiver<String>) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap().to_string();
        let (seen, requests) = tokio::sync::mpsc::unbounded_channel();
        let host = address.clone();
        tokio::spawn(async move {
            let mut active = 11;
            while let Ok((mut socket, _)) = listener.accept().await {
                let mut request = Vec::new();
                let mut buf = [0; 4096];
                let text = loop {
                    let n = socket.read(&mut buf).await.unwrap_or(0);
                    request.extend_from_slice(&buf[..n]);
                    let text = String::from_utf8_lossy(&request).into_owned();
                    let Some((head, body)) = text.split_once("\r\n\r\n") else {
                        if n == 0 {
                            break text;
                        }
                        continue;
                    };
                    let length = (head.lines())
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse().unwrap_or(0))
                        })
                        .unwrap_or(0);
                    if body.len() >= length || n == 0 {
                        break text;
                    }
                };
                let (head, body) = text.split_once("\r\n\r\n").unwrap_or((&text, ""));
                let line = head.lines().next().unwrap_or("").to_owned();
                let cookie = (head.lines())
                    .find_map(|l| {
                        l.strip_prefix("cookie: ")
                            .or_else(|| l.strip_prefix("Cookie: "))
                    })
                    .unwrap_or("")
                    .to_owned();
                let _ = seen.send(format!("{line} | {cookie} | {body}"));
                let answer = if cookie != "dosid=mainkey" {
                    "HTTP/1.1 302 Found\r\nLocation: http://www.darkorbit.com/\r\nContent-Length: 0\r\n\r\n".to_owned()
                } else {
                    let json = if line.contains("activate.php") {
                        active = body
                            .strip_prefix("hangarId=")
                            .and_then(|h| h.parse().ok())
                            .unwrap_or(0);
                        serde_json::json!({"success": active == 12}).to_string()
                    } else if line.contains("login.php") {
                        let hangar = |id: i64, ship: &str, map: u32| {
                            serde_json::json!({
                            "hangarId": id, "slotNumber": id - 10, "shipId": ship, "shipName": "",
                            "mapId": map, "hangarActive": id == active, "shipDestroyed": false})
                        };
                        let node = serde_json::json!({
                            "userID": 100000001, "sessionID": "mainkey", "pid": 175, "platform": "UNITY_CLIENT",
                            "mapID": if active == 12 { 92 } else { 93 },
                            "hangars": {"data": {"faction": "mmo", "hangars": [
                                hangar(11, "ship_goliath", 93), hangar(12, "ship_citadel", 92)]}}});
                        serde_json::json!({"success": 1, "message": "", "data": node.to_string()})
                            .to_string()
                    } else {
                        format!(
                            "<maps><map id=\"92\"><gameserverIP>{host}</gameserverIP></map><map id=\"93\"><gameserverIP>{host}</gameserverIP></map></maps>"
                        )
                    };
                    format!(
                        "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n{json}",
                        json.len()
                    )
                };
                let _ = socket.write_all(answer.as_bytes()).await;
            }
        });
        (address, requests)
    }

    fn main_session() -> Dosid {
        Dosid {
            server: "int1".into(),
            dosid: "mainkey".into(),
            unity: false,
            proxy: None,
        }
    }

    #[tokio::test]
    async fn signs_in_on_the_test_website_with_its_hangars() {
        let (address, mut requests) = test_website().await;
        let (dosid, session) =
            test_sign_in(&address, Some("mainkey"), Some(main_session()), None).await;
        assert_eq!(dosid, main_session());
        assert_eq!(
            (session.map_id, session.map_server.as_str()),
            (93, address.as_str())
        );
        assert_eq!(session.active_hangar(), Some(11));
        assert_eq!(session.hangars[1].ship, "ship_citadel");
        assert_eq!(
            requests.recv().await.unwrap(),
            "GET /unityApi/login.php HTTP/1.1 | dosid=mainkey | "
        );
        assert!(
            requests
                .recv()
                .await
                .unwrap()
                .starts_with("GET /spacemap/xml/maps.php")
        );
    }

    #[tokio::test]
    async fn switches_the_hangar_on_the_test_website() {
        let (address, mut requests) = test_website().await;
        let site = Site::on(&main_session(), website_url(&address).unwrap()).unwrap();
        assert_eq!(activate_on(&site, 12).await, Ok(Ok(())));
        assert_eq!(
            requests.recv().await.unwrap(),
            "POST /unityApi/activate.php HTTP/1.1 | dosid=mainkey | hangarId=12"
        );
        let session = session_on(&site, None).await.unwrap();
        assert_eq!((session.active_hangar(), session.map_id), (Some(12), 92));
        assert!(activate_on(&site, 13).await.unwrap().is_err());
        let stranger = Dosid {
            dosid: "other".into(),
            ..main_session()
        };
        let site = Site::on(&stranger, website_url(&address).unwrap()).unwrap();
        assert_eq!(session_on(&site, None).await, Err(LoginError::Expired));
    }

    #[tokio::test]
    async fn signs_in_without_a_test_website() {
        // Nothing listens: the made-up session, as before the website.
        let closed = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = closed.local_addr().unwrap().to_string();
        drop(closed);
        let (dosid, session) = test_sign_in(&address, Some("k"), None, Some(4)).await;
        assert_eq!((dosid.dosid.as_str(), session.map_id), ("k", 4));
        assert!(session.hangars.is_empty());
        assert_eq!(session.map_server, address);
    }

    #[test]
    fn reads_quest_titles_and_ores() {
        let xml = r#"<resource>
 <item name="quest_headline_jobs"><![CDATA[Jobs]]></item>
 <item name="quest_title_105004"><![CDATA[Trial and Error]]></item>
 <item name="quest_title_16_euro"><![CDATA[Odd]]></item>
 <item name="quest_title_10"><![CDATA[One-minute Streuner]]></item>
 <item name="quest_task_matches_ore_2"><![CDATA[Terbium]]></item>
 <item name="quest_task_matches_ore_3"><![CDATA[Endurium]]></item>
 <item name="quest_task_matches_npc_6_s"><![CDATA[Saimon]]></item>
</resource>"#;
        let ores = items(xml, "quest_task_matches_ore_");
        assert_eq!(ores.len(), 2);
        assert_eq!(
            (ores[&2].as_str(), ores[&3].as_str()),
            ("Terbium", "Endurium")
        );
        let titles = items(xml, "quest_title_");
        assert_eq!(titles.len(), 2);
        assert_eq!(titles[&105004], "Trial and Error");
        assert_eq!(titles[&10], "One-minute Streuner");
        let text = |xml| QuestText {
            titles: items(xml, "quest_title_"),
            ores: items(xml, "quest_task_matches_ore_"),
        };
        assert!(!text(xml).is_empty());
        assert!(text("<html><body>Maintenance</body></html>").is_empty());
    }

    #[test]
    fn a_cache_file_keeps_its_validators() {
        let cached = Fetched {
            validators: Validators {
                etag: Some("\"6b0fd5f1-13936b\"".into()),
                last_modified: Some("Wed, 02 Dec 2026 08:25:21 GMT".into()),
            },
            data: BTreeMap::from([(10, "One-minute Streuner".to_owned())]),
        };
        let json = serde_json::to_string(&cached).unwrap();
        let back: Fetched<BTreeMap<i32, String>> = serde_json::from_str(&json).unwrap();
        assert_eq!(back.validators.etag, cached.validators.etag);
        assert_eq!(
            back.validators.last_modified,
            cached.validators.last_modified
        );
        assert_eq!(back.data, cached.data);
    }

    #[test]
    fn reads_the_hangars() {
        let json: Value = serde_json::json!({
            "data": serde_json::json!({
                "userID": "1", "sessionID": "s", "mapID": "1",
                "hangars": {"data": {"hangars": [
                    {"hangarId": 11, "slotNumber": 1, "shipId": "ship_goliath", "shipName": "", "mapId": 1, "hangarActive": false},
                    {"hangarId": 12, "slotNumber": 2, "shipId": "ship_citadel", "shipName": "Hauler", "mapId": 93, "hangarActive": true}
                ]}}
            }).to_string()
        });
        let session = parse_login(&json).unwrap();
        assert_eq!(session.hangars.len(), 2);
        assert_eq!(session.active_hangar(), Some(12));
        assert_eq!(session.hangars[1].ship, "ship_citadel");
    }

    #[test]
    fn asks_like_the_clients_browser() {
        let headers = browser_headers();
        let value = |name: &str| headers.get(name).unwrap().to_str().unwrap();
        assert!(value("user-agent").contains("Chrome/100.0.0.0"));
        assert_eq!(value("upgrade-insecure-requests"), "1");
        assert_eq!(value("accept-encoding"), "gzip, deflate");
    }

    #[test]
    fn finds_the_login_form_action() {
        let html = r#"<div><form name="bgcdw_login_form" method="post" class="bgcdw_login_form" action="https://sas.bpsecure.com/Sas/Authentication/Bigpoint?authUser=22&amp;token=abc"><input name="username"></form>"#;
        let action = attribute_after(html, "name=\"bgcdw_login_form\"", "action").unwrap();
        assert_eq!(
            unescape(&action),
            "https://sas.bpsecure.com/Sas/Authentication/Bigpoint?authUser=22&token=abc"
        );
    }

    #[test]
    fn posts_the_token_with_the_login() {
        let html = r#"<form name="bgcdw_login_form" class="bgcdw_login_form" action="https://sas.bpsecure.com/Sas/Authentication/Bigpoint?authUser=22&amp;token=abc">
            <input name="username"><input name="password">
            <div class="bgcdw_captcha" data-sitekey="1234-abcd"></div></form>"#;
        let challenge = captcha::detect(html, HOME, "pilot").unwrap().unwrap();
        assert_eq!(challenge.site_key, "1234-abcd");
        let action = attribute_after(html, "name=\"bgcdw_login_form\"", "action").unwrap();
        let request = client(true, true, None)
            .unwrap()
            .post(unescape(&action))
            .form(&captcha::form_fields("pi lot", "p&w", Some("P1_x+y")))
            .build()
            .unwrap();
        assert_eq!(
            request.url().as_str(),
            "https://sas.bpsecure.com/Sas/Authentication/Bigpoint?authUser=22&token=abc"
        );
        let body = request.body().and_then(|b| b.as_bytes()).unwrap();
        assert_eq!(
            std::str::from_utf8(body).unwrap(),
            "username=pi+lot&password=p%26w&h-captcha-response=P1_x%2By&g-recaptcha-response=P1_x%2By"
        );
    }

    #[test]
    fn the_start_page_leads_to_the_company_choice() {
        let base = server_url("de2").unwrap();
        let hop = |to: &str| start_hop(&to.parse().unwrap(), &base);
        assert_eq!(
            hop(
                "https://de2.darkorbit.com/indexInternal.es?action=internalCompanyChoose&from=internalStart"
            ),
            StartHop::Company
        );
        assert_eq!(
            hop("https://de2.darkorbit.com/indexInternal.es?action=internalDock"),
            StartHop::Next
        );
        assert_eq!(hop("https://tac.bpsecure.com/accept"), StartHop::Terms);
        assert_eq!(
            hop("https://de2.darkorbit.com/indexInternal.es?action=maintenance"),
            StartHop::Maintenance
        );
        assert_eq!(hop("https://www.darkorbit.com/"), StartHop::OffHost);
    }

    #[test]
    fn reads_the_server_from_its_host() {
        let server = |url: &str| server_of(&url.parse().unwrap());
        assert_eq!(
            server("https://de2.darkorbit.com/indexInternal.es").as_deref(),
            Some("de2")
        );
        assert_eq!(server("https://www.darkorbit.com/"), None);
        assert_eq!(server("https://sas.bpsecure.com/"), None);
        assert_eq!(server("https://a.b.darkorbit.com/"), None);
        assert!(server_url("de2/../x").is_err());
    }

    #[test]
    fn knows_the_maintenance_page() {
        let page = |u: &str| is_maintenance(&Url::parse(u).unwrap());
        assert!(page(
            "https://int1.darkorbit.com/indexInternal.es?action=maintenance&from=internalStart"
        ));
        assert!(!page(&format!("https://int1.darkorbit.com/{START_PAGE}")));
    }

    #[test]
    fn parses_login_php_with_or_without_data() {
        let fields = |s: GameSession| (s.user_id, s.session_id, s.instance_id, s.map_id);
        let nested = serde_json::json!({"data": {"userID": 123, "sessionID": "s", "mapID": "1"}});
        assert_eq!(
            fields(parse_login(&nested).unwrap()),
            ("123".into(), "s".into(), 0, 1)
        );
        let flat = serde_json::json!({"userID": "9", "sessionID": "t", "mapID": 13});
        let as_text = serde_json::json!({"data": r#"{"userID":7,"sessionID":"u","mapID":"2"}"#});
        assert_eq!(
            fields(parse_login(&as_text).unwrap()),
            ("7".into(), "u".into(), 0, 2)
        );
        assert_eq!(
            fields(parse_login(&flat).unwrap()),
            ("9".into(), "t".into(), 0, 13)
        );
        assert!(parse_login(&serde_json::json!({"data": {}})).is_err());
    }

    #[test]
    fn reads_login_php_as_the_client_does() {
        // Keys in any case; the instance is `pid`; the Unity platform makes a mini client.
        let session = parse_login(&serde_json::json!({"data": {
            "UserId": "7", "sessionid": "u", "MAPID": 2, "pid": "35", "platform": "UNITY_CLIENT"
        }}))
        .unwrap();
        assert_eq!((session.instance_id, session.mini_client), (35, true));
        let web = parse_login(&serde_json::json!({
            "userID": "7", "sessionID": "u", "mapID": 2, "platform": "WEB"
        }))
        .unwrap();
        assert!(!web.mini_client);
    }

    #[test]
    fn finds_the_map_server() {
        let xml = r#"<maps><map id="1"> <gameserverIP>1.2.3.4:8080</gameserverIP></map><map id="13"><gameserverIP>5.6.7.8:8080</gameserverIP></map></maps>"#;
        assert_eq!(map_server(xml, 13).as_deref(), Some("5.6.7.8:8080"));
        assert_eq!(map_server(xml, 1).as_deref(), Some("1.2.3.4:8080"));
        assert_eq!(map_server(xml, 2), None);
    }
}
