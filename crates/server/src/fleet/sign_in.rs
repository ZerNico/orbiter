//! Signing in to DarkOrbit's website in the background (a saved session id, else the password)
//! and the hangar switch done there while logged out.

use std::future::Future;
use std::pin::Pin;
use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{
    Account, Fleet, Hold, HoldWhy, Live, Login, NOT_IN_GAME, SavedSession, State, Status,
    SwitchFailed, WEB_CALL_TIMEOUT,
};
use crate::AbortOnDrop;
use crate::api::ApiError;
use crate::captcha::Captcha;
use crate::login::{self, Dosid, GameSession, LoginError};
use crate::proxy::Proxy;

/// The account is held offline 180 s at most for a hangar switch.
const SWITCH_TIMEOUT: Duration = Duration::from_secs(180);
/// A failed switch isn't asked for again this long…
pub(super) const SWITCH_BACKOFF: Duration = Duration::from_secs(600);
/// …and 30 min from the second in a row.
const SWITCH_BACKOFF_AGAIN: Duration = Duration::from_secs(1800);

/// Signs an account in.
pub(super) type SignIn = fn(SignInArgs) -> Pin<Box<dyn Future<Output = SignedIn> + Send>>;

/// What an account signs in with.
pub(super) struct SignInArgs {
    pub(super) login: Login,
    pub(super) proxy: Option<Proxy>,
    /// The session it saved last time, if any.
    pub(super) saved: Option<Dosid>,
    /// The map to join if not login.php's (after a jump to another game server).
    pub(super) map: Option<u32>,
    /// Solves a captcha for it, by `name`.
    pub(super) captcha: Arc<Captcha>,
    pub(super) name: String,
    pub(super) backpage: login::Backpage,
}

pub(super) type SignedIn = Result<(Dosid, GameSession), LoginError>;

/// The account's web session, as saved.
pub(super) fn saved_dosid(account: &Account) -> Option<Dosid> {
    match &account.login {
        Login::Sid { sid } => account.server.map(|server| Dosid {
            server: server.id().to_owned(),
            dosid: sid.clone(),
            unity: false,
            proxy: account.route(),
        }),
        Login::Password { .. } => account.session.as_ref().map(|s| Dosid {
            server: s.server.clone(),
            dosid: s.dosid.clone(),
            unity: true,
            proxy: account.route(),
        }),
    }
}

/// The hangar switch while logged out: `activate.php` up to three times, each checked
/// against login.php's hangars up to six times. A Unity session ends with its game connection,
/// so a dead one is made anew with the password (once): switched, that one's given back.
pub(super) async fn switch(
    saved: Option<Dosid>,
    password: Option<Login>,
    proxy: Option<&Proxy>,
    target: i64,
    captcha: &Captcha,
    name: &str,
) -> Result<Option<Dosid>, String> {
    const TRIES: u32 = 3;
    const CHECKS: u32 = 6;
    tokio::time::sleep(Duration::from_secs(3)).await;
    let mut password = password;
    let mut dosid = match saved {
        Some(dosid) => dosid,
        None => fresh(password.take(), proxy, captcha, name).await?,
    };
    let dosid = &mut dosid;
    let had_password = password.is_some();
    let mut refused: Option<String> = None;
    for attempt in 1..=TRIES {
        tracing::info!("switching to hangar {target} (attempt {attempt})");
        let answer =
            tokio::time::timeout(WEB_CALL_TIMEOUT, login::activate_hangar(dosid, target)).await;
        match answer {
            Ok(Ok(Ok(()))) => {
                tokio::time::sleep(Duration::from_secs(8)).await;
                for check in 1..=CHECKS {
                    match tokio::time::timeout(WEB_CALL_TIMEOUT, login::game_session(dosid, None))
                        .await
                    {
                        Ok(Ok(s)) if s.active_hangar() == Some(target) => {
                            let renewed = had_password && password.is_none();
                            return Ok(renewed.then(|| dosid.clone()));
                        }
                        Ok(Ok(s)) => tracing::info!(
                            "verify {check}/{CHECKS}: still on hangar {:?}",
                            s.active_hangar()
                        ),
                        Ok(Err(e)) => tracing::info!("verify {check}/{CHECKS}: {e}"),
                        Err(_) => tracing::info!("verify {check}/{CHECKS}: no answer"),
                    }
                    tokio::time::sleep(Duration::from_secs(8)).await;
                }
                tokio::time::sleep(Duration::from_secs(4)).await;
            }
            Ok(Ok(Err(answer))) => {
                if refused.as_ref() == Some(&answer) {
                    return Err(format!("refused twice: {answer}"));
                }
                tracing::warn!("activate.php refused hangar {target}: {answer}");
                refused = Some(answer);
                tokio::time::sleep(Duration::from_secs(15)).await;
            }
            Ok(Err(LoginError::Expired)) if password.is_some() => {
                tracing::info!("the web session expired: signing in again");
                *dosid = fresh(password.take(), proxy, captcha, name).await?;
            }
            Ok(Err(LoginError::Expired)) => return Err("the web session expired".into()),
            Ok(Err(e)) => {
                tracing::warn!("activate.php: {e}");
                tokio::time::sleep(Duration::from_secs(15)).await;
            }
            Err(_) => {
                let secs = WEB_CALL_TIMEOUT.as_secs();
                tracing::warn!("activate.php: no answer in {secs} s");
                tokio::time::sleep(Duration::from_secs(15)).await;
            }
        }
    }
    Err("no switch after three tries".into())
}

