//! The accounts overview's account groups, order and bulk actions.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::time::Duration;

use super::{Fleet, GROUPS_FILE, GroupsFile, Live, State, Status, no_such, valid_name};
use crate::api::{AccountGroup, ApiError, BulkAction, BulkFlag, FleetEvent, Reply};
use crate::store::{random_bytes, random_id};

impl Fleet {
    pub(super) fn create_account_group(
        &self,
        state: &mut State,
        name: &str,
        colour: &str,
    ) -> Result<Reply, ApiError> {
        let id = random_id();
        let mut groups = state.groups.clone();
        groups.push(group(id.clone(), name, colour)?);
        self.save_groups(state, groups)?;
        Ok(Reply::CreateAccountGroup { id })
    }

    pub(super) fn update_account_group(
        &self,
        state: &mut State,
        changed: AccountGroup,
    ) -> Result<Reply, ApiError> {
        let mut groups = state.groups.clone();
        let old = (groups.iter_mut())
            .find(|g| g.id == changed.id)
            .ok_or_else(no_such_group)?;
        *old = group(changed.id, &changed.name, &changed.colour)?;
        self.save_groups(state, groups)?;
        Ok(Reply::UpdateAccountGroup {})
    }

    /// Its accounts aren't deleted: they become ungrouped.
    pub(super) fn delete_account_group(
        &self,
        state: &mut State,
        id: &str,
    ) -> Result<Reply, ApiError> {
        let mut groups = state.groups.clone();
        groups.retain(|g| g.id != id);
        if groups.len() == state.groups.len() {
            return Err(no_such_group());
        }
        let moved: Vec<String> = (state.accounts.iter())
            .filter(|a| a.group.as_deref() == Some(id))
            .map(|a| a.id.clone())
            .collect();
        if !moved.is_empty() {
            let mut accounts = state.accounts.clone();
            for a in &mut accounts {
                if a.group.as_deref() == Some(id) {
                    a.group = None;
                }
            }
            self.save(state, accounts)?;
        }
        self.save_groups(state, groups)?;
        for id in moved {
            self.upserted(state, &id);
        }
        Ok(Reply::DeleteAccountGroup {})
    }

    pub(super) fn reorder_account_groups(
        &self,
        state: &mut State,
        ids: &[String],
    ) -> Result<Reply, ApiError> {
        let groups = reordered(&state.groups, ids, |g| g.id.as_str())?;
        self.save_groups(state, groups)?;
        Ok(Reply::ReorderAccountGroups {})
    }

    pub(super) fn set_account_group(
        &self,
        state: &mut State,
        ids: &[String],
        group: Option<String>,
    ) -> Result<Reply, ApiError> {
        if let Some(group) = &group
            && !state.groups.iter().any(|g| &g.id == group)
        {
            return Err(no_such_group());
        }
        let mut accounts = state.accounts.clone();
        for id in ids {
            let account = (accounts.iter_mut())
                .find(|a| &a.id == id)
                .ok_or_else(no_such)?;
            account.group.clone_from(&group);
        }
        self.save(state, accounts)?;
        for id in ids {
            self.upserted(state, id);
        }
        Ok(Reply::SetAccountGroup {})
    }

    pub(super) fn reorder_accounts(
        &self,
        state: &mut State,
        ids: Vec<String>,
    ) -> Result<Reply, ApiError> {
        let accounts = reordered(&state.accounts, &ids, |a| a.id.as_str())?;
        self.save(state, accounts)?;
        let _ = self.events.send(super::Event::Order(ids));
        Ok(Reply::ReorderAccounts {})
    }

