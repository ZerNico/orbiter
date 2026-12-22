//! Auto Loadout's template library: templates made, edited, captured from the ship's fit and
//! previewed.

use super::{Fleet, LOADOUTS_FILE, LoadoutsFile, State, taken, valid_name};
use crate::api::{ApiError, FleetEvent, LoadoutTemplate, Reply};
use crate::game;

impl Fleet {
    pub(super) fn preview_loadout(
        &self,
        state: &mut State,
        id: String,
        template: LoadoutTemplate,
    ) -> Result<Reply, ApiError> {
        // Ranked for the running profile's module, unless the template says.
        let (_, profile) = state.flown(state.find(&id)?);
        let preview = (state.live.get(&id))
            .and_then(|l| l.connection.as_ref())
            .and_then(|c| {
                game::behaviours::auto_loadout::preview(
                    &template,
                    profile.module,
                    &profile.behaviours.auto_loadout,
                    &c.events.world(),
                )
            });
        Ok(Reply::PreviewLoadout { preview })
    }

    pub(super) fn capture_loadout(&self, state: &mut State, id: String) -> Result<Reply, ApiError> {
        let account = state.find(&id)?.clone();
        let template = (state.live.get(&id))
            .and_then(|l| l.connection.as_ref())
            .and_then(|c| game::behaviours::auto_loadout::capture(&c.events.world()))
            .ok_or_else(|| ApiError::new("No fit known yet: the ship has to be docked once"))?;
        let mut profiles = state.profiles.clone();
        let profile = profiles
            .get_mut(&account.profile)
            .ok_or_else(|| ApiError::new("The account's profile is gone"))?;
        let name = template.name.clone();
        profile.behaviours.auto_loadout.template = Some(name.clone());
        let mut loadouts = state.loadouts.clone();
        match loadouts.iter_mut().find(|t| t.name == template.name) {
            Some(t) => *t = template,
            None => loadouts.push(template),
        }
        self.save_loadouts(state, loadouts)?;
        self.save_profiles(state, profiles)?;
        Ok(Reply::CaptureLoadout { name })
    }

    pub(super) fn create_loadout(
        &self,
        state: &mut State,
        mut template: LoadoutTemplate,
    ) -> Result<Reply, ApiError> {
        template.name = loadout_name(&template.name)?;
        if state.loadouts.iter().any(|t| t.name == template.name) {
            return Err(taken("template", &template.name));
        }
        let mut loadouts = state.loadouts.clone();
        loadouts.push(template);
        self.save_loadouts(state, loadouts)?;
        Ok(Reply::CreateLoadout {})
    }

    pub(super) fn update_loadout(
        &self,
        state: &mut State,
        name: String,
        mut template: LoadoutTemplate,
    ) -> Result<Reply, ApiError> {
        template.name = loadout_name(&template.name)?;
        let to = template.name.clone();
        if to != name && state.loadouts.iter().any(|t| t.name == to) {
            return Err(taken("template", &to));
        }
        let mut loadouts = state.loadouts.clone();
        *loadouts
            .iter_mut()
            .find(|t| t.name == name)
            .ok_or_else(|| ApiError::new("No such template"))? = template;
        self.save_loadouts(state, loadouts)?;
        // The profiles on it follow a rename.
        if to != name {
            self.repoint_loadouts(state, &name, Some(&to))?;
        }
        Ok(Reply::UpdateLoadout {})
    }

    pub(super) fn delete_loadout(
        &self,
        state: &mut State,
        name: String,
    ) -> Result<Reply, ApiError> {
        if !state.loadouts.iter().any(|t| t.name == name) {
            return Err(ApiError::new("No such template"));
        }
        let mut loadouts = state.loadouts.clone();
        loadouts.retain(|t| t.name != name);
        self.save_loadouts(state, loadouts)?;
        self.repoint_loadouts(state, &name, None)?;
        Ok(Reply::DeleteLoadout {})
    }

    /// The profiles' Auto Loadout picks of template `name` pick `to`, or none.
    fn repoint_loadouts(
        &self,
        state: &mut State,
        name: &str,
        to: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut profiles = state.profiles.clone();
        for profile in profiles.values_mut() {
            let picks = (profile.behaviours.auto_loadout.templates_mut())
                .chain([&mut profile.palladium.sell_loadout]);
            for pick in picks.filter(|p| p.as_deref() == Some(name)) {
                *pick = to.map(str::to_owned);
            }
        }
        self.save_profiles(state, profiles)
    }

    pub(super) fn save_loadouts(
        &self,
        state: &mut State,
        loadouts: Vec<LoadoutTemplate>,
    ) -> Result<(), ApiError> {
        let file = LoadoutsFile { loadouts };
        self.write(LOADOUTS_FILE, "loadout templates", &file)?;
        state.loadouts = file.loadouts;
        let _ = self.emit(FleetEvent::Loadouts {
            loadouts: state.loadouts.clone(),
        });
        Ok(())
    }
}

/// A template's name, trimmed, if it's one (a stock template's isn't).
pub(super) fn loadout_name(name: &str) -> Result<String, ApiError> {
    let name = valid_name(name, "A template", 60)?;
    if name.starts_with(game::behaviours::auto_loadout::STOCK_PREFIX.trim_end()) {
        return Err(ApiError::new(format!(
            "'{}' names the recommended templates",
            game::behaviours::auto_loadout::STOCK_PREFIX.trim_end()
        )));
    }
    Ok(name)
}