/// A new session, by the password.
pub(super) async fn fresh(
    login: Option<Login>,
    proxy: Option<&Proxy>,
    captcha: &Captcha,
    name: &str,
) -> Result<Dosid, String> {
    match login {
        Some(Login::Password { username, password }) => {
            (login::log_in(&username, &password, captcha, name, proxy).await)
                .map_err(|e| format!("signing in again: {e}"))
        }
        _ => Err("the web session expired".into()),
    }
}

/// Reuses the saved session while it works, else logs in with the password.
pub(super) async fn sign_in(args: SignInArgs) -> SignedIn {
    let SignInArgs {
        login,
        proxy,
        saved,
        map,
        captcha,
        name,
        backpage,
    } = args;
    if let Some(address) = login::test_server() {
        let sid = match &login {
            Login::Sid { sid } => Some(sid.as_str()),
            Login::Password { .. } => None,
        };
        return Ok(login::test_sign_in(&address, sid, saved, map).await);
    }
    if let Some(dosid) = saved {
        match login::game_session(&dosid, map).await {
            Ok(session) => return Ok((dosid, session)),
            Err(LoginError::Expired) => tracing::info!("the saved session expired"),
            Err(error) => return Err(error),
        }
    }
    match login {
        Login::Password { username, password } => {
            let dosid =
                login::log_in(&username, &password, &captcha, &name, proxy.as_ref()).await?;
            login::ensure_company(&dosid, &backpage).await?;
            let session = login::game_session(&dosid, map).await?;
            Ok((dosid, session))
        }
        Login::Sid { .. } => Err(LoginError::Expired),
    }
}

impl Fleet {
    /// Starts signing `id` in, in the background; `start` the bot once connected.
    pub(super) fn connect(self: &Arc<Self>, state: &mut State, id: &str, start: bool) {
        let Some(task) = self.sign_in_task(state, id, None, Duration::ZERO) else {
            return;
        };
        // Whatever ran for the account before stops: a fresh start.
        state.live.remove(id);
        let fresh = state.fresh_live(id);
        *state.live_mut(id) = Live {
            status: Status::Connecting,
            task: Some(task),
            running: start,
            ..fresh
        };
        self.upserted(state, id);
    }

    /// Signs `id` in, in the background after `delay`, to join `map` if given;
    /// [`Fleet::connected`] goes on.
    pub(super) fn sign_in_task(
        self: &Arc<Self>,
        state: &State,
        id: &str,
        map: Option<u32>,
        delay: Duration,
    ) -> Option<AbortOnDrop> {
        let account = state.find(id).ok()?.clone();
        let saved = saved_dosid(&account);
        let backpage = (state.profiles.get(&account.profile))
            .map(|p| login::Backpage {
                company: p.train_builder.company.faction(),
                lang: Some(p.misc.backpage_language.clone()).filter(|l| !l.is_empty()),
            })
            .unwrap_or_default();
        // Weak, so a sign-in waiting on a captcha doesn't keep a closed fleet around.
        let fleet = Arc::downgrade(self);
        let (sign_in, captcha) = (self.sign_in, Arc::clone(&self.captcha));
        let task_id = id.to_owned();
        let span = tracing::info_span!(parent: None, "sign_in", account = %id);
        let task = tokio::spawn(tracing::Instrument::instrument(
            async move {
                tokio::time::sleep(delay).await;
                let result = sign_in(SignInArgs {
                    proxy: account.route(),
                    login: account.login,
                    saved,
                    map,
                    captcha,
                    name: account.name,
                    backpage,
                })
                .await;
                if let Some(fleet) = fleet.upgrade() {
                    fleet.connected(&task_id, result);
                }
            },
            span,
        ));
        Some(AbortOnDrop::new(task.abort_handle()))
    }

