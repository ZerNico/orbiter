//! The fleet's in-game groups, formed and kept from the Fleet page: a [`Pact`] on the account
//! that leads, its members by user id. Each bot is given its part ([`PactRole`]) and the Group
//! Manager does the rest: the leader invites, the fleet's accounts take its invite.

use std::sync::Arc;
use std::time::{Duration, Instant};

use super::{Fleet, State, Status};
use crate::api::{ApiError, GroupAction, Pact, PactMember, Reply};
use crate::game::behaviours::group::{GroupOrder, PactRole};
use crate::game::bot::group_message;

/// A group formed once is given up this long after it was asked for, all in or not.
const PACT_LAPSE: Duration = Duration::from_secs(120);

impl State {
    /// The account's user id in the game, while it's signed in.
    pub(super) fn user_id(&self, id: &str) -> Option<i32> {
        let (_, session) = self.live.get(id)?.session.as_ref()?;
        session.user_id.parse().ok()
    }

    /// The game server it's on, while signed in.
    fn server_of(&self, id: &str) -> Option<&str> {
        Some(self.live.get(id)?.session.as_ref()?.0.as_str())
    }

    /// Its hero's name in the game, else the account's.
    fn hero_name(&self, id: &str) -> String {
        (self.live.get(id))
            .and_then(|l| l.game.as_ref())
            .map(|g| g.hero_name.clone())
            .filter(|n| !n.is_empty())
            .or_else(|| self.find(id).ok().map(|a| a.name.clone()))
            .unwrap_or_default()
    }

    /// The account's part in a fleet's group: leading its own, or a member of another account's.
    pub(super) fn pact_role(&self, id: &str) -> Option<PactRole> {
        let me = self.user_id(id)?;
        let role = |leader: i32, pact: &Pact| PactRole {
            leader,
            members: pact.members.iter().map(|m| m.id).collect(),
        };
        if let Some(pact) = &self.find(id).ok()?.pact {
            return Some(role(me, pact));
        }
        (self.accounts.iter()).filter(|a| a.id != id).find_map(|a| {
            let pact = a.pact.as_ref()?;
            let leader = self.user_id(&a.id)?;
            (pact.members.iter().any(|m| m.id == me)).then(|| role(leader, pact))
        })
    }

    /// The fleet's account with this user id.
    fn account_of(&self, user: i32) -> Option<String> {
        (self.accounts.iter())
            .find(|a| self.user_id(&a.id) == Some(user))
            .map(|a| a.id.clone())
    }
}

impl Fleet {
    /// The pacts changed by `edit` (on a copy of the accounts), saved and shown; one left
    /// without members gone.
    fn edit_pacts(
        &self,
        state: &mut State,
        edit: impl FnOnce(&mut Vec<super::Account>),
    ) -> Result<(), ApiError> {
        let mut accounts = state.accounts.clone();
        edit(&mut accounts);
        for account in &mut accounts {
            account.pact.take_if(|p| p.members.is_empty());
        }
        let changed: Vec<String> = (accounts.iter().zip(&state.accounts))
            .filter(|(new, old)| new.pact != old.pact)
            .map(|(a, _)| a.id.clone())
            .collect();
        if changed.is_empty() {
            return Ok(());
        }
        self.save(state, accounts)?;
        for id in &changed {
            self.upserted(state, id);
        }
        Ok(())
    }

