//! Solving the hCaptcha Bigpoint sometimes puts on the login form:
//! the challenge read from the front page ([`detect`]), then a solver asked for a token, up to
//! [`ATTEMPTS`] times and [`SOLVE_TIMEOUT`] each, which the login posts with the username and
//! password ([`form_fields`]).
//!
//! The solvers: **Manual (your browser)**, a window the app opens for
//! someone at the PC to solve (the desktop app's, [`ManualSolver`]; none without a screen), and
//! **YesCaptcha**, a paid service (its `createTask` API), or any service with the same API at
//! [`Settings::api_url`] (a self-hosted solver). Manual has two guards: one
//! window at a time across all accounts, and none for [`NOBODY_THERE`] after one went unsolved,
//! until someone starts a login by hand ([`Captcha::someone_is_here`]), so reconnects don't open
//! windows nobody solves.

use std::future::Future;
use std::pin::Pin;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::api::{CaptchaProvider, CaptchaView, ProxyKind};
use crate::login::{json_i64, snippet};
use crate::proxy::Proxy;

/// How long a solver has for one try.
pub const SOLVE_TIMEOUT: Duration = Duration::from_secs(180);
/// Tries per login, the second only after a failure that may pass.
pub const ATTEMPTS: u32 = 2;
/// No captcha window after one timed out unsolved, for this long.
pub const NOBODY_THERE: Duration = Duration::from_secs(10 * 60);
/// Where the captcha window sends the token: `orbiter-captcha://done?t=<token>`.
pub const TOKEN_URL: &str = "orbiter-captcha://done";

const YESCAPTCHA: &str = "https://api.yescaptcha.com";
/// The first look for a service's answer, then every few seconds.
const FIRST_POLL: Duration = Duration::from_secs(5);
const POLL_EVERY: Duration = Duration::from_secs(3);

/// What a solver needs: the widget's sitekey and enterprise data, as the front page has them, the
/// page they're on, and the account it's for (to say so).
#[derive(Clone, Debug, PartialEq)]
pub struct Challenge {
    pub site_key: String,
    pub rq_data: Option<String>,
    pub invisible: bool,
    pub page_url: String,
    pub account: String,
    /// The account's proxy: the solver's calls and the window go through it, as the login.
    pub proxy: Option<Proxy>,
}

/// Why a solve failed, and whether another try may do better.
#[derive(Clone, Debug, PartialEq)]
pub struct Failure {
    pub message: String,
    pub retryable: bool,
}

impl Failure {
    pub fn fatal(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: false,
        }
    }

    fn retryable(message: impl Into<String>) -> Self {
        Self {
            message: message.into(),
            retryable: true,
        }
    }
}

pub type Solving = Pin<Box<dyn Future<Output = Result<String, Failure>> + Send>>;

/// A solver for someone at the PC: the app opens a window with the widget and gives back its
/// token. Dropping the future (timed out) closes the window.
pub trait ManualSolver: Send + Sync {
    fn solve(&self, challenge: Challenge) -> Solving;
}

/// The captcha settings, stored as `captcha.json`.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Solve captchas during login.
    pub enabled: bool,
    pub provider: CaptchaProvider,
    /// The YesCaptcha API key.
    pub api_key: String,
    /// A YesCaptcha-compatible API to use instead (a self-hosted solver). Empty for YesCaptcha.
    /// It is called directly, with the account's proxy passed in the task, so the solve still
    /// comes from the account's IP.
    pub api_url: String,
}

impl Default for Settings {
    /// On, solved by hand.
    fn default() -> Self {
        Self {
            enabled: true,
            provider: CaptchaProvider::Manual,
            api_key: String::new(),
            api_url: String::new(),
        }
    }
}

/// The solvers, their settings and the manual window's guards; one per server.
pub struct Captcha {
    manual: Option<Arc<dyn ManualSolver>>,
    settings: Mutex<Settings>,
    /// One captcha window at a time, across all accounts; first come, first served.
    window: tokio::sync::Semaphore,
    /// No window until then: the last one went unsolved.
    nobody_there_until: Mutex<Option<Instant>>,
    /// [`SOLVE_TIMEOUT`], shorter in tests.
    timeout: Duration,
}

