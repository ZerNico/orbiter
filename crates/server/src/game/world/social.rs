//! The group, its invites, and the clans looked up or applied to.

use std::collections::BTreeMap;

use orbiter_protocol::{
    AnyPlayerAttributeModule, InvitationMode, InvitationRemovalCommandReason, Message,
};

use super::{Ms, World};

impl World {
    /// [`World::apply`] for these messages.
    pub(super) fn apply_social(&mut self, message: &Message, now: Ms) {
        match message {
            Message::GroupInitializationCommand(init) => {
                self.group_kept = false;
                self.group = Some(Group {
                    leader: init.leaderId,
                    max_size: init.maxSize,
                    open: (init.invitationMode.as_ref())
                        .is_some_and(|m| m.mode == InvitationMode::FREE_FOR_ALL),
                    members: (init.members.iter().flatten())
                        .map(|m| {
                            let member = Member {
                                name: m.name.clone(),
                                map: m
                                    .location
                                    .as_ref()
                                    .map_or(0, |l| u32::try_from(l.mapId).unwrap_or(0)),
                                logged_out: m.loggedOut,
                                at: m.location.as_ref().map_or((0, 0), |l| (l.x, l.y)),
                                at_since: now,
                                cloaked: m.cloaked,
                                active: m.active,
                                in_gate: m.raidGateGameStage.as_ref().is_some_and(|g| g.isInGate),
                                stage: m.raidGateGameStage.as_ref().map_or(0, |g| g.gameStage),
                                hp: m.health.as_ref().map_or((0, 0), |h| (h.hp, h.hpMax)),
                            };
                            (m.id, member)
                        })
                        .collect(),
                });
            }
            Message::GroupMemberUpdateCommand(update) => {
                if let Some(group) = &mut self.group {
                    self.group_kept = false;
                    let member = group.members.entry(update.playerId).or_default();
                    for change in update.updates.iter().flatten() {
                        match change.as_ref() {
                            AnyPlayerAttributeModule::LocationModule(l) => {
                                (member.map, member.at, member.at_since) =
                                    (u32::try_from(l.mapId).unwrap_or(0), (l.x, l.y), now);
                            }
                            AnyPlayerAttributeModule::ActivityModule(a) => member.active = a.active,
                            AnyPlayerAttributeModule::CloakDeviceActivityModule(c) => {
                                member.cloaked = c.active;
                            }
                            AnyPlayerAttributeModule::RaidGateGameStageModule(g) => {
                                (member.in_gate, member.stage) = (g.isInGate, g.gameStage);
                            }
                            AnyPlayerAttributeModule::MemberLoggedOutModule(l) => {
                                member.logged_out = l.loggedOut;
                            }
                            AnyPlayerAttributeModule::HealthModule(h) => {
                                member.hp = (h.hp, h.hpMax);
                            }
                            _ => {}
                        }
                    }
                }
            }
            Message::LeaderChangeCommand(change) => {
                if let Some(group) = &mut self.group {
                    group.leader = change.leaderId;
                }
            }
            Message::MemberLeaveCommand(leave) => {
                let me = self.hero_id();
                if me == Some(leave.playerId) {
                    self.group = None;
                } else if let Some(group) = &mut self.group {
                    group.members.remove(&leave.playerId);
                }
            }
            Message::GroupCloseCommand(_) => self.group = None,
            Message::InvitationModeModule(mode) => {
                if let Some(group) = &mut self.group {
                    group.open = mode.mode == InvitationMode::FREE_FOR_ALL;
                }
            }
            Message::InvitationBlockModule(block) => self.invites.blocked = Some(block.active),
            Message::InvitationInitializationCommand(invite) => {
                let me = self.hero_id();
                if me == Some(invite.inviterId) {
                    self.invites.sent.insert(invite.candidateId, now);
                } else if me == Some(invite.candidateId) {
                    self.invites
                        .received
                        .retain(|(from, ..)| *from != invite.inviterId);
                    (self.invites.received).push((
                        invite.inviterId,
                        invite.inviterName.clone(),
                        now,
                    ));
                }
            }
            Message::InvitationRemovalCommand(removal) => {
                let me = self.hero_id();
                if me == Some(removal.inviterId) {
                    self.invites.sent.remove(&removal.candidateId);
                    if matches!(
                        removal.reason,
                        InvitationRemovalCommandReason::TIMEOUT
                            | InvitationRemovalCommandReason::REJECT
                    ) {
                        self.invites.refused.insert(removal.candidateId, now);
                    }
                } else if me == Some(removal.candidateId) {
                    self.invites
                        .received
                        .retain(|(from, ..)| *from != removal.inviterId);
                }
            }
            Message::InvitationErrorCommand(error) => {
                self.invites.sent.remove(&error.candidateId);
                self.invites.refused.insert(error.candidateId, now);
                self.invites
                    .received
                    .retain(|(from, ..)| *from != error.inviterId);
            }
            Message::ClanSearchNameTagCommand(found) => {
                let clans = (found.infoCommandList.iter().flatten())
                    .map(|c| (c.id, c.tag.clone(), c.name.clone()))
                    .collect();
                self.clan_search = Some((found.lookup.clone(), clans));
            }
            Message::ApplyClanCommand(applied) => {
                tracing::info!(
                    "clan application to {}: {}",
                    applied.clanId,
                    if applied.success { "sent" } else { "refused" }
                );
                self.clan_applied = Some((applied.clanId, applied.success));
            }
            _ => {}
        }
    }
}

/// The group invites to and from the hero.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Invites {
    /// Blocked, once the server said (assumed not on each ship init; then
    /// `InvitationBlockModule`).
    pub blocked: Option<bool>,
    /// To the hero, waiting: who from, their name, since when.
    pub received: Vec<(i32, String, Ms)>,
    /// The hero's, waiting, by who to, since when; and who refused one or let it lapse, when.
    pub sent: BTreeMap<i32, Ms>,
    pub refused: BTreeMap<i32, Ms>,
}

/// A group: its leader, size, whether members may invite, and
/// its members by id with their names.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Group {
    pub leader: i32,
    pub max_size: i32,
    pub open: bool,
    pub members: BTreeMap<i32, Member>,
}

/// A group member, as the group panel has it: the map it's on (0: not known), logged out or
/// not.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Member {
    pub name: String,
    pub map: u32,
    pub logged_out: bool,
    /// Where on its map, as of when; cloaked; active (not dead); in a raid gate.
    pub at: (i32, i32),
    pub at_since: Ms,
    pub cloaked: bool,
    pub active: bool,
    pub in_gate: bool,
    /// Its raid gate's stage (0: none said).
    pub stage: i32,
    /// Its hull now and at most (`HealthModule`; 0 at most: not said).
    pub hp: (i64, i64),
}

/// A clan as a search lists it: id, tag, name.
pub type Clan = (i32, String, String);
