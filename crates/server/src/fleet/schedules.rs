//! The Scheduler's schedules and Auto Rotation's plans, and the accounts following them.

use std::collections::BTreeMap;
use std::sync::Arc;

use super::{
    Fleet, ROTATION_PLANS_FILE, RotationPlansFile, SCHEDULES_FILE, SchedulesFile, State, Status,
    taken, unix_ms, valid_name,
};
use crate::api::{
    AccountRotation, ApiError, FleetEvent, Reply, RotationMode, RotationPlan, Schedule, ShipCommand,
};
use crate::schedule;

impl Fleet {
    pub(super) fn save_schedule(
        &self,
        state: &mut State,
        name: String,
        schedule: Schedule,
    ) -> Result<Reply, ApiError> {
        let name = valid_name(&name, "A schedule", 60)?;
        if schedule.week.len() != schedule::WEEK {
            return Err(ApiError::new("A schedule's week has 168 hours"));
        }
        let mut schedules = state.schedules.clone();
        schedules.insert(name, schedule);
        self.save_schedules(state, schedules)?;
        Ok(Reply::SaveSchedule {})
    }

    pub(super) fn rename_schedule(
        &self,
        state: &mut State,
        name: String,
        to: String,
    ) -> Result<Reply, ApiError> {
        let to = valid_name(&to, "A schedule", 60)?;
        if to == name && state.schedules.contains_key(&name) {
            return Ok(Reply::RenameSchedule {});
        }
        if state.schedules.contains_key(&to) {
            return Err(taken("schedule", &to));
        }
        let mut schedules = state.schedules.clone();
        let schedule = schedules
            .remove(&name)
            .ok_or_else(|| ApiError::new("No such schedule"))?;
        schedules.insert(to.clone(), schedule);
        self.save_schedules(state, schedules)?;
        // The profiles on it follow it.
        self.repoint_schedule(state, &name, Some(&to))?;
        Ok(Reply::RenameSchedule {})
    }

    pub(super) fn delete_schedule(
        &self,
        state: &mut State,
        name: String,
    ) -> Result<Reply, ApiError> {
        let mut schedules = state.schedules.clone();
        schedules
            .remove(&name)
            .ok_or_else(|| ApiError::new("No such schedule"))?;
        self.save_schedules(state, schedules)?;
        self.repoint_schedule(state, &name, None)?;
        Ok(Reply::DeleteSchedule {})
    }

    pub(super) fn save_rotation_plan(
        &self,
        state: &mut State,
        name: String,
        plan: RotationPlan,
    ) -> Result<Reply, ApiError> {
        let name = plan_name(&name)?;
        let plan = plan.normalised();
        for (end, label) in [(&plan.prime_time_from, "from"), (&plan.prime_time_to, "to")] {
            if !end.trim().is_empty() && crate::clock::parse_time(end).is_none() {
                return Err(ApiError::new(format!(
                    "Prime time {label}: a time as HH:MM"
                )));
            }
        }
        if !(-12..=14).contains(&plan.server_offset_h) {
            return Err(ApiError::new("The server time offset is -12 to +14 hours"));
        }
        if !(5..=180).contains(&plan.enter_within_min) {
            return Err(ApiError::new("Give up entering a gate after 5 to 180 min"));
        }
        if !(10..=1440).contains(&plan.retry_after_min) {
            return Err(ApiError::new("Try a gate again after 10 to 1440 min"));
        }
        if (plan.rules.iter()).any(|r| r.days.iter().any(|&d| d > 6)) {
            return Err(ApiError::new("A rule's days are 0 (Monday) to 6"));
        }
        let mut plans = state.rotation_plans.clone();
        plans.insert(name, plan);
        self.save_rotation_plans(state, plans)?;
        Ok(Reply::SaveRotationPlan {})
    }

    pub(super) fn rename_rotation_plan(
        &self,
        state: &mut State,
        name: String,
        to: String,
    ) -> Result<Reply, ApiError> {
        let to = plan_name(&to)?;
        if to == name && state.rotation_plans.contains_key(&name) {
            return Ok(Reply::RenameRotationPlan {});
        }
        if state.rotation_plans.contains_key(&to) {
            return Err(taken("plan", &to));
        }
        let mut plans = state.rotation_plans.clone();
        let plan = plans
            .remove(&name)
            .ok_or_else(|| ApiError::new("No such plan"))?;
        plans.insert(to.clone(), plan);
        self.save_rotation_plans(state, plans)?;
        // The accounts on it follow it.
        self.repoint_plans(state, &name, Some(&to))?;
        Ok(Reply::RenameRotationPlan {})
    }