impl Captcha {
    pub fn new(manual: Option<Arc<dyn ManualSolver>>, settings: Settings) -> Self {
        Self {
            manual,
            settings: Mutex::new(settings),
            window: tokio::sync::Semaphore::new(1),
            nobody_there_until: Mutex::new(None),
            timeout: SOLVE_TIMEOUT,
        }
    }

    pub fn settings(&self) -> Settings {
        self.settings.lock().unwrap().clone()
    }

    pub fn set_settings(&self, settings: Settings) {
        *self.settings.lock().unwrap() = settings;
    }

    /// The settings for the UI: the key only as whether there is one.
    pub fn view(&self) -> CaptchaView {
        let settings = self.settings();
        CaptchaView {
            enabled: settings.enabled,
            provider: settings.provider,
            has_key: !settings.api_key.is_empty(),
            api_url: settings.api_url.clone(),
            manual: self.manual.is_some(),
        }
    }

    /// A login started by hand: someone is at the PC, so a captcha window may open again.
    pub fn someone_is_here(&self) {
        *self.nobody_there_until.lock().unwrap() = None;
    }

    /// The token for `challenge`, by the configured solver.
    pub async fn solve(&self, challenge: Challenge) -> Result<String, String> {
        let settings = self.settings();
        let name = settings.provider.name();
        let usable = match settings.provider {
            CaptchaProvider::Manual => self.manual.is_some(),
            CaptchaProvider::YesCaptcha => true,
        };
        if !settings.enabled || !usable {
            return Err(if self.manual.is_some() {
                "Bigpoint wants a captcha solved. Turn on Captcha solver in the Accounts window, \
                 or use a session id."
            } else {
                "Bigpoint wants a captcha solved. Try again later, use a session id, or set up \
                 YesCaptcha under Captcha solver in the Accounts window."
            }
            .into());
        }
        tracing::info!(
            name = challenge.account,
            site_key = challenge.site_key,
            rq_data = challenge.rq_data.is_some(),
            invisible = challenge.invisible,
            "the login wants a captcha: solving with {name}"
        );
        let started = Instant::now();
        let mut last = Failure::fatal("unknown error");
        for attempt in 1..=ATTEMPTS {
            let result = match settings.provider {
                CaptchaProvider::Manual => self.by_hand(&challenge).await,
                CaptchaProvider::YesCaptcha => {
                    tokio::time::timeout(self.timeout, yescaptcha(&settings, &challenge))
                        .await
                        .unwrap_or_else(|_| {
                            Err(Failure::retryable(format!(
                                "not ready after {} s",
                                self.timeout.as_secs()
                            )))
                        })
                }
            };
            match result {
                Ok(token) => {
                    tracing::info!(
                        name = challenge.account,
                        "captcha solved by {name} in {} s",
                        started.elapsed().as_secs()
                    );
                    return Ok(token);
                }
                Err(failure) => {
                    tracing::warn!(
                        name = challenge.account,
                        "captcha attempt {attempt}/{ATTEMPTS} failed: {}",
                        failure.message
                    );
                    let retry = failure.retryable;
                    last = failure;
                    if !retry {
                        break;
                    }
                }
            }
        }
        Err(format!(
            "Captcha solving failed via {name}: {}",
            last.message
        ))
    }

    /// The desktop's window, one at a time, none while nobody seems to be there.
    async fn by_hand(&self, challenge: &Challenge) -> Result<String, Failure> {
        let Some(manual) = &self.manual else {
            return Err(Failure::fatal("Manual captcha needs the desktop app"));
        };
        let _window = match self.window.try_acquire() {
            Ok(permit) => permit,
            Err(_) => {
                tracing::info!(
                    name = challenge.account,
                    "captcha: waiting for another account's captcha window to finish"
                );
                (self.window.acquire().await)
                    .map_err(|_| Failure::fatal("the captcha window is gone"))?
            }
        };
        if let Some(until) = *self.nobody_there_until.lock().unwrap() {
            let left = until.saturating_duration_since(Instant::now());
            if !left.is_zero() {
                return Err(Failure::fatal(format!(
                    "The last captcha window was not solved, so no other is opened for {} min. \
                     Log in again when you are at the PC.",
                    left.as_secs().div_ceil(60)
                )));
            }
        }
        tracing::info!(
            name = challenge.account,
            "captcha: solve it in the window that opened"
        );
        match tokio::time::timeout(self.timeout, manual.solve(challenge.clone())).await {
            Ok(Ok(token)) => {
                self.someone_is_here();
                Ok(token)
            }
            Ok(Err(failure)) => Err(failure),
            Err(_) => {
                *self.nobody_there_until.lock().unwrap() = Some(Instant::now() + NOBODY_THERE);
                Err(Failure::fatal(format!(
                    "The captcha was not solved within {} s; the window was closed.",
                    self.timeout.as_secs()
                )))
            }
        }
    }
}

