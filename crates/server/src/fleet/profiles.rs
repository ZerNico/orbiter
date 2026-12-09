//! Profiles: made, renamed, deleted and saved, and the one each account flies.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::{Fleet, HoldWhy, PROFILES_FILE, ProfilesFile, State, taken, valid_name};
use crate::api::{ApiError, FleetEvent, ParsedCondition, Profile, ProfileSet, Reply};
use crate::game;

impl Fleet {
    pub(super) fn parse_condition(&self, text: String) -> Result<Reply, ApiError> {
        Ok(Reply::ParseCondition {
            parsed: match game::expression::parse(&text) {
                Ok(e) => ParsedCondition::Parsed {
                    text: e.text().to_owned(),
                },
                Err(e) => ParsedCondition::Error {
                    message: e.message,
                    position: e.position as u32,
                    expected: e.expected,
                },
            },
        })
    }

    pub(super) fn set_account_profile(
        &self,
        state: &mut State,
        id: String,
        profile: String,
    ) -> Result<Reply, ApiError> {
        state.find(&id)?;
        self.set_profile(state, std::slice::from_ref(&id), &profile)?;
        Ok(Reply::SetAccountProfile {})
    }

    /// Accounts `ids` on `profile`, picked by hand: that one, not one an event switched to, nor
    /// a gate's fallback module.
    pub(super) fn set_profile(
        &self,
        state: &mut State,
        ids: &[String],
        profile: &str,
    ) -> Result<(), ApiError> {
        state.profile(profile)?;
        let mut accounts = state.accounts.clone();
        for a in (accounts.iter_mut()).filter(|a| ids.contains(&a.id)) {
            a.profile = profile.to_owned();
        }
        self.save(state, accounts)?;
        for id in ids {
            if let Some(live) = state.live.get_mut(id) {
                live.reset_overrides();
            }
            self.upserted(state, id);
        }
        Ok(())
    }

    pub(super) fn create_profile(
        &self,
        state: &mut State,
        name: String,
        from: Option<String>,
    ) -> Result<Reply, ApiError> {
        let name = profile_name(&name, &state.profiles)?;
        let profile = match from {
            Some(from) => state.profile(&from)?.clone(),
            None => Profile::default(),
        };
        let mut profiles = state.profiles.clone();
        profiles.insert(name, profile);
        self.save_profiles(state, profiles)?;
        Ok(Reply::CreateProfile {})
    }

    pub(super) fn rename_profile(
        &self,
        state: &mut State,
        name: String,
        to: String,
    ) -> Result<Reply, ApiError> {
        state.profile(&name)?;
        if to.trim() == name {
            return Ok(Reply::RenameProfile {});
        }
        let to = profile_name(&to, &state.profiles)?;
        // Its accounts keep it. Saved so that no failed write leaves an account naming a
        // profile that isn't there: the profile under both names, then the accounts on
        // the new one, then without the old name.
        let mut profiles = state.profiles.clone();
        profiles.insert(to.clone(), profiles[&name].clone());
        self.save_profiles(state, profiles.clone())?;
        let mut accounts = state.accounts.clone();
        let mut moved = Vec::new();
        for account in accounts.iter_mut().filter(|a| a.profile == name) {
            account.profile = to.clone();
            moved.push(account.id.clone());
        }
        self.save(state, accounts)?;
        profiles.remove(&name);
        self.save_profiles(state, profiles)?;
        for live in state.live.values_mut() {
            if live.profile_override.as_ref() == Some(&name) {
                live.profile_override = Some(to.clone());
            }
            if let Some(target) = live.rotation.as_mut()
                && target.profile.as_ref() == Some(&name)
            {
                target.profile = Some(to.clone());
            }
        }
        // The rotation plans and the accounts' ships on it follow it.
        let mut plans = state.rotation_plans.clone();
        let mut renamed = false;
        for plan in plans.values_mut() {
            for p in plan.profiles_mut().filter(|p| p.as_ref() == Some(&name)) {
                (*p, renamed) = (Some(to.clone()), true);
            }
        }
        if renamed {
            self.save_rotation_plans(state, plans)?;
        }
        // The schedules' brushes follow it, and the hours applied or deferred with them.
        let mut schedules = state.schedules.clone();
        let mut brushed = false;
        for brush in schedules.values_mut().flat_map(|s| &mut s.brushes) {
            if brush.profile.as_ref() == Some(&name) {
                (brush.profile, brushed) = (Some(to.clone()), true);
            }
        }
        if brushed {
            self.save_schedules(state, schedules)?;
        }
        let applied = state.scheduled.values_mut().flatten();
        let deferred = (state.live.values_mut()).filter_map(|l| l.deferred.as_mut()?.as_mut());
        for brush in applied.chain(deferred) {
            if brush.profile.as_ref() == Some(&name) {
                brush.profile = Some(to.clone());
            }
        }
        let mut accounts = state.accounts.clone();
        for account in &mut accounts {
            let ships = account.rotation.ships_mut();
            for ship in (ships.into_iter()).filter(|s| s.profile.as_ref() == Some(&name)) {
                ship.profile = Some(to.clone());
                moved.push(account.id.clone());
            }
        }
        self.save(state, accounts)?;
        moved.sort();
        moved.dedup();
        for id in moved {
            self.upserted(state, &id);
        }
        Ok(Reply::RenameProfile {})
    }

