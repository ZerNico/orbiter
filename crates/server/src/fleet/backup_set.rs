//! The accounts' backup set (Accounts → Export…/Import…): written to a password-protected file
//! (see [`crate::backup`]), read back and applied, adding or replacing accounts.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::{Account, Fleet, Login, Status, default_profile};
use crate::api::{
    AccountOptions, AccountRotation, ApiError, BackupAccount, Profile, Reply, Server,
};
use crate::backup;
use crate::proxy::Proxy;
use crate::store::random_id;

/// An account as a backup file carries it: its login, server, options,
/// profile and Auto Rotation, its proxy if asked for; not its id or session.
#[derive(Serialize, Deserialize)]
pub(super) struct Portable {
    pub(super) name: String,
    #[serde(default)]
    pub(super) server: Option<Server>,
    pub(super) login: Login,
    #[serde(default)]
    pub(super) options: AccountOptions,
    pub(super) profile: String,
    #[serde(default)]
    pub(super) rotation: AccountRotation,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) proxy: Option<Proxy>,
}

/// What a backup file holds, sealed.
#[derive(Serialize, Deserialize)]
pub(super) struct BackupSet {
    pub(super) accounts: Vec<Portable>,
}

/// Accounts `ids` for a backup file, in the order they're saved here: password logins only.
pub(super) fn export_set(
    accounts: &[Account],
    ids: &[String],
    proxies: bool,
) -> Result<BackupSet, ApiError> {
    if !accounts
        .iter()
        .any(|a| matches!(a.login, Login::Password { .. }))
    {
        return Err(ApiError::new(
            "Nothing to save: no account here has a saved password.",
        ));
    }
    if let Some(id) = ids.iter().find(|id| !accounts.iter().any(|a| &a.id == *id)) {
        return Err(ApiError::new(format!("No account {id}")));
    }
    let accounts: Vec<_> = (accounts.iter())
        .filter(|a| ids.contains(&a.id) && matches!(a.login, Login::Password { .. }))
        .map(|a| Portable {
            name: a.name.clone(),
            server: a.server,
            login: a.login.clone(),
            options: a.options,
            profile: a.profile.clone(),
            rotation: a.rotation.clone(),
            proxy: a.proxy.clone().filter(|_| proxies),
        })
        .collect();
    if accounts.is_empty() {
        return Err(ApiError::new("Pick at least one account"));
    }
    Ok(BackupSet { accounts })
}

/// A backup file's accounts, opened with `password` off the runtime's threads.
pub(super) async fn open_backup(file: String, password: String) -> Result<BackupSet, ApiError> {
    let opened = tokio::task::spawn_blocking(move || backup::open(&file, &password));
    let plain = (opened.await)
        .map_err(|e| ApiError::new(e.to_string()))?
        .map_err(|e| ApiError::new(e.say()))?;
    let set: BackupSet = serde_json::from_slice(&plain)
        .map_err(|_| ApiError::new(backup::OpenError::NotABackup.say()))?;
    if set.accounts.is_empty() {
        return Err(ApiError::new("The set holds no account"));
    }
    Ok(set)
}

/// The accounts once a backup's are restored, and what changed.
pub(super) struct Applied {
    pub(super) accounts: Vec<Account>,
    /// Ids of the accounts restored, new or overwritten.
    pub(super) restored: Vec<String>,
    /// Ids of the accounts removed (Replace my accounts).
    pub(super) removed: Vec<String>,
    /// How many restored accounts took the file's proxy.
    pub(super) proxies: u32,
}