/// The front page's hCaptcha wall, if it has one: `Ok(None)` without a wall, `Err(excerpt)` for
/// a widget whose sitekey can't be read, with its markup to log.
///
/// The front page loads hCaptcha's `api.js` and styles `.bgcdw_captcha` on every visit; only a
/// widget (an element of either class, an hCaptcha frame, a `hcaptcha.render` call) or a sitekey
/// makes it a wall.
pub(crate) fn detect(
    html: &str,
    page_url: &str,
    account: &str,
) -> Result<Option<Challenge>, String> {
    let widget = widget_at(html);
    if widget.is_none() && !html.contains("hcaptcha") {
        return Ok(None);
    }
    let site_key = (attribute(html, "data-sitekey"))
        .or_else(|| attribute(html, "data-hcaptcha-sitekey"))
        .or_else(|| keyed(html, &["sitekey", "site_key"]))
        .or_else(|| url_param(html, "sitekey"));
    let site_key = match (site_key, widget) {
        (Some(key), _) => key,
        (None, None) => return Ok(None),
        (None, Some(at)) => return Err(excerpt(html, at)),
    };
    let rq_data = attribute(html, "data-rqdata").or_else(|| keyed(html, &["rqdata"]));
    let invisible = attribute(html, "data-size").as_deref() == Some("invisible");
    Ok(Some(Challenge {
        site_key,
        rq_data,
        invisible,
        page_url: page_url.to_owned(),
        account: account.to_owned(),
        proxy: None,
    }))
}

/// The fields the login posts: username and password, and a token as both `h-captcha-response`
/// and `g-recaptcha-response`.
pub(crate) fn form_fields<'a>(
    username: &'a str,
    password: &'a str,
    token: Option<&'a str>,
) -> Vec<(&'static str, &'a str)> {
    let mut fields = vec![("username", username), ("password", password)];
    if let Some(token) = token {
        fields.push(("h-captcha-response", token));
        fields.push(("g-recaptcha-response", token));
    }
    fields
}

/// Where the first hCaptcha widget is: an element of class `h-captcha` or `bgcdw_captcha`, an
/// hCaptcha frame, or a `hcaptcha.render` call.
fn widget_at(html: &str) -> Option<usize> {
    [
        class_at(html, "h-captcha"),
        class_at(html, "bgcdw_captcha"),
        html.find("hcaptcha.com/captcha"),
        html.find("hcaptcha.render"),
    ]
    .into_iter()
    .flatten()
    .min()
}

/// Where a tag's `class` names `class` (`class\s*=\s*["'][^"']*\b<cls>\b`).
fn class_at(html: &str, class: &str) -> Option<usize> {
    let mut from = 0;
    while let Some(at) = html[from..].find("class") {
        let start = from + at;
        from = start + "class".len();
        let Some(value) = quoted_after_equals(&html[from..]) else {
            continue;
        };
        if value.split_whitespace().any(|c| c == class) {
            return Some(start);
        }
    }
    None
}

/// The tag around `at` (or the script from there), on one line, at most 300 characters, with
/// `value`, `action` and `href` emptied: the widget's markup, to log without the page's tokens.
fn excerpt(html: &str, at: usize) -> String {
    let start = html[..at].rfind('<').unwrap_or(at);
    let end = html[at..].find('>').map_or(html.len(), |e| at + e + 1);
    let mut tag = html[start..end]
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ");
    for name in ["value", "action", "href"] {
        let mut from = 0;
        while let Some(found) = tag[from..].find(name) {
            let after = from + found + name.len();
            from = after;
            let Some(value) = quoted_after_equals(&tag[after..]) else {
                continue;
            };
            let begin = tag[after..].find(value).map_or(after, |v| after + v);
            tag.replace_range(begin..begin + value.len(), "…");
        }
    }
    tag.chars().take(300).collect()
}