    /// Ends a connect: Online (or Running) with the session, or Offline with the problem.
    pub(super) fn connected(self: &Arc<Self>, id: &str, result: SignedIn) {
        let mut state = self.state.lock().unwrap();
        if state.status_of(id) != Status::Connecting {
            return; // Disconnected meanwhile.
        }
        let Ok(account) = state.find(id).cloned() else {
            return;
        };
        let silence =
            (state.profiles.get(&account.profile)).map_or(10, |p| p.misc.reconnect_after_silence_s);
        let blocked = state.switch_failed.get(id).map(|f| f.until);
        let live = state.live_mut(id);
        live.task = None;
        match result {
            Ok((dosid, session)) => {
                tracing::info!(
                    account = %id,
                    name = account.name,
                    server = dosid.server,
                    unity = session.mini_client,
                    "signed in"
                );
                if let Some(active) = (session.active_hangar())
                    .and_then(|a| session.hangars.iter().find(|h| h.id == a))
                {
                    tracing::info!(
                        account = %id,
                        "{} hangars, on {} ({})",
                        session.hangars.len(),
                        active.id,
                        active.ship
                    );
                }
                live.session = Some((dosid.server.clone(), session.clone()));
                // Ours on that game server from now on, running or not.
                if let Ok(user_id) = session.user_id.parse() {
                    state.hub.join(id, &dosid.server, user_id);
                }
                let live = state.live_mut(id);
                let silence = Duration::from_secs(u64::from(silence));
                self.join(&account, &session, live, silence, blocked);
                let saved = SavedSession::from(&dosid);
                if matches!(account.login, Login::Password { .. })
                    && account.session.as_ref() != Some(&saved)
                {
                    // Not fatal: the account is connected, it just logs in again next time.
                    let _ = self.edit_account(&mut state, id, |a| a.session = Some(saved));
                }
            }
            Err(error) => {
                tracing::warn!(account = %id, "connecting failed: {error}");
                // Down or unreachable it tries on; a refusal needs the user in the end. A bot
                // to run tries on from its first sign-in too (the network not up yet at boot).
                let down = matches!(error, LoginError::Maintenance | LoginError::Network(_));
                if live.lost_since.is_some() || (live.running && down) {
                    self.reconnect(&mut state, id, error.to_string(), !down);
                    return;
                }
                live.status = Status::Offline;
                live.close_connection();
                live.stop_bot();
                live.problem = Some(match (&account.login, &error) {
                    (Login::Sid { .. }, LoginError::Expired) => {
                        "The session id expired: paste a new one.".into()
                    }
                    _ => error.to_string(),
                });
            }
        }
        self.upserted(&state, id);
    }

    /// Logs `id` out to fly the ship in `target`,
    /// `here`: where the ship stands, no flight to safety first. Once out, the hangar is
    /// switched over the web and the account logs back in.
    pub(super) fn hangar_switch(
        self: &Arc<Self>,
        state: &mut State,
        id: &str,
        target: i64,
        here: bool,
    ) -> Result<(), ApiError> {
        if state.status_of(id) != Status::Online {
            return Err(ApiError::new(NOT_IN_GAME));
        }
        if state.holds.contains_key(id) {
            return Err(ApiError::new("The account is held offline"));
        }
        let hangars = (state.live.get(id))
            .and_then(|l| l.session.as_ref())
            .map(|(_, s)| s.hangars.clone())
            .unwrap_or_default();
        let Some(hangar) = hangars.iter().find(|h| h.id == target) else {
            return Err(ApiError::new(format!(
                "Hangar {target} isn't one of this account's"
            )));
        };
        if hangar.active {
            tracing::info!(account = %id, "already on hangar {target}");
            return Ok(());
        }
        tracing::info!(account = %id, "switching to hangar {target} ({}): logging out", hangar.ship);
        let why = HoldWhy::Hangar {
            target,
            here,
            switching: None,
        };
        self.hold(state, id, why, None);
        Ok(())
    }

