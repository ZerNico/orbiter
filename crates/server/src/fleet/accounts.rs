//! An account's own calls: added, edited, connected, started, its stats and gate timers; and the
//! captcha solver's and NaNaClient's settings, shared by every account.

use std::sync::Arc;

use super::{CAPTCHA_FILE, Fleet, NANA_FILE, State, Status, account_from, no_such, unix_ms};
use crate::api::{
    AccountInput, ApiError, CaptchaProvider, DailyReset, FleetEvent, Reply, RuleKind,
};
use crate::game;
use crate::nana;
use crate::store::random_id;

impl Fleet {
    pub(super) fn create_account(
        &self,
        state: &mut State,
        account: AccountInput,
    ) -> Result<Reply, ApiError> {
        let id = random_id();
        let new = account_from(id.clone(), account, None, &state.profiles, &state.groups)?;
        let mut accounts = state.accounts.clone();
        accounts.push(new);
        self.save(state, accounts)?;
        self.upserted(state, &id);
        Ok(Reply::CreateAccount { id })
    }

    pub(super) fn update_account(
        &self,
        state: &mut State,
        id: String,
        account: AccountInput,
    ) -> Result<Reply, ApiError> {
        let mut accounts = state.accounts.clone();
        let existing = accounts
            .iter_mut()
            .find(|a| a.id == id)
            .ok_or_else(no_such)?;
        *existing = account_from(
            id.clone(),
            account,
            Some(existing),
            &state.profiles,
            &state.groups,
        )?;
        self.save(state, accounts)?;
        self.upserted(state, &id);
        Ok(Reply::UpdateAccount {})
    }

    pub(super) fn delete_account(&self, state: &mut State, id: String) -> Result<Reply, ApiError> {
        if state.status_of(&id) != Status::Offline {
            return Err(ApiError::new("Disconnect the account before deleting it"));
        }
        let mut accounts = state.accounts.clone();
        accounts.retain(|a| a.id != id);
        if accounts.len() == state.accounts.len() {
            return Err(no_such());
        }
        self.save(state, accounts)?;
        self.removed(state, id);
        Ok(Reply::DeleteAccount {})
    }

    pub(super) fn connect_account(
        self: &Arc<Self>,
        state: &mut State,
        id: String,
    ) -> Result<Reply, ApiError> {
        let start = state.find(&id)?.options.start_on_connect;
        self.captcha.someone_is_here();
        if let Some(hold) = state.holds.get(&id) {
            return Err(ApiError::new(hold.why.say()));
        }
        if state.status_of(&id) == Status::Offline {
            self.connect(state, &id, start);
        }
        Ok(Reply::ConnectAccount {})
    }

    pub(super) fn disconnect_account(
        self: &Arc<Self>,
        state: &mut State,
        id: String,
    ) -> Result<Reply, ApiError> {
        state.find(&id)?;
        self.disconnect(state, &id);
        Ok(Reply::DisconnectAccount {})
    }

    pub(super) fn start_account(
        self: &Arc<Self>,
        state: &mut State,
        id: String,
    ) -> Result<Reply, ApiError> {
        state.find(&id)?;
        self.start(state, &id)?;
        Ok(Reply::StartAccount {})
    }

    pub(super) fn stop_account(
        self: &Arc<Self>,
        state: &mut State,
        id: String,
    ) -> Result<Reply, ApiError> {
        state.find(&id)?;
        self.stop(state, &id);
        Ok(Reply::StopAccount {})
    }

    pub(super) fn reset_stats(&self, state: &mut State, id: String) -> Result<Reply, ApiError> {
        state.find(&id)?;
        if let Some(stats) = state.stats.get(&id) {
            stats.lock().unwrap().reset();
            self.write_stats(state);
        }
        self.upserted(state, &id);
        Ok(Reply::ResetStats {})
    }

    pub(super) fn reset_deaths(&self, state: &mut State, id: String) -> Result<Reply, ApiError> {
        state.find(&id)?;
        if let Some(stats) = state.stats.get(&id) {
            stats.lock().unwrap().reset_deaths();
            self.write_stats(state);
        }
        self.upserted(state, &id);
        Ok(Reply::ResetDeaths {})
    }

    pub(super) fn set_daily_reset(
        &self,
        state: &mut State,
        id: String,
        reset: DailyReset,
    ) -> Result<Reply, ApiError> {
        state.find(&id)?;
        if reset.hour > 23 {
            return Err(ApiError::new("The daily reset is an hour, 0 to 23"));
        }
        state.gates.entry(id.clone()).or_default().daily_reset = reset;
        self.save_gates(state);
        self.upserted(state, &id);
        Ok(Reply::SetDailyReset {})
    }

    pub(super) fn reset_gate_timer(
        &self,
        state: &mut State,
        id: String,
        kind: RuleKind,
    ) -> Result<Reply, ApiError> {
        state.find(&id)?;
        let gate = kind
            .gate_key()
            .ok_or_else(|| ApiError::new(format!("{} has no timer", kind.label())))?;
        let wall = unix_ms();
        let gates = state.gates.entry(id.clone()).or_default();
        if gates.apply(&game::gates::clear(gate), wall) {
            self.save_gates(state);
        }
        tracing::info!(account = %id, "{}'s timer reset: due again now", kind.label());
        self.upserted(state, &id);
        Ok(Reply::ResetGateTimer {})
    }

    pub(super) fn save_captcha(
        &self,
        enabled: bool,
        provider: CaptchaProvider,
        api_key: Option<String>,
        api_url: String,
    ) -> Result<Reply, ApiError> {
        let api_url = api_url.trim().trim_end_matches('/').to_owned();
        if !api_url.is_empty() && reqwest::Url::parse(&api_url).is_err() {
            return Err(ApiError::new("The API URL looks like http://host:port"));
        }
        let mut settings = self.captcha.settings();
        settings.enabled = enabled;
        settings.provider = provider;
        settings.api_url = api_url;
        if let Some(key) = api_key {
            settings.api_key = key.trim().to_owned();
        }
        self.write(CAPTCHA_FILE, "captcha solver's settings", &settings)?;
        self.captcha.set_settings(settings);
        let _ = self.emit(FleetEvent::Captcha {
            captcha: self.captcha.view(),
        });
        Ok(Reply::SaveCaptcha {})
    }

    pub(super) fn save_nana(&self, path: String, key: Option<String>) -> Result<Reply, ApiError> {
        let mut settings = self.nana.lock().unwrap().clone();
        settings.path = path.trim().to_owned();
        if let Some(key) = key {
            let key = key.trim().to_uppercase();
            if !key.is_empty() && !nana::valid_key(&key) {
                return Err(ApiError::new("A key looks like XXXX-XXXX-XXXX-XXXX"));
            }
            settings.key = key;
        }
        self.write(NANA_FILE, "NaNaClient settings", &settings)?;
        let view = settings.view(self.desktop);
        *self.nana.lock().unwrap() = settings;
        let _ = self.emit(FleetEvent::Nana { nana: view });
        Ok(Reply::SaveNana {})
    }
    pub(super) fn death_replays(&self, state: &mut State, id: String) -> Result<Reply, ApiError> {
        state.find(&id)?;
        let dir = self.data.path().join(super::files::RECORDINGS);
        Ok(Reply::DeathReplays {
            saved: crate::replay::deaths(&dir, &id),
        })
    }
}