/// A URL parameter's value: `?sitekey=...` or `&sitekey=...` (or after `#`), up to `&`, `#`, a
/// quote or whitespace.
fn url_param(html: &str, name: &str) -> Option<String> {
    let mut rest = html;
    while let Some(at) = rest.find(name) {
        let before = rest[..at].chars().next_back();
        rest = &rest[at + name.len()..];
        if !matches!(before, Some('?' | '&' | '#' | ';')) {
            continue;
        }
        let Some(value) = rest.strip_prefix('=') else {
            continue;
        };
        let end = value
            .find(|c: char| matches!(c, '&' | '#' | '"' | '\'' | '<' | '>') || c.is_whitespace())
            .unwrap_or(value.len());
        if end > 0 {
            return Some(value[..end].to_owned());
        }
    }
    None
}

/// The value of the first `name="..."` (or `'...'`) attribute.
pub(crate) fn attribute(html: &str, name: &str) -> Option<String> {
    let mut rest = html;
    while let Some(at) = rest.find(name) {
        // Not the tail of a longer name (`data-hcaptcha-sitekey` for `data-sitekey` is fine).
        let before = rest[..at].chars().next_back();
        rest = &rest[at + name.len()..];
        if before.is_some_and(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_') {
            continue;
        }
        if let Some(value) = quoted_after_equals(rest).filter(|v| !v.is_empty()) {
            return Some(value.to_owned());
        }
    }
    None
}

/// A key's value in script: `sitekey: "..."`, `'site_key' = '...'`.
fn keyed(html: &str, keys: &[&str]) -> Option<String> {
    for key in keys {
        let mut rest = html;
        while let Some(at) = rest.find(key) {
            rest = &rest[at + key.len()..];
            let after = rest.strip_prefix(['"', '\'']).unwrap_or(rest).trim_start();
            let Some(after) = after.strip_prefix([':', '=']) else {
                continue;
            };
            if let Some(value) = quoted(after.trim_start()).filter(|v| !v.is_empty()) {
                return Some(value.to_owned());
            }
        }
    }
    None
}

/// `  = "value"` → `value`.
fn quoted_after_equals(text: &str) -> Option<&str> {
    quoted(text.trim_start().strip_prefix('=')?.trim_start())
}

/// `"value"...` or `'value'...` → `value`.
fn quoted(text: &str) -> Option<&str> {
    let quote = text.chars().next().filter(|c| *c == '"' || *c == '\'')?;
    let body = &text[1..];
    Some(&body[..body.find(quote)?])
}

fn html_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// The script the captcha window runs on `https://www.darkorbit.com/` before the page's own: it
/// stops the page and writes a minimal one in its place, with the
/// widget for `challenge`; solved, it goes to [`TOKEN_URL`] with the token, which the app
/// catches. On the real origin, the widget passes hCaptcha's hostname check; the callbacks are
/// defined here, not in the written page, so the site's script policy can't block them.
pub fn window_script(challenge: &Challenge) -> String {
    let page = format!(
        "<!doctype html><html><head><meta charset=\"utf-8\"><title>Captcha · {account}</title>\
         <link rel=\"icon\" href=\"data:,\"><style>body{{font:14px system-ui,sans-serif;margin:16px;\
         text-align:center;background:#0c0c0e;color:#e4e4e7}}#w{{display:inline-block;margin-top:12px}}\
         </style></head><body><p id=\"m\">Captcha for <b>{account}</b></p><div id=\"w\"></div></body></html>",
        account = html_escape(&challenge.account),
    );
    let options = json!({
        "sitekey": challenge.site_key,
        "size": if challenge.invisible { "invisible" } else { "normal" },
    });
    let rq_data = challenge.rq_data.as_ref().map_or(Value::Null, |r| json!(r));
    format!(
        r#"(function () {{
  if (location.hostname !== "www.darkorbit.com" || window.__orbiterCaptcha) return;
  window.__orbiterCaptcha = true;
  var sent = false;
  function done(token) {{
    if (sent || !token) return;
    sent = true;
    document.getElementById("m").textContent = "Solved.";
    location.href = {token_url} + "?t=" + encodeURIComponent(token);
  }}
  window.orbiterCaptchaLoad = function () {{
    var options = {options};
    options.callback = done;
    var id = hcaptcha.render("w", options);
    var rqdata = {rq_data};
    if (rqdata) hcaptcha.setData(id, {{ rqdata: rqdata }});
    if (options.size === "invisible") hcaptcha.execute(id);
    // The callback may not come, so the token is polled for too.
    setInterval(function () {{ done(hcaptcha.getResponse(id)); }}, 2000);
  }};
  window.stop();
  document.open();
  document.write({page});
  document.close();
  var script = document.createElement("script");
  script.src = "https://js.hcaptcha.com/1/api.js?onload=orbiterCaptchaLoad&render=explicit";
  script.async = true;
  document.head.appendChild(script);
}})();"#,
        token_url = json!(TOKEN_URL),
        page = json!(page),
    )
}

