//! One operator, one session cookie. The cookie is `<expiry>.<hmac>`, so there's no session
//! table and sessions survive restarts. It is HttpOnly and SameSite=Strict, so other websites
//! can't use it, and every API route but login and health requires it.
//!
//! The cookie comes from `POST /api/auth/login` with either the operator password
//! (`ORBITER_PASSWORD`) or a one-time login code the server hands out (logged by the headless
//! binary, passed to its window by the desktop app).

use std::sync::Mutex;
use std::time::Duration;

use axum::http::header::COOKIE;
use axum::http::{HeaderMap, HeaderValue};
use hmac::{Hmac, KeyInit, Mac};
use sha2::{Digest, Sha256};

use crate::store::{hex, random_bytes};

const COOKIE_NAME: &str = "orbiter_session";
const SESSION_DAYS: u64 = 30;
/// A failed login waits this long, and logins run one at a time, so guessing is slow.
const FAILED_LOGIN_DELAY: Duration = Duration::from_secs(1);

pub struct Auth {
    key: [u8; 32],
    password: Option<String>,
    /// Every request counts as logged in: a reverse proxy in front does the login.
    open: bool,
    /// The current one-time login code; using it consumes it.
    code: Mutex<Option<String>>,
    login: tokio::sync::Mutex<()>,
}

impl Auth {
    pub fn new(key: [u8; 32], password: Option<String>) -> Self {
        Self {
            key,
            password,
            open: false,
            code: Mutex::new(None),
            login: tokio::sync::Mutex::new(()),
        }
    }

    /// Without a login of its own, for behind a proxy that does it (`ORBITER_AUTH=none`).
    pub fn without_login(self) -> Self {
        Self { open: true, ..self }
    }

    /// A new one-time login code. It replaces the previous one.
    pub fn issue_code(&self) -> String {
        let code = hex(&random_bytes::<16>());
        *self.code.lock().unwrap() = Some(code.clone());
        code
    }

    /// Checks `secret` against the password and the login code. On success returns the
    /// `Set-Cookie` value for a new session.
    pub async fn login(&self, secret: &str, headers: &HeaderMap) -> Option<HeaderValue> {
        self.attempt(secret, true, headers).await
    }

    /// Like [`Self::login`], but only the login code works: for links, where a password
    /// doesn't belong.
    pub async fn login_with_code(&self, code: &str, headers: &HeaderMap) -> Option<HeaderValue> {
        self.attempt(code, false, headers).await
    }

    async fn attempt(
        &self,
        secret: &str,
        password_allowed: bool,
        headers: &HeaderMap,
    ) -> Option<HeaderValue> {
        let _one_at_a_time = self.login.lock().await;
        let password_ok =
            password_allowed && self.password.as_deref().is_some_and(|p| same(p, secret));
        let code_ok = {
            let mut code = self.code.lock().unwrap();
            let ok = code.as_deref().is_some_and(|c| same(c, secret));
            if ok {
                *code = None;
            }
            ok
        };
        if password_ok || code_ok {
            tracing::info!(
                "logged in with the {}",
                if code_ok { "login code" } else { "password" }
            );
            Some(self.session_cookie(headers))
        } else {
            tracing::warn!("a login failed");
            tokio::time::sleep(FAILED_LOGIN_DELAY).await;
            None
        }
    }

    pub fn is_authed(&self, headers: &HeaderMap) -> bool {
        self.open || session_from(headers).is_some_and(|value| self.verify(value, now()))
    }

    fn session_cookie(&self, headers: &HeaderMap) -> HeaderValue {
        let expiry = now() + SESSION_DAYS * 24 * 60 * 60;
        let value = format!("{expiry}.{}", hex(&self.sign(expiry)));
        // `Secure` only behind https: WebKit drops Secure cookies on http://127.0.0.1.
        let https = headers
            .get("x-forwarded-proto")
            .is_some_and(|p| p == "https");
        let cookie = format!(
            "{COOKIE_NAME}={value}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
            SESSION_DAYS * 24 * 60 * 60,
            if https { "; Secure" } else { "" },
        );
        HeaderValue::from_str(&cookie).expect("the cookie is ASCII")
    }