    pub(super) fn delete_profile(
        &self,
        state: &mut State,
        name: String,
    ) -> Result<Reply, ApiError> {
        state.profile(&name)?;
        if state.profiles.len() == 1 {
            return Err(ApiError::new("The last profile can't be deleted"));
        }
        let users: Vec<&str> = (state.accounts.iter())
            .filter(|a| a.profile == name)
            .map(|a| a.name.as_str())
            .collect();
        if !users.is_empty() {
            return Err(ApiError::new(format!(
                "{} use it: give them another profile first",
                users.join(", ")
            )));
        }
        // As with the accounts: whatever names it is changed first.
        let ships: Vec<&str> = (state.accounts.iter())
            .filter(|a| (a.rotation.ships().iter()).any(|s| s.profile.as_ref() == Some(&name)))
            .map(|a| a.name.as_str())
            .collect();
        if !ships.is_empty() {
            return Err(ApiError::new(format!(
                "{}'s Auto Rotation ships use it: pick another profile there first",
                ships.join(", ")
            )));
        }
        let plans: Vec<&str> = (state.rotation_plans.iter())
            .filter(|(_, p)| p.names_profile(&name))
            .map(|(n, _)| n.as_str())
            .collect();
        if !plans.is_empty() {
            return Err(ApiError::new(format!(
                "Rotation plan {} uses it: pick another profile there first",
                plans.join(", ")
            )));
        }
        let schedules: Vec<&str> = (state.schedules.iter())
            .filter(|(_, s)| s.brushes.iter().any(|b| b.profile.as_ref() == Some(&name)))
            .map(|(n, _)| n.as_str())
            .collect();
        if !schedules.is_empty() {
            return Err(ApiError::new(format!(
                "Schedule {} uses it: pick another profile there first",
                schedules.join(", ")
            )));
        }
        let mut profiles = state.profiles.clone();
        profiles.remove(&name);
        self.save_profiles(state, profiles)?;
        Ok(Reply::DeleteProfile {})
    }