/// The token of a [`TOKEN_URL`] navigation; `None` for any other.
pub fn token_of(url: &str) -> Option<String> {
    let url = reqwest::Url::parse(url).ok()?;
    if !url.as_str().starts_with(TOKEN_URL) {
        return None;
    }
    let token = url.query_pairs().find(|(k, _)| k == "t")?.1.into_owned();
    (!token.trim().is_empty()).then_some(token)
}

/// Where the createTask API is: [`Settings::api_url`] without a trailing slash, or YesCaptcha's.
fn api_base(api_url: &str) -> Option<String> {
    let url = api_url.trim().trim_end_matches('/');
    (!url.is_empty()).then(|| url.to_owned())
}

/// A token from YesCaptcha or the API at `api_url`: a task made, then its result asked for until
/// ready. YesCaptcha gets an `HCaptchaTaskProxyless` task through the account's proxy. Another
/// API is called directly and gets an `HCaptchaTask` with the proxy in it, when there is one.
async fn yescaptcha(settings: &Settings, challenge: &Challenge) -> Result<String, Failure> {
    let key = settings.api_key.trim();
    let base = api_base(&settings.api_url);
    if key.is_empty() {
        return Err(Failure::fatal("YesCaptcha: no API key configured"));
    }
    let proxied = base.as_ref().and(challenge.proxy.as_ref());
    let mut task = json!({
        "type": if proxied.is_some() { "HCaptchaTask" } else { "HCaptchaTaskProxyless" },
        "websiteURL": challenge.page_url,
        "websiteKey": challenge.site_key,
        "isInvisible": challenge.invisible,
    });
    if let Some(rq_data) = &challenge.rq_data {
        task["enterprisePayload"] = json!({ "rqdata": rq_data });
    }
    if let Some(proxy) = proxied {
        task["proxyType"] = json!(match proxy.kind {
            ProxyKind::Http => "http",
            ProxyKind::Socks5 => "socks5",
        });
        task["proxyAddress"] = json!(proxy.host);
        task["proxyPort"] = json!(proxy.port);
        if !proxy.username.is_empty() {
            task["proxyLogin"] = json!(proxy.username);
            task["proxyPassword"] = json!(proxy.password);
        }
    }
    // YesCaptcha sees the account's IP through its proxy. Another API gets the proxy in the task.
    let proxy = if base.is_some() {
        None
    } else {
        challenge.proxy.as_ref()
    };
    let base = base.as_deref();
    let created = api(
        base,
        "/createTask",
        json!({ "clientKey": key, "task": task }),
        proxy,
    )
    .await?;
    let task_id = match created.get("taskId") {
        Some(Value::String(id)) if !id.is_empty() => json!(id),
        Some(Value::Number(id)) => json!(id),
        _ => {
            return Err(Failure::retryable(format!(
                "YesCaptcha returned no taskId: {created}"
            )));
        }
    };
    tokio::time::sleep(FIRST_POLL).await;
    loop {
        let result = api(
            base,
            "/getTaskResult",
            json!({ "clientKey": key, "taskId": task_id }),
            proxy,
        )
        .await?;
        if let Some(found) = solution(&result) {
            return found;
        }
        tokio::time::sleep(POLL_EVERY).await;
    }
}

/// A `getTaskResult` answer: `None` while it's still processing.
fn solution(result: &Value) -> Option<Result<String, Failure>> {
    let ready = (result.get("status").and_then(Value::as_str))
        .is_some_and(|s| s.eq_ignore_ascii_case("ready"));
    if !ready {
        return None;
    }
    let solution = result.get("solution");
    let token = ["gRecaptchaResponse", "token", "text", "captchaResponse"]
        .iter()
        .find_map(|k| solution?.get(k)?.as_str().filter(|t| !t.trim().is_empty()));
    Some(match token {
        Some(token) => Ok(token.to_owned()),
        None => Err(Failure::retryable(format!(
            "YesCaptcha reported ready with no token: {result}"
        ))),
    })
}