    fn verify(&self, value: &str, now: u64) -> bool {
        let Some((expiry, signature)) = value.split_once('.') else {
            return false;
        };
        let Ok(expiry) = expiry.parse::<u64>() else {
            return false;
        };
        expiry > now && same(signature, &hex(&self.sign(expiry)))
    }

    fn sign(&self, expiry: u64) -> [u8; 32] {
        let mut mac = Hmac::<Sha256>::new_from_slice(&self.key).expect("any key length works");
        mac.update(&expiry.to_be_bytes());
        mac.finalize().into_bytes().into()
    }
}

/// Compares two secrets without leaking where they differ: comparing their hashes takes the
/// same time whatever the inputs share.
fn same(a: &str, b: &str) -> bool {
    Sha256::digest(a) == Sha256::digest(b)
}

fn session_from(headers: &HeaderMap) -> Option<&str> {
    headers
        .get_all(COOKIE)
        .iter()
        .filter_map(|h| h.to_str().ok())
        .flat_map(|h| h.split(';'))
        .find_map(|c| c.trim().strip_prefix(COOKIE_NAME)?.strip_prefix('='))
}

fn now() -> u64 {
    crate::clock::unix_secs()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Turns a `Set-Cookie` value into the `Cookie` header a browser would send back.
    fn cookie_header(set_cookie: &HeaderValue) -> HeaderMap {
        let pair = set_cookie.to_str().unwrap().split(';').next().unwrap();
        HeaderMap::from_iter([(COOKIE, HeaderValue::from_str(pair).unwrap())])
    }

    fn auth() -> Auth {
        Auth::new([7; 32], Some("hunter2".into()))
    }

    #[tokio::test]
    async fn password_login_gives_a_working_session() {
        let auth = auth();
        let cookie = auth.login("hunter2", &HeaderMap::new()).await.unwrap();
        assert!(auth.is_authed(&cookie_header(&cookie)));
        assert!(!cookie.to_str().unwrap().contains("Secure"));
    }

    #[tokio::test]
    async fn code_works_once() {
        let auth = auth();
        let code = auth.issue_code();
        assert!(auth.login(&code, &HeaderMap::new()).await.is_some());
        assert!(auth.login(&code, &HeaderMap::new()).await.is_none());
    }

    #[tokio::test]
    async fn links_take_codes_but_not_the_password() {
        let auth = auth();
        assert!(
            auth.login_with_code("hunter2", &HeaderMap::new())
                .await
                .is_none()
        );
        let code = auth.issue_code();
        assert!(
            auth.login_with_code(&code, &HeaderMap::new())
                .await
                .is_some()
        );
    }

    #[tokio::test]
    async fn wrong_secret_fails() {
        assert!(auth().login("nope", &HeaderMap::new()).await.is_none());
    }

    #[test]
    fn tampered_or_expired_sessions_fail() {
        let auth = auth();
        let good = format!("{}.{}", 2000, hex(&auth.sign(2000)));
        assert!(auth.verify(&good, 1000));
        assert!(!auth.verify(&good, 3000), "expired");
        assert!(
            !auth.verify(&format!("{}.{}", 9999, hex(&auth.sign(2000))), 1000),
            "tampered"
        );
        assert!(!Auth::new([8; 32], None).verify(&good, 1000), "other key");
    }

    #[tokio::test]
    async fn secure_only_behind_https() {
        let headers = HeaderMap::from_iter([(
            "x-forwarded-proto".parse().unwrap(),
            HeaderValue::from_static("https"),
        )]);
        let cookie = auth().login("hunter2", &headers).await.unwrap();
        assert!(cookie.to_str().unwrap().ends_with("; Secure"));
    }

    #[test]
    fn without_login_every_request_is_authed() {
        assert!(!auth().is_authed(&HeaderMap::new()));
        assert!(auth().without_login().is_authed(&HeaderMap::new()));
    }
}
