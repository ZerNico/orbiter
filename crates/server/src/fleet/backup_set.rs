//! The account backup (Accounts → Tools → Account backup): every account with a saved password,
//! each with its proxy and group, written to a password-protected file (see [`crate::backup`]).
//! Restore opens a file and brings back the groups ticked: missing accounts added, existing ones
//! updated, nothing removed, accounts in the game left alone.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::bulk::group;
use super::{Account, Fleet, Login, Status, default_profile};
use crate::api::{
    AccountGroup, AccountOptions, AccountRotation, ApiError, BackupGroup, Profile, Reply, Server,
};
use crate::backup;
use crate::proxy::Proxy;
use crate::store::random_id;

/// An account as a backup file carries it: its login, server, options, profile, Auto Rotation,
/// proxy and group; not its id or session.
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
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub(super) proxy_off: bool,
    /// Its group's name; none: ungrouped.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(super) group: Option<String>,
}

/// A group as a backup file carries it, by name.
#[derive(Serialize, Deserialize)]
pub(super) struct PortableGroup {
    pub(super) name: String,
    pub(super) colour: String,
}

/// What a backup file holds, sealed.
#[derive(Serialize, Deserialize)]
pub(super) struct BackupSet {
    pub(super) accounts: Vec<Portable>,
    /// The groups its accounts are in, in their order here.
    #[serde(default)]
    pub(super) groups: Vec<PortableGroup>,
}

/// A restored group's colour when the file's isn't one.
const NEW_GROUP_COLOUR: &str = "#7a8494";

/// Restore's key for an account's group: its name, empty for ungrouped.
fn key(group: Option<&String>) -> &str {
    group.map_or("", String::as_str)
}

/// The backup: every password login, in the order they're saved here, with its group.
pub(super) fn export_set(
    accounts: &[Account],
    groups: &[AccountGroup],
) -> Result<BackupSet, ApiError> {
    let group_name =
        |id: &Option<String>| (id.as_ref()).and_then(|id| groups.iter().find(|g| &g.id == id));
    let accounts: Vec<_> = (accounts.iter())
        .filter(|a| matches!(a.login, Login::Password { .. }))
        .map(|a| Portable {
            name: a.name.clone(),
            server: a.server,
            login: a.login.clone(),
            options: a.options,
            profile: a.profile.clone(),
            rotation: a.rotation.clone(),
            proxy: a.proxy.clone(),
            proxy_off: a.proxy_off,
            group: group_name(&a.group).map(|g| g.name.clone()),
        })
        .collect();
    if accounts.is_empty() {
        return Err(ApiError::new(
            "Nothing to save: no account here has a saved password.",
        ));
    }
    let groups = (groups.iter())
        .filter(|g| accounts.iter().any(|a| a.group.as_ref() == Some(&g.name)))
        .map(|g| PortableGroup {
            name: g.name.clone(),
            colour: g.colour.clone(),
        })
        .collect();
    Ok(BackupSet { accounts, groups })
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
        return Err(ApiError::new("The backup holds no account"));
    }
    Ok(set)
}

/// Restore's list: the backup's groups in its order, then its ungrouped accounts (key "").
pub(super) fn list_groups(set: &BackupSet) -> Vec<BackupGroup> {
    let mut list: Vec<BackupGroup> = (set.groups.iter())
        .map(|g| BackupGroup {
            key: g.name.clone(),
            name: g.name.clone(),
            colour: Some(g.colour.clone()),
            accounts: Vec::new(),
        })
        .collect();
    for a in &set.accounts {
        let key = key(a.group.as_ref());
        let i = match list.iter().position(|g| g.key == key) {
            Some(i) => i,
            None => {
                // An account whose group the file doesn't list, or ungrouped.
                list.push(BackupGroup {
                    key: key.to_owned(),
                    name: if key.is_empty() { "Ungrouped" } else { key }.to_owned(),
                    colour: None,
                    accounts: Vec::new(),
                });
                list.len() - 1
            }
        };
        list[i].accounts.push(a.name.clone());
    }
    // Ungrouped last, as the Fleet shows it.
    list.sort_by_key(|g| g.key.is_empty());
    list.retain(|g| !g.accounts.is_empty());
    list
}

/// The accounts and groups once a backup's are restored, and what changed.
pub(super) struct Applied {
    pub(super) accounts: Vec<Account>,
    pub(super) groups: Vec<AccountGroup>,
    /// Ids of the accounts restored, new or updated.
    pub(super) restored: Vec<String>,
    pub(super) added: u32,
    pub(super) updated: u32,
    /// Names of the accounts left alone, being in the game.
    pub(super) skipped: Vec<String>,
}