    pub(super) fn form_group(
        self: &Arc<Self>,
        state: &mut State,
        ids: &[String],
    ) -> Result<Reply, ApiError> {
        let [leader, rest @ ..] = ids else {
            return Err(ApiError::new("Pick the accounts for the group"));
        };
        if rest.is_empty() {
            return Err(ApiError::new("A group needs two accounts at least"));
        }
        let server = state.server_of(leader).map(str::to_owned);
        let mut members = Vec::new();
        for id in ids {
            let account = state.find(id)?;
            let user = state
                .user_id(id)
                .filter(|_| state.status_of(id) == Status::Online);
            let Some(user) = user else {
                return Err(ApiError::new(format!("{} isn't in the game", account.name)));
            };
            if state.server_of(id) != server.as_deref() {
                return Err(ApiError::new(format!(
                    "{} is on another server",
                    account.name
                )));
            }
            if id != leader {
                members.push(PactMember {
                    id: user,
                    name: state.hero_name(id),
                });
            }
        }
        let users: Vec<i32> = members.iter().map(|m| m.id).collect();
        self.edit_pacts(state, |accounts| {
            for account in accounts.iter_mut() {
                // Each in one group: out of any other.
                if ids.contains(&account.id) {
                    account.pact = None;
                } else if let Some(pact) = &mut account.pact {
                    pact.members.retain(|m| !users.contains(&m.id));
                }
            }
            if let Some(account) = accounts.iter_mut().find(|a| &a.id == leader) {
                account.pact = Some(Pact {
                    members,
                    keep: false,
                });
            }
        })?;
        state.pact_since.insert(leader.clone(), Instant::now());
        self.watch_paused(state);
        Ok(Reply::FormGroup {})
    }

    /// Keep together on: the group `id` leads, as it is now and as it was to be formed.
    pub(super) fn keep_group(
        self: &Arc<Self>,
        state: &mut State,
        id: &str,
        keep: bool,
    ) -> Result<Reply, ApiError> {
        state.find(id)?;
        let mut pact = state.find(id)?.pact.clone().unwrap_or_default();
        if keep {
            let group = (state.live.get(id))
                .and_then(|l| l.game.as_ref())
                .and_then(|g| g.group.as_ref())
                .filter(|g| g.leading);
            if group.is_none() && pact.members.is_empty() {
                return Err(ApiError::new("It doesn't lead a group"));
            }
            for member in group.iter().flat_map(|g| &g.members) {
                if !pact.members.iter().any(|m| m.id == member.id) {
                    pact.members.push(PactMember {
                        id: member.id,
                        name: member.name.clone(),
                    });
                }
            }
            pact.keep = true;
        }
        self.edit_pacts(state, |accounts| {
            if let Some(account) = accounts.iter_mut().find(|a| a.id == id) {
                account.pact = keep.then_some(pact);
            }
        })?;
        self.watch_paused(state);
        Ok(Reply::KeepGroup {})
    }

    /// `account` into the group `id` leads: on its pact, a kept one or one formed once.
    pub(super) fn add_to_group(
        self: &Arc<Self>,
        state: &mut State,
        id: &str,
        account: &str,
    ) -> Result<Reply, ApiError> {
        state.find(id)?;
        let name = state.find(account)?.name.clone();
        let Some(user) = state.user_id(account) else {
            return Err(ApiError::new(format!("{name} isn't in the game")));
        };
        if state.server_of(account) != state.server_of(id) {
            return Err(ApiError::new(format!("{name} is on another server")));
        }
        let member = PactMember {
            id: user,
            name: state.hero_name(account),
        };
        let fresh = state.find(id)?.pact.is_none();
        self.edit_pacts(state, |accounts| {
            for a in accounts.iter_mut() {
                if a.id == account {
                    a.pact = None;
                } else if let Some(pact) = &mut a.pact
                    && a.id != id
                {
                    pact.members.retain(|m| m.id != user);
                }
            }
            if let Some(leader) = accounts.iter_mut().find(|a| a.id == id) {
                let pact = leader.pact.get_or_insert_with(Pact::default);
                if !pact.members.iter().any(|m| m.id == user) {
                    pact.members.push(member);
                }
            }
        })?;
        if fresh {
            state.pact_since.insert(id.to_owned(), Instant::now());
        }
        self.watch_paused(state);
        Ok(Reply::AddToGroup {})
    }