/// The balance for `key` at YesCaptcha or the API at `api_url` (the Test key button). `None` if
/// it reports none.
pub async fn balance(key: &str, api_url: &str) -> Result<Option<f64>, String> {
    let key = key.trim();
    if key.is_empty() {
        return Err("Enter an API key first.".into());
    }
    let base = api_base(api_url);
    let answer = (api(
        base.as_deref(),
        "/getBalance",
        json!({ "clientKey": key }),
        None,
    )
    .await)
        .map_err(|f| f.message)?;
    Ok(answer.get("balance").and_then(crate::login::json_f64))
}

/// A JSON call to a createTask-style API (`base`, YesCaptcha's without one), with its `errorId`
/// checked. Through `proxy`, if any.
async fn api(
    base: Option<&str>,
    path: &str,
    body: Value,
    proxy: Option<&Proxy>,
) -> Result<Value, Failure> {
    let client = (crate::proxy::client_builder(proxy))
        .and_then(|b| b.timeout(Duration::from_secs(30)).build())
        .map_err(|e| Failure::fatal(e.to_string()))?;
    let response = (client
        .post(format!("{}{path}", base.unwrap_or(YESCAPTCHA)))
        .json(&body)
        .send()
        .await)
        .map_err(|e| Failure::retryable(format!("Solver API unreachable ({})", e.without_url())))?;
    let status = response.status();
    if status == reqwest::StatusCode::UNAUTHORIZED || status == reqwest::StatusCode::FORBIDDEN {
        return Err(Failure::fatal(format!(
            "Solver API rejected the API key (HTTP {})",
            status.as_u16()
        )));
    }
    let text = (response.text().await)
        .map_err(|e| Failure::retryable(format!("Solver API unreachable ({})", e.without_url())))?;
    if !status.is_success() {
        return Err(Failure::retryable(format!(
            "Solver API returned HTTP {}: {}",
            status.as_u16(),
            snippet(&text, 200)
        )));
    }
    let answer: Value = serde_json::from_str(&text).map_err(|_| {
        Failure::retryable(format!(
            "Solver API returned unparseable JSON: {}",
            snippet(&text, 200)
        ))
    })?;
    api_error(&answer).map_or(Ok(answer), Err)
}