    /// A bulk action on `ids`, in their order.
    pub(super) fn bulk(
        self: &Arc<Self>,
        state: &mut State,
        ids: &[String],
        action: BulkAction,
    ) -> Result<Reply, ApiError> {
        for id in ids {
            state.find(id)?;
        }
        let connected = |state: &State, id: &str| state.status_of(id) != Status::Offline;
        let (on, off): (Vec<&String>, Vec<&String>) =
            ids.iter().partition(|id| connected(state, id));
        let report = match action {
            BulkAction::Start { stagger } => {
                // Those offline log in one after another; the rest start now.
                let (offline, other): (Vec<&String>, Vec<&String>) = (ids.iter())
                    .partition(|id| !connected(state, id) && !state.holds.contains_key(*id));
                let mut refused = 0;
                for id in other {
                    if self.start(state, id).is_err() {
                        refused += 1;
                    }
                }
                self.staggered(state, &offline, stagger, |fleet, state, id| {
                    let _ = fleet.start(state, id);
                });
                with_skipped(ids.len() - refused, "started", refused, "refused")
            }
            BulkAction::Stop {} => {
                for id in &on {
                    self.stop(state, id);
                }
                with_skipped(on.len(), "stopped", off.len(), "not connected")
            }
            BulkAction::Reconnect { stagger } => {
                // Unless it was disconnected meanwhile.
                self.staggered(state, &on, stagger, |fleet, state, id| {
                    // The old connection closes as its state is dropped.
                    let Some(Live { running, .. }) = state.live.remove(id) else {
                        return;
                    };
                    fleet.connect(state, id, running);
                });
                with_skipped(on.len(), "reconnecting", off.len(), "not connected")
            }
            BulkAction::LogOut {} => {
                for id in &on {
                    self.disconnect(state, id);
                }
                with_skipped(on.len(), "logging out", off.len(), "not connected")
            }
            BulkAction::Disconnect {} => {
                for id in &on {
                    state.drop_back_hold(id);
                    self.close(state, id);
                }
                with_skipped(on.len(), "disconnecting", off.len(), "not connected")
            }
            BulkAction::SetProfile { profile } => {
                self.set_profile(state, ids, &profile)?;
                format!("{0}/{0} set to {profile}", ids.len())
            }
            BulkAction::SetModule { module } => {
                // Orbiter keeps the module in the profile: the accounts' profiles get it.
                let mut profiles = state.profiles.clone();
                for id in ids {
                    let name = &state.find(id)?.profile;
                    if let Some(p) = profiles.get_mut(name) {
                        p.module = module;
                    }
                }
                self.save_profiles(state, profiles)?;
                // Every account on those profiles shows the module, not just the picked ones.
                let names: BTreeSet<String> = (ids.iter())
                    .filter_map(|id| state.find(id).ok().map(|a| a.profile.clone()))
                    .collect();
                let users: Vec<String> = (state.accounts.iter())
                    .filter(|a| names.contains(&a.profile))
                    .map(|a| a.id.clone())
                    .collect();
                for id in &users {
                    self.upserted(state, id);
                }
                format!("{0}/{0} set to {1}", ids.len(), module.name())
            }
            BulkAction::Scheduler { on } => {
                let mut profiles = state.profiles.clone();
                let mut refused = 0;
                for id in ids {
                    let name = &state.find(id)?.profile;
                    let Some(p) = profiles.get_mut(name) else {
                        refused += 1;
                        continue;
                    };
                    let loaded = (p.scheduler.schedule.as_ref())
                        .is_some_and(|s| state.schedules.contains_key(s));
                    if on && !loaded {
                        refused += 1;
                        continue;
                    }
                    p.scheduler.enabled = on;
                }
                self.save_profiles(state, profiles)?;
                // At once, as UpdateProfile does.
                self.follow_schedules(state);
                for id in ids {
                    self.upserted(state, id);
                }
                let done = ids.len() - refused;
                let verb = if on { "started" } else { "stopped" };
                let report = format!("{done}/{} schedulers {verb}", ids.len());
                with_refused(report, refused, "no schedule or not loaded")
            }
            BulkAction::Flag { flag, on } => {
                let mut accounts = state.accounts.clone();
                let mut refused = 0;
                for a in &mut accounts {
                    if !ids.contains(&a.id) {
                        continue;
                    }
                    match flag {
                        BulkFlag::AutoLogin => a.options.connect_on_launch = on,
                        BulkFlag::AutoStart => a.options.start_on_connect = on,
                        BulkFlag::Proxy if a.proxy.is_none() => refused += 1,
                        BulkFlag::Proxy => a.proxy_off = !on,
                    }
                }
                self.save(state, accounts)?;
                for id in ids {
                    self.upserted(state, id);
                }
                let label = match flag {
                    BulkFlag::AutoLogin => "Auto login",
                    BulkFlag::AutoStart => "Auto start",
                    BulkFlag::Proxy => "Proxy",
                };
                let report = format!(
                    "{}/{} {label}: {}",
                    ids.len() - refused,
                    ids.len(),
                    if on { "on" } else { "off" }
                );
                with_refused(report, refused, "no proxy")
            }
        };
        Ok(Reply::Bulk { report })
    }

    /// Runs `each` on `ids` spread out: the first now,
    /// each next `stagger` seconds plus up to half of it after the one before.
    fn staggered(
        self: &Arc<Self>,
        state: &mut State,
        ids: &[&String],
        stagger: u32,
        each: fn(&Arc<Self>, &mut State, &str),
    ) {
        let delays = stagger_delays(ids.len(), Duration::from_secs(stagger.into()), || {
            f64::from(u16::from_le_bytes(random_bytes::<2>())) / f64::from(u16::MAX)
        });
        for (id, delay) in ids.iter().zip(delays) {
            if delay.is_zero() {
                each(self, state, id);
                continue;
            }
            // Weak, so a waiting login doesn't keep a closed fleet around.
            let fleet = Arc::downgrade(self);
            let id = (*id).clone();
            tokio::spawn(async move {
                tokio::time::sleep(delay).await;
                if let Some(fleet) = fleet.upgrade() {
                    let mut state = fleet.state.lock().unwrap();
                    if state.find(&id).is_ok() {
                        each(&fleet, &mut state, &id);
                    }
                }
            });
        }
    }