    pub(super) fn delete_rotation_plan(
        &self,
        state: &mut State,
        name: String,
    ) -> Result<Reply, ApiError> {
        let mut plans = state.rotation_plans.clone();
        plans
            .remove(&name)
            .ok_or_else(|| ApiError::new("No such plan"))?;
        self.save_rotation_plans(state, plans)?;
        // The accounts on it stop routing.
        self.repoint_plans(state, &name, None)?;
        Ok(Reply::DeleteRotationPlan {})
    }

    pub(super) fn set_account_rotation(
        &self,
        state: &mut State,
        id: String,
        rotation: AccountRotation,
    ) -> Result<Reply, ApiError> {
        if let Some(plan) = &rotation.plan
            && !state.rotation_plans.contains_key(plan)
        {
            return Err(ApiError::new(format!("No plan '{plan}'")));
        }
        if rotation.running && rotation.plan.is_none() {
            return Err(ApiError::new("Choose a plan to start"));
        }
        self.edit_account(state, &id, |a| a.rotation = rotation)?;
        self.upserted(state, &id);
        Ok(Reply::SetAccountRotation {})
    }

    pub(super) fn ship_command(
        self: &Arc<Self>,
        state: &mut State,
        id: String,
        mode: RotationMode,
    ) -> Result<Reply, ApiError> {
        let resume = state.find(&id)?.rotation.resume_after_switch;
        let at = unix_ms();
        tracing::info!(account = %id, "ship switch requested: {}", mode.command());
        state.commands.insert(id.clone(), ShipCommand { mode, at });
        // A fresh command tries the ship again at once.
        state.switch_failed.remove(&id);
        // A paused bot (in the game, stopped) starts (`resume_after_switch`).
        let paused = state.status_of(&id) == Status::Online
            && !state.live.get(&id).is_some_and(|l| l.running);
        if resume && paused {
            tracing::info!(account = %id, "resuming the bot for {}", mode.command());
            self.start_bot(state.live_mut(&id), &id);
        }
        self.upserted(state, &id);
        Ok(Reply::ShipCommand {})
    }

    /// Writes `schedules` to disk, then makes them current and tells the UIs.
    pub(super) fn save_schedules(
        &self,
        state: &mut State,
        schedules: BTreeMap<String, Schedule>,
    ) -> Result<(), ApiError> {
        let file = SchedulesFile { schedules };
        self.write(SCHEDULES_FILE, "schedules", &file)?;
        state.schedules = file.schedules;
        let _ = self.events.send(FleetEvent::Schedules {
            schedules: state.named_schedules(),
        });
        Ok(())
    }

    /// Writes `plans` to disk, then makes them current and tells the UIs.
    pub(super) fn save_rotation_plans(
        &self,
        state: &mut State,
        plans: BTreeMap<String, RotationPlan>,
    ) -> Result<(), ApiError> {
        let file = RotationPlansFile { plans };
        self.write(ROTATION_PLANS_FILE, "plans", &file)?;
        state.rotation_plans = file.plans;
        let _ = self.events.send(FleetEvent::RotationPlans {
            plans: state.named_rotation_plans(),
        });
        Ok(())
    }

    /// The profiles on schedule `name` follow `to`, or have none.
    fn repoint_schedule(
        &self,
        state: &mut State,
        name: &str,
        to: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut profiles = state.profiles.clone();
        for profile in profiles.values_mut() {
            if profile.scheduler.schedule.as_deref() == Some(name) {
                profile.scheduler.schedule = to.map(str::to_owned);
            }
        }
        self.save_profiles(state, profiles)
    }

    /// The accounts following plan `name` follow `to`, or stop (none).
    pub(super) fn repoint_plans(
        &self,
        state: &mut State,
        name: &str,
        to: Option<&str>,
    ) -> Result<(), ApiError> {
        let mut accounts = state.accounts.clone();
        let mut moved = Vec::new();
        for account in (accounts.iter_mut()).filter(|a| a.rotation.plan.as_deref() == Some(name)) {
            account.rotation.plan = to.map(str::to_owned);
            account.rotation.running &= to.is_some();
            moved.push(account.id.clone());
        }
        if moved.is_empty() {
            return Ok(());
        }
        self.save(state, accounts)?;
        for id in moved {
            self.upserted(state, &id);
        }
        Ok(())
    }
}

/// A plan's name, trimmed, if it's one.
pub(super) fn plan_name(name: &str) -> Result<String, ApiError> {
    valid_name(name, "A plan", 60)
}