    /// Logged out: `target` made the active hangar over the web, checked, and the account
    /// logged back in, on the old ship if that failed (three tries 12 s apart at least, 15 s
    /// after a refusal, six checks 8 s apart).
    pub(super) fn switch_logged_out(self: &Arc<Self>, state: &mut State, id: &str, target: i64) {
        let account = state.find(id).ok();
        let password = account
            .map(|a| a.login.clone())
            .filter(|l| matches!(l, Login::Password { .. }));
        let saved = account.and_then(saved_dosid);
        if saved.is_none() && password.is_none() {
            tracing::warn!(account = %id, "no session to switch the hangar with");
            self.switched(state, id, target, false);
            return;
        }
        let name = account.map(|a| a.name.clone()).unwrap_or_default();
        let proxy = account.and_then(Account::route);
        let captcha = Arc::clone(&self.captcha);
        let fleet = Arc::downgrade(self);
        let task_id = id.to_owned();
        let span = tracing::info_span!(parent: None, "hangar_switch", account = %id);
        let task = tokio::spawn(tracing::Instrument::instrument(
            async move {
                let switched = tokio::time::timeout(
                    SWITCH_TIMEOUT,
                    switch(saved, password, proxy.as_ref(), target, &captcha, &name),
                )
                .await
                .unwrap_or_else(|_| Err(format!("not done in {} s", SWITCH_TIMEOUT.as_secs())));
                match &switched {
                    Ok(_) => tracing::info!(account = %task_id, "now on hangar {target}"),
                    Err(why) => tracing::warn!(account = %task_id, "hangar switch failed: {why}"),
                }
                if let Some(fleet) = fleet.upgrade() {
                    let mut state = fleet.state.lock().unwrap();
                    // A session made anew is kept, not tried dead next time.
                    if let Ok(Some(dosid)) = &switched {
                        let _ = fleet.edit_account(&mut state, &task_id, |a| {
                            a.session = Some(SavedSession::from(dosid));
                        });
                    }
                    fleet.switched(&mut state, &task_id, target, switched.is_ok());
                }
            },
            span,
        ));
        if let Some(Hold {
            why: HoldWhy::Hangar { switching, .. },
            ..
        }) = state.holds.get_mut(id)
        {
            *switching = Some(AbortOnDrop::new(task.abort_handle()));
        }
    }

    /// A hangar switch over: back in (on the old ship if it failed, not asked again for 10
    /// min), or held offline if the profile says Disconnect account meanwhile.
    pub(super) fn switched(self: &Arc<Self>, state: &mut State, id: &str, target: i64, ok: bool) {
        if ok {
            state.switch_failed.remove(id);
        } else {
            let count = state.switch_failed.get(id).map_or(0, |f| f.count) + 1;
            let wait = if count >= 2 {
                SWITCH_BACKOFF_AGAIN
            } else {
                SWITCH_BACKOFF
            };
            let until = Instant::now() + wait;
            state
                .switch_failed
                .insert(id.to_owned(), SwitchFailed { until, count });
        }
        let Some(Hold {
            why:
                HoldWhy::Hangar {
                    target: t,
                    switching,
                    ..
                },
            ..
        }) = state.holds.get_mut(id)
        else {
            return;
        };
        if *t != target {
            return;
        }
        // The task is ending itself: not stopped by its own hold going.
        if let Some(task) = switching.as_mut() {
            task.disarm();
        }
        let account_off = (state.own_profile(id)).is_some_and(|p| p.misc.disconnect_account);
        if account_off {
            if let Some(hold) = state.holds.get_mut(id) {
                (hold.why, hold.back, hold.until) = (HoldWhy::Account, false, None);
            }
            self.upserted(state, id);
            return;
        }
        if let Some(hold) = state.holds.get_mut(id) {
            hold.until = None;
        }
        self.release(state, id);
    }
}