/// The file's accounts in groups `keys` over the local ones of the same name (each keeping its
/// id, its session while the login is the same, and its proxy when the file has none); the
/// others added. An account `busy` says is in use is skipped. A group is matched by name, or
/// added. A profile that isn't here falls back to the local account's, or the default.
pub(super) fn apply_set(
    local: &[Account],
    local_groups: &[AccountGroup],
    set: BackupSet,
    keys: &[String],
    busy: impl Fn(&str) -> bool,
    profiles: &BTreeMap<String, Profile>,
) -> Applied {
    let mut accounts = local.to_vec();
    let mut groups = local_groups.to_vec();
    let colours: BTreeMap<_, _> = (set.groups.iter())
        .map(|g| (g.name.as_str(), g.colour.as_str()))
        .collect();
    let mut applied = Applied {
        accounts: Vec::new(),
        groups: Vec::new(),
        restored: Vec::new(),
        added: 0,
        updated: 0,
        skipped: Vec::new(),
    };
    // Local accounts already taken: each once, so two of the same name in the file go over two
    // here, or the second is added, rather than both over the first.
    let mut taken = Vec::new();
    let wanted = |p: &Portable| keys.iter().any(|k| k == key(p.group.as_ref()));
    for p in set.accounts.into_iter().filter(wanted) {
        let existing = (accounts.iter()).position(|a| a.name == p.name && !taken.contains(&a.id));
        let old = existing.map(|i| &accounts[i]);
        if let Some(old) = old {
            taken.push(old.id.clone());
            if busy(&old.id) {
                applied.skipped.push(old.name.clone());
                continue;
            }
        }
        let group_id = p.group.as_ref().map(|name| {
            if let Some(g) = groups.iter().find(|g| &g.name == name) {
                return g.id.clone();
            }
            let id = random_id();
            let colour = colours.get(name.as_str()).copied().unwrap_or_default();
            let made = (group(id.clone(), name, colour))
                .or_else(|_| group(id.clone(), name, NEW_GROUP_COLOUR))
                .unwrap_or_else(|_| AccountGroup {
                    id: id.clone(),
                    name: name.clone(),
                    colour: NEW_GROUP_COLOUR.to_owned(),
                });
            groups.push(made);
            id
        });
        let same_login = old.is_some_and(|o| o.login == p.login);
        let profile = if profiles.contains_key(&p.profile) {
            p.profile
        } else {
            old.map_or_else(default_profile, |o| o.profile.clone())
        };
        let (proxy, proxy_off) = match p.proxy {
            Some(proxy) => (Some(proxy), p.proxy_off),
            None => (
                old.and_then(|o| o.proxy.clone()),
                old.is_some_and(|o| o.proxy_off),
            ),
        };
        let account = Account {
            id: old.map_or_else(random_id, |o| o.id.clone()),
            name: p.name,
            server: p.server,
            login: p.login,
            options: p.options,
            profile,
            rotation: p.rotation,
            proxy,
            proxy_off,
            group: group_id,
            session: old.filter(|_| same_login).and_then(|o| o.session.clone()),
            pact: old.and_then(|o| o.pact.clone()),
        };
        if existing.is_none() {
            taken.push(account.id.clone());
        }
        applied.restored.push(account.id.clone());
        match existing {
            Some(i) => {
                accounts[i] = account;
                applied.updated += 1;
            }
            None => {
                accounts.push(account);
                applied.added += 1;
            }
        }
    }
    applied.accounts = accounts;
    applied.groups = groups;
    applied
}

impl Fleet {
    /// Account backup's Save: every password login, with its proxy and group, sealed with
    /// `password`.
    pub async fn export_accounts(&self, password: String) -> Result<Reply, ApiError> {
        if password.chars().count() < backup::MIN_PASSWORD {
            return Err(ApiError::new(format!(
                "Use at least {} characters",
                backup::MIN_PASSWORD
            )));
        }
        let set = {
            let state = self.state.lock().unwrap();
            export_set(&state.accounts, &state.groups)?
        };
        let accounts = u32::try_from(set.accounts.len()).unwrap_or(u32::MAX);
        let plain = serde_json::to_vec(&set).expect("always serializes");
        let file = tokio::task::spawn_blocking(move || {
            backup::seal(&plain, &password, backup::ITERATIONS)
        });
        let file = file.await.map_err(|e| ApiError::new(e.to_string()))?;
        Ok(Reply::ExportAccounts { file, accounts })
    }

    /// Restore's list: the groups in a backup file and their accounts.
    pub async fn read_backup(&self, file: String, password: String) -> Result<Reply, ApiError> {
        let set = open_backup(file, password).await?;
        Ok(Reply::ReadBackup {
            groups: list_groups(&set),
        })
    }

    /// Restore: see [`crate::api::Call::ImportAccounts`].
    pub async fn import_accounts(
        &self,
        file: String,
        password: String,
        groups: &[String],
    ) -> Result<Reply, ApiError> {
        if groups.is_empty() {
            return Err(ApiError::new("Tick at least one group"));
        }
        let set = open_backup(file, password).await?;
        let mut state = self.state.lock().unwrap();
        let applied = apply_set(
            &state.accounts,
            &state.groups,
            set,
            groups,
            |id| state.status_of(id) != Status::Offline,
            &state.profiles,
        );
        if applied.groups != state.groups {
            self.save_groups(&mut state, applied.groups)?;
        }
        self.save(&mut state, applied.accounts)?;
        for id in &applied.restored {
            self.upserted(&state, id);
        }
        Ok(Reply::ImportAccounts {
            added: applied.added,
            updated: applied.updated,
            skipped: applied.skipped,
        })
    }
}