    /// Writes `groups` to disk, then makes them current and tells the UIs.
    pub(super) fn save_groups(
        &self,
        state: &mut State,
        groups: Vec<AccountGroup>,
    ) -> Result<(), ApiError> {
        let file = GroupsFile { groups };
        self.write(GROUPS_FILE, "account groups", &file)?;
        state.groups = file.groups;
        let _ = self.emit(FleetEvent::AccountGroups {
            groups: state.groups.clone(),
        });
        Ok(())
    }
}

/// When each of `n` logins goes: 0, then each `interval` plus `interval / 2 * random()` after
/// the one before.
fn stagger_delays(n: usize, interval: Duration, mut random: impl FnMut() -> f64) -> Vec<Duration> {
    let mut delays = Vec::with_capacity(n);
    let mut at = Duration::ZERO;
    for i in 0..n {
        if i > 0 {
            at += interval + interval.div_f64(2.0).mul_f64(random().clamp(0.0, 1.0));
        }
        delays.push(at);
    }
    delays
}

/// `report`, then how many were refused and why, if any were.
fn with_refused(report: String, refused: usize, why: &str) -> String {
    if refused == 0 {
        report
    } else {
        format!("{report} - {refused} refused ({why})")
    }
}

/// The report: `3 started`, or `2 started, 1 skipped: not connected`.
fn with_skipped(done: usize, verb: &str, skipped: usize, why: &str) -> String {
    if skipped == 0 {
        format!("{done} {verb}")
    } else {
        format!("{done} {verb}, {skipped} skipped: {why}")
    }
}

/// `items` in the order of `ids`, which must name each once.
fn reordered<T: Clone>(
    items: &[T],
    ids: &[String],
    id: impl Fn(&T) -> &str,
) -> Result<Vec<T>, ApiError> {
    let mut out = Vec::with_capacity(items.len());
    for want in ids {
        let item = (items.iter())
            .find(|i| id(i) == want.as_str())
            .ok_or_else(|| ApiError::new("The list changed meanwhile"))?;
        out.push(item.clone());
    }
    let mut seen: Vec<&String> = ids.iter().collect();
    seen.sort();
    seen.dedup();
    if seen.len() != ids.len() || out.len() != items.len() {
        return Err(ApiError::new("The list changed meanwhile"));
    }
    Ok(out)
}

/// A group as given: a name, and a colour like `#3fb97a`.
pub(super) fn group(id: String, name: &str, colour: &str) -> Result<AccountGroup, ApiError> {
    let name = valid_name(name, "A group", 40)?;
    let hex = colour.strip_prefix('#').unwrap_or_default();
    if hex.len() != 6 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return Err(ApiError::new("A colour is like #3fb97a"));
    }
    Ok(AccountGroup {
        id,
        name,
        colour: colour.to_ascii_lowercase(),
    })
}

fn no_such_group() -> ApiError {
    ApiError::new("No such group")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn logins_are_staggered() {
        let ten = Duration::from_secs(10);
        assert_eq!(stagger_delays(0, ten, || 0.5), Vec::<Duration>::new());
        assert_eq!(
            stagger_delays(3, ten, || 0.5),
            [0, 12_500, 25_000].map(Duration::from_millis)
        );
        assert_eq!(
            stagger_delays(3, ten, || 1.0),
            [0, 15_000, 30_000].map(Duration::from_millis)
        );
        assert_eq!(
            stagger_delays(2, Duration::ZERO, || 1.0),
            [Duration::ZERO; 2]
        );
    }

    #[test]
    fn reports_done_and_skipped() {
        assert_eq!(with_skipped(3, "started", 0, "refused"), "3 started");
        assert_eq!(
            with_skipped(2, "logging out", 1, "not connected"),
            "2 logging out, 1 skipped: not connected"
        );
    }

    #[test]
    fn reorders_only_a_whole_list() {
        let ids = |v: &[&str]| v.iter().map(|s| (*s).to_owned()).collect::<Vec<_>>();
        let items = ids(&["a", "b", "c"]);
        assert_eq!(
            reordered(&items, &ids(&["c", "a", "b"]), String::as_str).unwrap(),
            ids(&["c", "a", "b"])
        );
        assert!(reordered(&items, &ids(&["c", "a"]), String::as_str).is_err());
        assert!(reordered(&items, &ids(&["a", "a", "b"]), String::as_str).is_err());
        assert!(reordered(&items, &ids(&["a", "b", "x"]), String::as_str).is_err());
    }

    #[test]
    fn a_group_needs_a_name_and_a_colour() {
        assert!(group("g".into(), "  ", "#3fb97a").is_err());
        assert!(group("g".into(), "Farm", "green").is_err());
        let g = group("g".into(), " Farm ", "#3FB97A").unwrap();
        assert_eq!((g.name.as_str(), g.colour.as_str()), ("Farm", "#3fb97a"));
    }
}