/// The file's accounts `names` over the local ones of the same name (each
/// keeping its id, its session while the login is the same, and its proxy unless the file's is
/// restored); the others added. With `replace`, a local account not among `names` goes. A
/// profile that isn't here falls back to the local account's, or the default.
pub(super) fn apply_set(
    local: &[Account],
    set: BackupSet,
    names: &[String],
    replace: bool,
    proxies: bool,
    profiles: &BTreeMap<String, Profile>,
) -> Applied {
    let mut accounts: Vec<Account> = (local.iter())
        .filter(|a| !replace || names.contains(&a.name))
        .cloned()
        .collect();
    let removed = (local.iter())
        .filter(|a| replace && !names.contains(&a.name))
        .map(|a| a.id.clone())
        .collect();
    let mut restored = Vec::new();
    let mut with_proxy = 0;
    for p in set.accounts.into_iter().filter(|p| names.contains(&p.name)) {
        // Each local account is overwritten once: two of the same name in the file go over
        // two here, or the second is added, rather than both over the first.
        let existing =
            (accounts.iter()).position(|a| a.name == p.name && !restored.contains(&a.id));
        let old = existing.map(|i| &accounts[i]);
        let same_login = old.is_some_and(|o| o.login == p.login);
        let take_proxy = proxies && p.proxy.is_some();
        with_proxy += u32::from(take_proxy);
        let profile = if profiles.contains_key(&p.profile) {
            p.profile
        } else {
            old.map_or_else(default_profile, |o| o.profile.clone())
        };
        let account = Account {
            id: old.map_or_else(random_id, |o| o.id.clone()),
            name: p.name,
            server: p.server,
            login: p.login,
            options: p.options,
            profile,
            rotation: p.rotation,
            proxy: if take_proxy {
                p.proxy
            } else {
                old.and_then(|o| o.proxy.clone())
            },
            proxy_off: !take_proxy && old.is_some_and(|o| o.proxy_off),
            group: old.and_then(|o| o.group.clone()),
            session: old.filter(|_| same_login).and_then(|o| o.session.clone()),
            pact: old.and_then(|o| o.pact.clone()),
        };
        restored.push(account.id.clone());
        match existing {
            Some(i) => accounts[i] = account,
            None => accounts.push(account),
        }
    }
    Applied {
        accounts,
        restored,
        removed,
        proxies: with_proxy,
    }
}

impl Fleet {
    /// Account backup's Save: accounts `ids` sealed with `password`.
    pub async fn export_accounts(
        &self,
        ids: &[String],
        password: String,
        proxies: bool,
    ) -> Result<Reply, ApiError> {
        if password.chars().count() < backup::MIN_PASSWORD {
            return Err(ApiError::new(format!(
                "Use at least {} characters",
                backup::MIN_PASSWORD
            )));
        }
        let set = export_set(&self.state.lock().unwrap().accounts, ids, proxies)?;
        let plain = serde_json::to_vec(&set).expect("always serializes");
        let file = tokio::task::spawn_blocking(move || {
            backup::seal(&plain, &password, backup::ITERATIONS)
        });
        let file = file.await.map_err(|e| ApiError::new(e.to_string()))?;
        Ok(Reply::ExportAccounts { file })
    }

    /// Restore's list: the accounts in a backup file.
    pub async fn read_backup(&self, file: String, password: String) -> Result<Reply, ApiError> {
        let set = open_backup(file, password).await?;
        let accounts = (set.accounts.iter())
            .map(|a| BackupAccount {
                name: a.name.clone(),
                username: match &a.login {
                    Login::Password { username, .. } => username.clone(),
                    Login::Sid { .. } => String::new(),
                },
                server: a.server,
                has_proxy: a.proxy.is_some(),
            })
            .collect();
        Ok(Reply::ReadBackup { accounts })
    }

    /// Restore: see [`Call::ImportAccounts`].
    pub async fn import_accounts(
        &self,
        file: String,
        password: String,
        names: &[String],
        replace: bool,
        proxies: bool,
    ) -> Result<Reply, ApiError> {
        if names.is_empty() {
            return Err(ApiError::new("Pick at least one account"));
        }
        let set = open_backup(file, password).await?;
        let mut state = self.state.lock().unwrap();
        let applied = apply_set(
            &state.accounts,
            set,
            names,
            replace,
            proxies,
            &state.profiles,
        );
        let busy: Vec<_> = (state.accounts.iter())
            .filter(|a| applied.removed.contains(&a.id))
            .filter(|a| state.status_of(&a.id) != Status::Offline)
            .map(|a| a.name.as_str())
            .collect();
        if !busy.is_empty() {
            let busy = busy.join(", ");
            return Err(ApiError::new(format!("Disconnect {busy} first")));
        }
        self.save(&mut state, applied.accounts)?;
        for id in applied.removed {
            self.removed(&mut state, id);
        }
        for id in &applied.restored {
            self.upserted(&state, id);
        }
        Ok(Reply::ImportAccounts {
            accounts: u32::try_from(applied.restored.len()).unwrap_or(u32::MAX),
            proxies: applied.proxies,
        })
    }
}