    /// The others kicked by the leader, then every one of the fleet's accounts in it leaving;
    /// its pact gone.
    pub(super) fn disband_group(&self, state: &mut State, id: &str) -> Result<Reply, ApiError> {
        state.find(id)?;
        let connection = state.connection(id)?;
        let group = (state.live.get(id))
            .and_then(|l| l.game.as_ref())
            .and_then(|g| g.group.clone());
        let mut ours = vec![id.to_owned()];
        if let Some(group) = &group {
            for member in &group.members {
                match state.account_of(member.id) {
                    Some(account) => ours.push(account),
                    None if group.leading => {
                        (connection.events).send_all([group_message(GroupOrder::Kick(member.id))])
                    }
                    None => {}
                }
            }
        }
        // The leader last, so the kicks go first.
        for account in ours.iter().rev() {
            if let Ok(c) = state.connection(account) {
                c.events.send_all([group_message(GroupOrder::Leave)]);
            }
        }
        self.edit_pacts(state, |accounts| {
            for a in accounts.iter_mut() {
                if ours.contains(&a.id) {
                    a.pact = None;
                }
            }
        })?;
        Ok(Reply::DisbandGroup {})
    }

    /// A hand action on the group of `id` told to its pacts: a member leaving or kicked is out
    /// of it, the leader leaving ends it, and the lead handed to another of the fleet's accounts
    /// takes it along; a player invited by id into a kept group is kept too.
    pub(super) fn pact_follows(
        &self,
        state: &mut State,
        id: &str,
        action: &GroupAction,
    ) -> Result<(), ApiError> {
        let me = state.user_id(id);
        let new_leader = match action {
            GroupAction::Lead { member } => state.account_of(*member),
            _ => None,
        };
        let old = (state.find(id)?.pact.clone()).filter(|_| me.is_some());
        self.edit_pacts(state, |accounts| {
            for a in accounts.iter_mut() {
                let mine = a.id == id;
                let Some(pact) = &mut a.pact else { continue };
                match action {
                    GroupAction::Leave if mine => a.pact = None,
                    GroupAction::Leave => pact.members.retain(|m| Some(m.id) != me),
                    GroupAction::Kick { member } if mine => {
                        pact.members.retain(|m| m.id != *member);
                    }
                    GroupAction::Lead { .. } if mine => a.pact = None,
                    GroupAction::InviteId { player }
                        if mine && pact.keep && !pact.members.iter().any(|m| m.id == *player) =>
                    {
                        pact.members.push(PactMember {
                            id: *player,
                            name: String::new(),
                        });
                    }
                    _ => {}
                }
            }
            // The lead to another of ours: the pact goes with it, the old leader a member.
            if let (Some(to), Some(mut pact), Some(me), GroupAction::Lead { member }) =
                (new_leader, old, me, action)
            {
                pact.members.retain(|m| m.id != *member);
                pact.members.insert(
                    0,
                    PactMember {
                        id: me,
                        name: String::new(),
                    },
                );
                if let Some(a) = accounts.iter_mut().find(|a| a.id == to) {
                    a.pact = Some(pact);
                }
            }
        })
    }

    /// A group formed once is done when everyone's in the leader's group, or when it lapsed.
    pub(super) fn settle_pact(&self, state: &mut State, id: &str) {
        let Some(pact) = (state.find(id).ok()).and_then(|a| a.pact.as_ref()) else {
            return;
        };
        if pact.keep {
            return;
        }
        let group = (state.live.get(id))
            .and_then(|l| l.game.as_ref())
            .and_then(|g| g.group.as_ref());
        let all_in = pact
            .members
            .iter()
            .all(|m| group.is_some_and(|g| g.members.iter().any(|x| x.id == m.id)));
        let lapsed = (state.pact_since.get(id)).is_none_or(|at| at.elapsed() >= PACT_LAPSE);
        if !(all_in || lapsed) {
            return;
        }
        state.pact_since.remove(id);
        // Not fatal: it's settled again on the next tick.
        let _ = self.edit_pacts(state, |accounts| {
            if let Some(a) = accounts.iter_mut().find(|a| a.id == id) {
                a.pact = None;
            }
        });
    }
}