/// The failure an answer reports by its `errorId`, if any.
fn api_error(answer: &Value) -> Option<Failure> {
    let id = (answer.get("errorId")).map_or(0, |v| json_i64(v).unwrap_or(1));
    if id == 0 {
        return None;
    }
    let code = (answer.get("errorCode").and_then(Value::as_str)).unwrap_or("");
    let description = (answer.get("errorDescription").and_then(Value::as_str)).unwrap_or("");
    let message = format!("YesCaptcha error {code}: {description}");
    Some(
        if ["NO_SLOT_AVAILABLE", "RATE_LIMIT", "SERVICE_UNAVAILABLE"]
            .iter()
            .any(|c| code.contains(c))
        {
            Failure::retryable(message)
        } else {
            Failure::fatal(message)
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOME: &str = "https://www.darkorbit.com/";

    #[test]
    fn no_wall_no_challenge() {
        let html = r#"<form name="bgcdw_login_form" action="x"><input name="username"></form>"#;
        assert_eq!(detect(html, HOME, "a"), Ok(None));
    }

    #[test]
    fn reads_bigpoints_wall() {
        let html = r#"<form name="bgcdw_login_form" class="bgcdw_login_form" action="https://sas.bpsecure.com/x">
            <div class="bgcdw_captcha h-captcha" data-sitekey="7ba4-key" data-rqdata="rq+/="></div>
            <script src="https://js.hcaptcha.com/1/api.js" async defer></script></form>"#;
        let challenge = detect(html, HOME, "pilot").unwrap().unwrap();
        assert_eq!(challenge.site_key, "7ba4-key");
        assert_eq!(challenge.rq_data.as_deref(), Some("rq+/="));
        assert!(!challenge.invisible);
        assert_eq!(challenge.page_url, HOME);
        assert_eq!(challenge.account, "pilot");
    }

    #[test]
    fn reads_other_markup() {
        // An invisible widget with single quotes; a sitekey in a script; the class among others.
        let html = "<div class='x h-captcha' data-hcaptcha-sitekey = 'k1' data-size='invisible'>";
        let challenge = detect(html, HOME, "a").unwrap().unwrap();
        assert_eq!(challenge.site_key, "k1");
        assert!(challenge.invisible);
        assert_eq!(challenge.rq_data, None);
        let script = r#"<script src="https://js.hcaptcha.com/1/api.js"></script>
            <script>render({ "sitekey": "k2", rqdata: 'r2' })</script>"#;
        let challenge = detect(script, HOME, "a").unwrap().unwrap();
        assert_eq!(
            (challenge.site_key.as_str(), challenge.rq_data.as_deref()),
            ("k2", Some("r2"))
        );
        // `h-captcha-response` isn't the `h-captcha` class.
        assert_eq!(
            detect(r#"<textarea class="h-captcha-response">"#, HOME, "a"),
            Ok(None)
        );
    }

    #[test]
    fn the_script_alone_is_no_wall() {
        // The front page as it is without a captcha: hCaptcha's script, a style for the widget.
        let html = r#"<script type="text/javascript" src="https://js.hcaptcha.com/1/api.js" charset="UTF-8"></script>
            <style>.bgcdw_login_form > .bgcdw_captcha { margin-top: 65px; }</style>
            <form name="bgcdw_login_form" method="post" class="bgcdw_login_form" action="https://sas.bpsecure.com/x?token=t">
            <div data-error-key="bgc.error.captcha.notsolved">Bitte l&ouml;se das Captcha.</div>
            <input id="bgcdw_login_form_username" name="username" type="text"></form>"#;
        assert_eq!(detect(html, HOME, "a"), Ok(None));
    }

    #[test]
    fn reads_the_sitekey_from_a_frame_or_a_render_call() {
        let frame = r#"<iframe src="https://newassets.hcaptcha.com/captcha/v1/abc/static/hcaptcha.html#frame=checkbox&amp;id=0&amp;sitekey=k3&amp;theme=light"></iframe>"#;
        assert_eq!(detect(frame, HOME, "a").unwrap().unwrap().site_key, "k3");
        let render =
            r#"<div id="w"></div><script>hcaptcha.render("w", { sitekey: "k4" })</script>"#;
        assert_eq!(detect(render, HOME, "a").unwrap().unwrap().site_key, "k4");
        let elsewhere =
            r#"<div class="bgcdw_captcha"></div><input type="hidden" data-sitekey="k5">"#;
        assert_eq!(
            detect(elsewhere, HOME, "a").unwrap().unwrap().site_key,
            "k5"
        );
    }

    #[test]
    fn a_wall_without_a_sitekey() {
        assert_eq!(
            detect(r#"<div class="bgcdw_captcha"></div>"#, HOME, "a"),
            Err(r#"<div class="bgcdw_captcha">"#.into())
        );
        // The excerpt is the widget's tag, without values that could carry a token.
        let html = "<input name=\"reloadToken\" value=\"secret1\">\n<div\n  class=\"h-captcha\" \
                    data-theme=\"dark\" value=\"secret2\" href='secret3'><a href=\"x\">";
        assert_eq!(
            detect(html, HOME, "a"),
            Err(r#"<div class="h-captcha" data-theme="dark" value="…" href='…'>"#.into())
        );
    }

    #[test]
    fn a_custom_api_url_replaces_yescaptchas() {
        assert_eq!(api_base(""), None);
        assert_eq!(api_base("  "), None);
        assert_eq!(
            api_base(" http://tollgate:8000/ ").as_deref(),
            Some("http://tollgate:8000")
        );
    }

    #[test]
    fn posts_the_token_twice() {
        assert_eq!(
            form_fields("u", "p", None),
            vec![("username", "u"), ("password", "p")]
        );
        assert_eq!(
            form_fields("u", "p", Some("t")),
            vec![
                ("username", "u"),
                ("password", "p"),
                ("h-captcha-response", "t"),
                ("g-recaptcha-response", "t"),
            ]
        );
    }

    #[test]
    fn the_window_script_carries_the_challenge() {
        let challenge = Challenge {
            site_key: "k\"1".into(),
            rq_data: Some("rq".into()),
            invisible: true,
            page_url: HOME.into(),
            account: "<b>pilot</b>".into(),
            proxy: None,
        };
        let script = window_script(&challenge);
        assert!(script.contains(r#""sitekey":"k\"1""#));
        assert!(script.contains(r#"var rqdata = "rq";"#));
        assert!(script.contains("&lt;b&gt;pilot&lt;/b&gt;"));
        assert!(!script.contains("<b>pilot"));
        assert!(script.contains("\"orbiter-captcha://done\""));
        let plain = window_script(&Challenge {
            rq_data: None,
            invisible: false,
            ..challenge
        });
        assert!(plain.contains("var rqdata = null;") && plain.contains(r#""size":"normal""#));
    }

    #[test]
    fn reads_the_token_back() {
        assert_eq!(
            token_of("orbiter-captcha://done?t=P1_ab%2Bc%3D").as_deref(),
            Some("P1_ab+c=")
        );
        assert_eq!(token_of("orbiter-captcha://done?t="), None);
        assert_eq!(token_of("https://www.darkorbit.com/?t=x"), None);
    }

    #[test]
    fn reads_yescaptchas_answers() {
        assert!(solution(&json!({"errorId": 0, "status": "processing"})).is_none());
        let ready =
            json!({"errorId": 0, "status": "ready", "solution": {"gRecaptchaResponse": "tok"}});
        assert_eq!(solution(&ready), Some(Ok("tok".into())));
        let other = json!({"status": "ready", "solution": {"token": "t2"}});
        assert_eq!(solution(&other), Some(Ok("t2".into())));
        assert!(solution(&json!({"status": "ready", "solution": {}})).is_some_and(|r| r.is_err()));
        assert_eq!(api_error(&json!({"errorId": 0, "taskId": "1"})), None);
        let busy = api_error(&json!({"errorId": 1, "errorCode": "ERROR_NO_SLOT_AVAILABLE"}));
        assert!(busy.is_some_and(|f| f.retryable));
        let bad = api_error(&json!({"errorId": 1, "errorCode": "ERROR_KEY_DOES_NOT_EXIST"}));
        assert!(bad.is_some_and(|f| !f.retryable));
    }

    struct Never;

    impl ManualSolver for Never {
        fn solve(&self, _: Challenge) -> Solving {
            Box::pin(std::future::pending())
        }
    }

    struct Closed;

    impl ManualSolver for Closed {
        fn solve(&self, _: Challenge) -> Solving {
            Box::pin(async { Err(Failure::fatal("closed")) })
        }
    }

    fn challenge() -> Challenge {
        Challenge {
            site_key: "k".into(),
            rq_data: None,
            invisible: false,
            page_url: HOME.into(),
            account: "a".into(),
            proxy: None,
        }
    }

    #[tokio::test]
    async fn an_unsolved_window_keeps_others_shut_until_someone_is_here() {
        let captcha = Captcha {
            timeout: Duration::from_millis(20),
            ..Captcha::new(Some(Arc::new(Never)), Settings::default())
        };
        let error = captcha.solve(challenge()).await.unwrap_err();
        assert!(error.contains("not solved within"), "{error}");
        let error = captcha.solve(challenge()).await.unwrap_err();
        assert!(error.contains("no other is opened for 10 min"), "{error}");
        captcha.someone_is_here();
        let error = captcha.solve(challenge()).await.unwrap_err();
        assert!(error.contains("not solved within"), "{error}");
    }

    #[tokio::test]
    async fn a_closed_window_is_not_tried_again() {
        let captcha = Captcha::new(Some(Arc::new(Closed)), Settings::default());
        assert_eq!(
            captcha.solve(challenge()).await,
            Err("Captcha solving failed via Manual (your browser): closed".into())
        );
    }

    #[tokio::test]
    async fn without_a_solver_it_says_what_to_do() {
        let headless = Captcha::new(None, Settings::default());
        let error = headless.solve(challenge()).await.unwrap_err();
        assert!(
            error.contains("session id") && error.contains("YesCaptcha"),
            "{error}"
        );
        let off = Captcha::new(
            Some(Arc::new(Closed)),
            Settings {
                enabled: false,
                ..Settings::default()
            },
        );
        let error = off.solve(challenge()).await.unwrap_err();
        assert!(error.contains("Turn on Captcha solver"), "{error}");
    }
}