    pub(super) fn update_profile(
        self: &Arc<Self>,
        state: &mut State,
        name: String,
        mut profile: Box<Profile>,
    ) -> Result<Reply, ApiError> {
        // Box rows the game added since the UI's copy was made stay: the UI sends the
        // whole profile, and a row it didn't know of isn't one it removed.
        for (kind, row) in &state.profile(&name)?.collect.boxes {
            (profile.collect.boxes).entry(kind.clone()).or_insert(*row);
        }
        // So do NPC rows, and the maps they were seen on.
        for (npc, row) in &state.profile(&name)?.npc_killer.npcs {
            let theirs = (profile.npc_killer.npcs)
                .entry(npc.clone())
                .or_insert_with(|| row.clone());
            for &map in &row.maps {
                if let Err(at) = theirs.maps.binary_search(&map) {
                    theirs.maps.insert(at, map);
                }
            }
        }
        let account_off = profile.misc.disconnect_account;
        let mut profiles = state.profiles.clone();
        profiles.insert(name.clone(), *profile);
        self.save_profiles(state, profiles)?;
        // Its schedule turned on or off, or changed: at once.
        self.follow_schedules(state);
        // Misc › Disconnect account: the accounts with this profile go offline and stay,
        // or come back when it's turned off.
        let users: Vec<String> = (state.accounts.iter())
            .filter(|a| a.profile == name)
            .map(|a| a.id.clone())
            .collect();
        for id in users {
            let held = state.holds.get(&id).map(|h| &h.why);
            if account_off && held.is_none() {
                self.hold(state, &id, HoldWhy::Account, None);
            } else if !account_off && matches!(held, Some(HoldWhy::Account)) {
                self.release(state, &id);
            }
            // Its view shows the profile's module.
            self.upserted(state, &id);
        }
        Ok(Reply::UpdateProfile {})
    }

    /// Only `set` changed on the profile as it is now, then saved as UpdateProfile does.
    pub(super) fn patch_profile(
        self: &Arc<Self>,
        state: &mut State,
        name: String,
        set: Vec<ProfileSet>,
    ) -> Result<Reply, ApiError> {
        let mut value = serde_json::to_value(state.profile(&name)?)
            .map_err(|e| ApiError::new(format!("Couldn't read profile '{name}': {e}")))?;
        for s in &set {
            put(&mut value, &s.path, s.value.clone())?;
        }
        let profile: Profile = serde_json::from_value(value)
            .map_err(|e| ApiError::new(format!("Not a valid change of '{name}': {e}")))?;
        self.update_profile(state, name, Box::new(profile))?;
        Ok(Reply::PatchProfile {})
    }

    /// Writes `profiles` to disk, then makes them current and tells the UIs.
    pub(super) fn save_profiles(
        &self,
        state: &mut State,
        profiles: BTreeMap<String, Profile>,
    ) -> Result<(), ApiError> {
        let file = ProfilesFile { profiles };
        self.write(PROFILES_FILE, "profiles", &file)?;
        // A changed or new profile's revision up; a removed one's forgotten.
        for (name, profile) in &file.profiles {
            if state.profiles.get(name) != Some(profile) {
                *state.profile_revisions.entry(name.clone()).or_default() += 1;
            }
        }
        (state.profile_revisions).retain(|name, _| file.profiles.contains_key(name));
        state.profiles = file.profiles;
        let _ = self.emit(FleetEvent::Profiles {
            profiles: state.named_profiles(),
        });
        Ok(())
    }
}

/// `value` put at `path` in `into`: object keys (a missing one added), list indexes.
fn put(
    into: &mut serde_json::Value,
    path: &[String],
    value: serde_json::Value,
) -> Result<(), ApiError> {
    let bad = || ApiError::new(format!("No setting at {}", path.join(".")));
    let Some((last, parents)) = path.split_last() else {
        return Err(bad());
    };
    let mut at = into;
    for key in parents {
        at = match at {
            serde_json::Value::Object(map) => map.get_mut(key).ok_or_else(bad)?,
            serde_json::Value::Array(list) => {
                let i: usize = key.parse().map_err(|_| bad())?;
                list.get_mut(i).ok_or_else(bad)?
            }
            _ => return Err(bad()),
        };
    }
    match at {
        serde_json::Value::Object(map) => {
            map.insert(last.clone(), value);
        }
        serde_json::Value::Array(list) => {
            let i: usize = last.parse().map_err(|_| bad())?;
            *list.get_mut(i).ok_or_else(bad)? = value;
        }
        _ => return Err(bad()),
    }
    Ok(())
}

/// `name` trimmed, if it's fit for a new profile: not empty, not too long, not taken.
pub(super) fn profile_name(
    name: &str,
    profiles: &BTreeMap<String, Profile>,
) -> Result<String, ApiError> {
    let name = valid_name(name, "A profile", 40)?;
    if profiles.contains_key(&name) {
        return Err(taken("profile", &name));
    }
    Ok(name)
}
