//! Group automation: invites blocked or not as set, members let
//! to invite while leading, then at most one action a second: accept an invite from a tagged
//! player, invite a tagged player, or leave once no member has the accept tag.
//!
//! The fleet's group board: every account running a group gate (Hades, Quarantine Zone, LoW) says
//! which and its stage ([`GateSeat`], through [`crate::game::hub`]); the board's leader for a gate invites the others by id, no tag needed, they
//! take its invite, and the gate's run waits for them on its stage ([`BoardHold`]). One Orbiter's
//! accounts on one game server, so no relay.
//!
//! The fleet's groups ([`PactRole`], formed from the Fleet page): the leader invites the members
//! by id, the fleet's accounts among them take its invite, and while it's kept together that goes
//! on whenever one drops out. Its members count as tagged, and the Group Manager kicks none.

use std::collections::{BTreeMap, BTreeSet};

use crate::api::{BoardEntry, BoardGate, Profile, Recovery};
use crate::game::bot::Orders;
use crate::game::company::HOME_MAPS;
use crate::game::hub::{Post, View};
use crate::game::world::{Group, Ms, World, due, secs};

/// An invite waits this long…
const INVITE_TIMEOUT: Ms = 60_000;
/// …a player who refused one, or let it lapse, isn't asked again for this long…
const REFUSED_WAIT: Ms = 120_000;
/// …at most one action this often…
const ACTION_GAP: Ms = 1000;
/// …the block and mode sent again after this long…
const RETRY: Ms = 5000;
/// …and it leaves after this many ticks in a row without a tagged member (a vote a tick,
/// no wait between them).
const LEAVE_AFTER: u32 = 20;
/// The Group Manager checks this often…
const CHECK_GAP: Ms = 2000;
/// …counts a member seen on our map this recently as here…
const SIGHTING_FRESH: Ms = 30_000;
/// …and doesn't invite one it kicked again for this long.
const KICKED_WAIT: Ms = 30_000;
/// A group of unknown size holds this many.
const GROUP_SIZE: i32 = 8;
/// A group kept over a reconnect that the server says nothing of this long: a relog, and after
/// that, dropped.
const KEPT_WAIT: Ms = 10_000;

/// A run waits for the board's members on its stage at most this long.
const BOARD_HOLD: Ms = 60_000;

/// What an account running a group gate's module says of it: the gate, its stage (0: not in
/// yet) and the group it's in, by its leader's user id. Only while its bot runs: a
/// paused or logging-out account isn't going for its gate, so it's off the board, never its
/// leader.
#[derive(Debug, Clone, PartialEq)]
pub struct GateSeat {
    pub gate: BoardGate,
    pub stage: i32,
    pub group_leader: Option<i32>,
}

impl Post for GateSeat {}

/// The fleet's group board as an account sees it: the entries on its game server, by user id.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Board(pub Vec<BoardEntry>);

impl Board {
    /// Sorted by user id, each gate's leader marked: the lowest user id among those leading a
    /// group, else among those in none (one in another's group follows that one).
    pub fn new(mut entries: Vec<BoardEntry>) -> Self {
        entries.sort_by_key(|e| e.user_id);
        let leader = |gate: BoardGate, entries: &[BoardEntry]| {
            let of = || entries.iter().filter(move |e| e.gate == gate);
            (of().find(|e| e.group_leader == e.user_id))
                .or_else(|| of().find(|e| e.group_leader == 0))
                .map(|e| e.user_id)
        };
        let leaders: Vec<_> = [BoardGate::Hades, BoardGate::Quarantine, BoardGate::Low]
            .into_iter()
            .filter_map(|g| leader(g, &entries))
            .collect();
        for e in &mut entries {
            e.leader = leaders.contains(&e.user_id);
        }
        Self(entries)
    }

    /// The board of the account's game server: it and the others there whose bot runs a group
    /// gate's module.
    pub fn of(view: &View) -> Self {
        let entries = view.on_server().posts::<GateSeat>().map(|p| BoardEntry {
            account: p.by.name.to_string(),
            user_id: p.by.user_id,
            gate: p.value.gate,
            stage: p.value.stage,
            map: p.map.unwrap_or(0),
            group_leader: p.value.group_leader.unwrap_or(0),
            leader: false,
        });
        Self::new(entries.collect())
    }

    pub fn mine(&self, me: i32) -> Option<&BoardEntry> {
        self.0.iter().find(|e| e.user_id == me)
    }

    /// The others going for the same gate as `me`.
    pub fn mates(&self, me: i32) -> impl Iterator<Item = &BoardEntry> {
        let gate = self.mine(me).map(|e| e.gate);
        (self.0.iter()).filter(move |e| Some(e.gate) == gate && e.user_id != me)
    }

    /// The board's leader for `me`'s gate.
    pub fn leader(&self, me: i32) -> Option<&BoardEntry> {
        let gate = self.mine(me)?.gate;
        self.0.iter().find(|e| e.gate == gate && e.leader)
    }

    /// For `me`'s gate and stage: how many are on its map in its group (`me` counted), and how
    /// many are going for that stage at all.
    pub fn on_stage(&self, me: i32) -> Option<(usize, usize)> {
        let mine = self.mine(me)?;
        let stage = || (self.0.iter()).filter(|e| e.gate == mine.gate && e.stage == mine.stage);
        let ready = stage()
            .filter(|e| e.map == mine.map && e.group_leader != 0)
            .filter(|e| e.group_leader == mine.group_leader)
            .count();
        Some((ready, stage().count()))
    }
}

/// The fleet's group the account is in (see [`crate::api::Pact`]): its leader and the others,
/// by user id.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct PactRole {
    pub leader: i32,
    pub members: Vec<i32>,
}

impl PactRole {
    pub fn has(&self, id: i32) -> bool {
        self.leader == id || self.members.contains(&id)
    }
}

/// A group gate's run held back while the board's members going for its stage aren't all on
/// its map in its group yet, at most [`BOARD_HOLD`].
#[derive(Default)]
pub struct BoardHold {
    since: Option<Ms>,
}

impl BoardHold {
    /// What it waits for, or nothing: the run goes on.
    pub fn wait(&mut self, world: &World, now: Ms) -> Option<String> {
        let me = world.hero_id()?;
        let held = (world.board.on_stage(me)).filter(|(ready, coming)| ready < coming);
        let Some((ready, coming)) = held else {
            self.since = None;
            return None;
        };
        let since = *self.since.get_or_insert(now);
        (now < since + BOARD_HOLD).then(|| format!("Waiting for board ({ready}/{coming} ready)"))
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum GroupOrder {
    /// Invites blocked or not, whichever it isn't (`GroupInvitationBlockToggleRequest`).
    ToggleBlock,
    /// Members may invite, or the leader only.
    Open(bool),
    Accept(i32),
    InviteName(String),
    InviteId(i32),
    Leave,
    /// Leading: this member out, or made the leader.
    Kick(i32),
    Lead(i32),
    /// Turn down this player's invite.
    Decline(i32),
}

#[derive(Default)]
pub struct GroupKeeper {
    toggled_at: Option<Ms>,
    mode_at: Option<Ms>,
    next_action: Ms,
    leave_votes: u32,
    /// Invites sent, until the server echoes them or they lapse.
    asked: BTreeMap<i32, Ms>,
    /// Members kicked, not invited again for a while; players a module holds back from the
    /// invites until then.
    kicked: BTreeMap<i32, Ms>,
    held: BTreeMap<i32, Ms>,
    /// No group formed until then (a module's wish).
    paused_until: Ms,
    /// The Group Manager's members out of place, since when; the map it last saw; its last
    /// check; and each member last seen on our map, when.
    flagged: BTreeMap<i32, Ms>,
    last_map: Option<u32>,
    checked_at: Option<Ms>,
    sightings: BTreeMap<i32, Ms>,
    /// The group the server last said the hero is in, kept over a reconnect: carried into the
    /// new connection's world, unconfirmed since then, and whether a relog was tried for it.
    last: Option<Group>,
    carry: bool,
    unconfirmed: bool,
    kept_since: Option<Ms>,
    relogged: bool,
}

impl GroupKeeper {
    /// A new connection: the group it was in kept until the server says,
    /// the block and mode sent again, the leave count and the action wait started over.
    pub fn joined(&mut self) {
        self.carry = self.last.is_some();
        self.kept_since = None;
        (self.toggled_at, self.mode_at) = (None, None);
        (self.leave_votes, self.next_action) = (0, 0);
    }

    /// The group kept over a reconnect: in the new world until the
    /// server says anything of it; nothing for 10 s, a relog so it sends it; nothing after that
    /// either, dropped.
    pub fn keep(&mut self, world: &mut World, now: Ms, orders: &mut Orders) {
        if std::mem::take(&mut self.carry)
            && world.group.is_none()
            && let Some(group) = self.last.clone()
        {
            (world.group, world.group_kept) = (Some(group), true);
            self.unconfirmed = true;
        }
        if !world.group_kept {
            self.unconfirmed = false;
            if world.group.is_some() {
                self.relogged = false;
            }
            if self.last != world.group {
                self.last.clone_from(&world.group);
            }
            return;
        }
        if !self.unconfirmed {
            return;
        }
        let since = *self.kept_since.get_or_insert(now);
        if now < since + KEPT_WAIT {
            return;
        }
        (self.unconfirmed, self.kept_since) = (false, None);
        if self.relogged {
            tracing::info!("group: no group from the server after a relog either, dropping it");
            (world.group, world.group_kept) = (None, false);
            (self.last, self.relogged) = (None, false);
        } else {
            tracing::info!("group: no group from the server 10 s after reconnecting, relogging");
            self.relogged = true;
            orders.recover = Some(Recovery::Reconnect);
        }
    }

    /// The Group Manager, leading: a member without the invite
    /// tag out at once; a member with the leader tag made the leader; a member off our map, or
    /// on it but out of sight, out after the grace time (not on a map without portals, where
    /// nobody could follow).
    pub fn manage(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let settings = &profile.behaviours.group_manager;
        let (Some(me), Some(map)) = (world.hero_id(), world.map_id) else {
            return;
        };
        let group = world.group.as_ref().filter(|g| g.leader == me);
        let Some(group) = group.filter(|_| settings.enabled) else {
            self.flagged.clear();
            return;
        };
        // Our map changed: who's out of place and who was seen are about the last one.
        if self.last_map.is_some_and(|m| m != map) {
            self.flagged.clear();
            self.sightings.clear();
        }
        self.last_map = Some(map);
        let pact = |id: i32| world.pact.as_ref().is_some_and(|p| p.has(id));
        // The fleet's group's members stay, whatever the Group Manager would say.
        let members = || (group.members.iter()).filter(move |&(&id, _)| id != me && !pact(id));
        for (&id, _) in members() {
            if world.ships.contains_key(&id) {
                self.sightings.insert(id, now);
            }
        }
        self.sightings
            .retain(|id, _| group.members.contains_key(id) && !pact(*id));
        if !due(self.checked_at, CHECK_GAP, now) {
            return;
        }
        self.checked_at = Some(now);
        self.flagged
            .retain(|id, _| group.members.contains_key(id) && !pact(*id));
        // The board's members are kept as invited, but only a tag makes a leader: two accounts on
        // the board would hand the lead back and forth.
        if settings.kick_no_invited
            && let Some(tag) = &profile.group.invite_tag
        {
            for (&id, member) in members() {
                if !has_tag(profile, id, tag) && !world.board.mates(me).any(|e| e.user_id == id) {
                    tracing::info!(
                        "group manager: kicking {}: not on the invite list",
                        member.name
                    );
                    self.kick(id, now, orders);
                }
            }
        }
        if let Some(tag) = &settings.leader_tag
            && let Some((&id, member)) = members().find(|&(&id, _)| has_tag(profile, id, tag))
        {
            tracing::info!("group manager: making {} the leader", member.name);
            orders.group.push(GroupOrder::Lead(id));
            return;
        }
        if world.portals.is_empty() || !(settings.kick_off_map || settings.kick_not_nearby) {
            self.flagged.clear();
            return;
        }
        let grace = secs(settings.wrong_map_timeout_s);
        for (&id, member) in members() {
            let seen = world.ships.contains_key(&id)
                || (!member.logged_out
                    && self
                        .sightings
                        .get(&id)
                        .is_some_and(|&at| now < at + SIGHTING_FRESH && member.at_since <= at));
            // A member on an X-1 counts as with a leader on another.
            let home = |m: u32| HOME_MAPS.contains(&m);
            let off_map = settings.kick_off_map
                && !seen
                && !(member.map == map || home(member.map) && home(map));
            let not_nearby =
                settings.kick_not_nearby && member.map == map && !world.ships.contains_key(&id);
            if !off_map && !not_nearby {
                self.flagged.remove(&id);
                continue;
            }
            let since = *self.flagged.entry(id).or_insert(now);
            if now >= since + grace && since != now {
                let why = if off_map {
                    format!("off the map (on map {}, ours {map})", member.map)
                } else {
                    "out of sight on our map".to_owned()
                };
                tracing::info!(
                    "group manager: kicking {}: {why} for {} s",
                    member.name,
                    now.saturating_sub(since) / 1000
                );
                self.kick(id, now, orders);
            }
        }
    }

    /// No group formed (no invites, none taken) until `until`; 0: again now.
    pub fn pause(&mut self, until: Ms) {
        self.paused_until = until;
    }

    /// A player that may be invited now: not kicked lately, not held back, not refused lately.
    fn invitable(&self, world: &World, id: i32, now: Ms) -> bool {
        due(self.kicked.get(&id).copied(), KICKED_WAIT, now)
            && self.held.get(&id).is_none_or(|&until| now >= until)
            && due(world.invites.refused.get(&id).copied(), REFUSED_WAIT, now)
    }

    /// Players a module holds back from the auto-invite, each until then (0: no longer).
    pub fn hold(&mut self, holds: Vec<(i32, Ms)>) {
        for (id, until) in holds {
            if until == 0 {
                self.held.remove(&id);
            } else {
                self.held.insert(id, until);
            }
        }
    }

    /// The group board: its leader for our gate taken up on its invite, or, leading it, the
    /// next member not in a group invited by id while there's room. True: it acted.
    fn board(
        &mut self,
        world: &World,
        me: i32,
        group: Option<&Group>,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let Some(leader) = world.board.leader(me) else {
            return false;
        };
        if leader.user_id != me {
            let invite = (world.invites.received.iter())
                .filter(|(_, _, at)| now < at + INVITE_TIMEOUT)
                .find(|(from, ..)| *from == leader.user_id);
            if group.is_none()
                && let Some((from, name, _)) = invite
            {
                tracing::info!("group board: accepting {name}'s invite");
                orders.group.push(GroupOrder::Accept(*from));
                return true;
            }
            return false;
        }
        if group.is_some_and(|g| g.leader != me) {
            return false;
        }
        let members = group.map_or(1, |g| g.members.len());
        let size = cap(group);
        let pending: BTreeSet<_> = world.invites.sent.keys().chain(self.asked.keys()).collect();
        if (members + pending.len()) as i32 >= size {
            return false;
        }
        let candidate = world.board.mates(me).find(|e| {
            e.group_leader == 0
                && !pending.contains(&e.user_id)
                && self.invitable(world, e.user_id, now)
        });
        let Some(mate) = candidate else {
            return false;
        };
        tracing::info!("group board: inviting {}", mate.account);
        orders.group.push(GroupOrder::InviteId(mate.user_id));
        self.asked.insert(mate.user_id, now);
        true
    }

    /// The fleet's group: its leader, leading or in none, invites the next member not in it by
    /// id while there's room; a member in none takes an invite from any of it. True: it acted.
    fn pact(
        &mut self,
        world: &World,
        me: i32,
        group: Option<&Group>,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let Some(pact) = &world.pact else {
            return false;
        };
        if pact.leader != me {
            let invite = (world.invites.received.iter())
                .filter(|(_, _, at)| now < at + INVITE_TIMEOUT)
                .find(|(from, ..)| pact.has(*from));
            if group.is_none()
                && let Some((from, name, _)) = invite
            {
                tracing::info!("fleet group: accepting {name}'s invite");
                orders.group.push(GroupOrder::Accept(*from));
                return true;
            }
            return false;
        }
        if group.is_some_and(|g| g.leader != me) {
            return false;
        }
        let members = group.map_or(1, |g| g.members.len());
        let pending: BTreeSet<_> = world.invites.sent.keys().chain(self.asked.keys()).collect();
        if (members + pending.len()) as i32 >= cap(group) {
            return false;
        }
        let candidate = pact.members.iter().copied().find(|&id| {
            id != me
                && !group.is_some_and(|g| g.members.contains_key(&id))
                && !pending.contains(&id)
                && self.invitable(world, id, now)
        });
        let Some(id) = candidate else {
            return false;
        };
        tracing::info!("fleet group: inviting {id}");
        orders.group.push(GroupOrder::InviteId(id));
        self.asked.insert(id, now);
        true
    }

    fn kick(&mut self, id: i32, now: Ms, orders: &mut Orders) {
        orders.group.push(GroupOrder::Kick(id));
        self.flagged.remove(&id);
        self.kicked.insert(id, now);
    }

    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let settings = &profile.group;
        let Some(me) = world.hero_id() else {
            return;
        };
        let rested = |at: Option<Ms>| due(at, RETRY, now);
        if let Some(blocked) = world.invites.blocked
            && blocked != settings.block_invites
            && rested(self.toggled_at)
        {
            tracing::info!(
                "group: invites {}",
                if settings.block_invites {
                    "blocked"
                } else {
                    "allowed"
                }
            );
            orders.group.push(GroupOrder::ToggleBlock);
            self.toggled_at = Some(now);
        }
        let group = world.group.as_ref();
        let leading = world.leading();
        if let Some(group) = group
            && leading
            && group.open != settings.open_invites
            && rested(self.mode_at)
        {
            orders.group.push(GroupOrder::Open(settings.open_invites));
            self.mode_at = Some(now);
        }
        if now < self.next_action || now < self.paused_until {
            return;
        }
        // The board's members and the fleet's group's count as tagged.
        let tagged = |id: i32, tag: &str| {
            world.board.mates(me).any(|e| e.user_id == id)
                || world.pact.as_ref().is_some_and(|p| p.has(id))
                || has_tag(profile, id, tag)
        };
        self.asked.retain(|_, at| now < *at + INVITE_TIMEOUT);
        if self.pact(world, me, group, now, orders) || self.board(world, me, group, now, orders) {
            self.next_action = now + ACTION_GAP;
            return;
        }
        // Accept the first invite from a tagged player (or anyone without a tag).
        if settings.accept_invites && group.is_none() {
            let invite = (world.invites.received.iter())
                .filter(|(_, _, at)| now < at + INVITE_TIMEOUT)
                .find(|(from, ..)| {
                    settings
                        .accept_tag
                        .as_deref()
                        .is_none_or(|t| tagged(*from, t))
                });
            if let Some((from, name, _)) = invite {
                tracing::info!("group: accepting {name}'s invite");
                orders.group.push(GroupOrder::Accept(*from));
                self.next_action = now + ACTION_GAP;
                return;
            }
        }
        // Invite a tagged player, while there's room and it may.
        let may_invite = group.is_none_or(|g| leading || g.open);
        if settings.auto_invite
            && may_invite
            && let Some(tag) = &settings.invite_tag
        {
            let members = group.map_or(0, |g| g.members.len() as i32);
            let pending = (world.invites.sent.keys())
                .chain(self.asked.keys())
                .collect::<BTreeSet<_>>();
            let size = cap(group);
            if members + (pending.len() as i32) < size {
                let candidate = (profile.players.iter())
                    .filter_map(|(&id, p)| i32::try_from(id).ok().map(|id| (id, p)))
                    .find(|&(id, p)| {
                        id != me
                            && !pending.contains(&id)
                            && !group.is_some_and(|g| g.members.contains_key(&id))
                            && p.tags.iter().any(|t| t == tag)
                            && self.invitable(world, id, now)
                    });
                if let Some((id, player)) = candidate {
                    tracing::info!(
                        "group: inviting {}",
                        if player.username.is_empty() {
                            id.to_string()
                        } else {
                            player.username.clone()
                        }
                    );
                    orders.group.push(if player.username.is_empty() {
                        GroupOrder::InviteId(id)
                    } else {
                        GroupOrder::InviteName(player.username.clone())
                    });
                    self.asked.insert(id, now);
                    self.next_action = now + ACTION_GAP;
                    return;
                }
            }
        }
        // Leave once no other member has the accept tag (not when leading the invites).
        let gone = settings.leave_if_tag_gone
            && !(settings.auto_invite && leading)
            && group.is_some_and(|g| {
                settings
                    .accept_tag
                    .as_deref()
                    .is_some_and(|tag| !g.members.keys().any(|&id| id != me && tagged(id, tag)))
            });
        if !gone {
            self.leave_votes = 0;
            return;
        }
        self.leave_votes += 1;
        if self.leave_votes >= LEAVE_AFTER {
            tracing::info!("group: no member with the tag left, leaving");
            orders.group.push(GroupOrder::Leave);
            self.leave_votes = 0;
            self.next_action = now + ACTION_GAP;
        }
    }
}

/// The player carries `tag` on the profile's player list.
fn has_tag(profile: &Profile, id: i32, tag: &str) -> bool {
    (u32::try_from(id).ok())
        .and_then(|id| profile.players.get(&id))
        .is_some_and(|p| p.tags.iter().any(|t| t == tag))
}

/// How many a group takes: its max size, or [`GROUP_SIZE`] while that's not known.
fn cap(group: Option<&Group>) -> i32 {
    group.map_or(GROUP_SIZE, |g| {
        if g.max_size > 0 {
            g.max_size
        } else {
            GROUP_SIZE
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::PlayerInfo;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{
        GroupInitializationCommand, GroupMemberInitializationCommand,
        InvitationInitializationCommand, Message, ShipInitializationCommand,
    };

    fn world() -> World {
        with_hero(ShipInitializationCommand {
            userId: 7,
            ..Default::default()
        })
    }

    fn profile() -> Profile {
        let mut profile = Profile::default();
        for (id, name) in [(20, "Friend"), (30, "Other")] {
            profile.players.insert(
                id,
                PlayerInfo {
                    username: name.into(),
                    clan: String::new(),
                    tags: if id == 20 {
                        vec!["mates".into()]
                    } else {
                        Vec::new()
                    },
                },
            );
        }
        profile
    }

    fn tick(
        keeper: &mut GroupKeeper,
        world: &World,
        profile: &Profile,
        now: Ms,
    ) -> Vec<GroupOrder> {
        let mut orders = Orders::default();
        keeper.tick(world, profile, now, &mut orders);
        orders.group
    }

    #[test]
    fn blocks_accepts_from_the_tag_and_invites_it() {
        let mut world = world();
        let mut profile = profile();
        let mut keeper = GroupKeeper::default();
        assert!(tick(&mut keeper, &world, &profile, 0).is_empty());
        // Blocked as set: toggled, again only after 5 s.
        profile.group.block_invites = true;
        assert_eq!(
            tick(&mut keeper, &world, &profile, 0),
            [GroupOrder::ToggleBlock]
        );
        assert!(tick(&mut keeper, &world, &profile, 1000).is_empty());
        profile.group.block_invites = false;

        // Invites from an untagged player and a tagged one: the tagged one is accepted.
        profile.group.accept_invites = true;
        profile.group.accept_tag = Some("mates".into());
        for (from, name) in [(30, "Other"), (20, "Friend")] {
            world.apply(
                &Message::InvitationInitializationCommand(InvitationInitializationCommand {
                    inviterId: from,
                    inviterName: name.into(),
                    candidateId: 7,
                    ..Default::default()
                }),
                0,
            );
        }
        // Group forming paused by a module (Hades disbanding): none taken till it's over.
        keeper.pause(15_000);
        assert!(tick(&mut keeper, &world, &profile, 10_000).is_empty());
        keeper.pause(0);
        assert_eq!(
            tick(&mut keeper, &world, &profile, 10_000),
            [GroupOrder::Accept(20)]
        );

        // Solo with Auto invite: the tagged player, by name, once.
        world.invites.received.clear();
        profile.group.auto_invite = true;
        profile.group.invite_tag = Some("mates".into());
        assert_eq!(
            tick(&mut keeper, &world, &profile, 20_000),
            [GroupOrder::InviteName("Friend".into())]
        );
        assert!(tick(&mut keeper, &world, &profile, 21_000).is_empty());
    }

    #[test]
    fn leaves_once_the_tagged_member_is_gone() {
        let mut world = world();
        let mut profile = profile();
        profile.group.leave_if_tag_gone = true;
        profile.group.accept_tag = Some("mates".into());
        world.apply(
            &Message::GroupInitializationCommand(GroupInitializationCommand {
                leaderId: 30,
                maxSize: 8,
                members: vec![Some(Box::new(GroupMemberInitializationCommand {
                    id: 30,
                    name: "Other".into(),
                    ..Default::default()
                }))],
                ..Default::default()
            }),
            0,
        );
        let mut keeper = GroupKeeper::default();
        // A vote each tick, none waiting for the last: gone on the 20th, a third of a second on.
        let mut left = None;
        for at in 0..30 {
            if tick(&mut keeper, &world, &profile, at * 17) == [GroupOrder::Leave] {
                left = Some(at);
                break;
            }
        }
        assert_eq!(left, Some(19));
        // Then a second before anything else.
        assert!(tick(&mut keeper, &world, &profile, 19 * 17 + 999).is_empty());
    }

    #[test]
    fn keeps_the_group_over_a_reconnect_relogs_once_then_drops_it() {
        use orbiter_protocol::GroupMemberUpdateCommand;
        let group = |world: &mut World| {
            world.apply(
                &Message::GroupInitializationCommand(GroupInitializationCommand {
                    leaderId: 30,
                    maxSize: 8,
                    members: vec![Some(Box::new(GroupMemberInitializationCommand {
                        id: 30,
                        name: "Other".into(),
                        ..Default::default()
                    }))],
                    ..Default::default()
                }),
                0,
            );
        };
        let mut keeper = GroupKeeper::default();
        let keep = |keeper: &mut GroupKeeper, world: &mut World, now| {
            let mut orders = Orders::default();
            keeper.keep(world, now, &mut orders);
            orders.recover
        };
        let mut first = world();
        group(&mut first);
        assert_eq!(keep(&mut keeper, &mut first, 0), None);
        // A new connection: the group carried into its world until the server says.
        keeper.joined();
        let mut second = world();
        assert_eq!(keep(&mut keeper, &mut second, 1000), None);
        assert!(second.group_kept && second.group == first.group);
        // The server tells of a member: it's confirmed, no relog.
        second.apply(
            &Message::GroupMemberUpdateCommand(GroupMemberUpdateCommand {
                playerId: 30,
                updates: Vec::new(),
            }),
            2000,
        );
        assert_eq!(keep(&mut keeper, &mut second, 20_000), None);
        // Again, and the server says nothing: after 10 s a relog, and nothing after that
        // either, the group is dropped.
        keeper.joined();
        let mut third = world();
        assert_eq!(keep(&mut keeper, &mut third, 21_000), None);
        assert_eq!(keep(&mut keeper, &mut third, 30_999), None);
        assert_eq!(
            keep(&mut keeper, &mut third, 31_000),
            Some(Recovery::Reconnect)
        );
        assert_eq!(keep(&mut keeper, &mut third, 50_000), None);
        keeper.joined();
        let mut fourth = world();
        assert_eq!(keep(&mut keeper, &mut fourth, 51_000), None);
        assert!(fourth.group.is_some());
        assert_eq!(keep(&mut keeper, &mut fourth, 61_000), None);
        assert_eq!((fourth.group.as_ref(), fourth.group_kept), (None, false));
        // Nothing to carry into the next one.
        keeper.joined();
        let mut fifth = world();
        keep(&mut keeper, &mut fifth, 62_000);
        assert!(fifth.group.is_none());
    }

    #[test]
    fn the_group_manager_kicks_members_off_the_map_after_the_grace() {
        use crate::game::world::{Member, Portal};
        let mut world = world();
        world.map_id = Some(2);
        world.portals.insert(
            1,
            Portal {
                x: 0,
                y: 0,
                design: 1,
            },
        );
        let member = |map| Member {
            name: format!("m{map}"),
            map,
            logged_out: false,
            active: true,
            ..Member::default()
        };
        world.group = Some(crate::game::world::Group {
            leader: 7,
            max_size: 8,
            open: false,
            members: [(7, member(2)), (20, member(2)), (30, member(4))]
                .into_iter()
                .collect(),
        });
        let mut profile = profile();
        profile.behaviours.group_manager.enabled = true;
        profile.behaviours.group_manager.leader_tag = Some("boss".into());
        let mut keeper = GroupKeeper::default();
        let mut manage = |world: &World, profile: &Profile, now| {
            let mut orders = Orders::default();
            keeper.manage(world, profile, now, &mut orders);
            orders.group
        };
        // 30 is on map 4: flagged, then kicked once the 30 s are up; 20 is with us.
        assert!(manage(&world, &profile, 0).is_empty());
        assert!(manage(&world, &profile, 29_000).is_empty());
        assert_eq!(manage(&world, &profile, 31_000), vec![GroupOrder::Kick(30)]);
        // A member with the leader tag is made the leader.
        profile
            .players
            .get_mut(&20)
            .unwrap()
            .tags
            .push("boss".into());
        assert_eq!(manage(&world, &profile, 34_000), vec![GroupOrder::Lead(20)]);
        // A board mate without the leader tag isn't made the leader.
        profile.players.get_mut(&20).unwrap().tags.clear();
        world.board = Board::new(vec![
            entry(7, BoardGate::Hades, 7),
            entry(20, BoardGate::Hades, 7),
        ]);
        assert!(manage(&world, &profile, 37_000).is_empty());
    }

    /// A member seen on our map stays there until the panel moves it, not until it says
    /// anything else.
    #[test]
    fn a_sighting_holds_until_the_panel_moves_the_member() {
        use crate::game::world::{Member, Portal};
        use orbiter_protocol::{GroupMemberUpdateCommand, ShipCreateCommand};
        let mut world = world();
        world.map_id = Some(2);
        world.portals.insert(
            1,
            Portal {
                x: 0,
                y: 0,
                design: 1,
            },
        );
        let member = |map| Member {
            map,
            active: true,
            ..Member::default()
        };
        world.group = Some(crate::game::world::Group {
            leader: 7,
            max_size: 8,
            open: false,
            members: [(7, member(2)), (30, member(4))].into_iter().collect(),
        });
        let mut profile = profile();
        profile.behaviours.group_manager.enabled = true;
        let mut keeper = GroupKeeper::default();
        let mut manage = |world: &World, now| {
            let mut orders = Orders::default();
            keeper.manage(world, &profile, now, &mut orders);
            orders.group
        };
        // Seen here, then out of sight; the panel still has it on map 4.
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 30,
                ..Default::default()
            },
        );
        assert!(manage(&world, 1000).is_empty());
        world.ships.remove(&30);
        // Its hull changes, its place doesn't: still taken as here.
        world.apply(
            &Message::GroupMemberUpdateCommand(GroupMemberUpdateCommand {
                playerId: 30,
                updates: Vec::new(),
            }),
            2000,
        );
        for at in [3000, 20_000, 30_000] {
            assert!(manage(&world, at).is_empty(), "{at}");
        }
        // The sighting lapsed: off the map, kicked once the 30 s are up.
        for at in [32_000, 34_000] {
            assert!(manage(&world, at).is_empty(), "{at}");
        }
        assert_eq!(manage(&world, 62_000), [GroupOrder::Kick(30)]);
    }

    fn entry(user_id: i32, gate: BoardGate, group_leader: i32) -> BoardEntry {
        BoardEntry {
            account: format!("a{user_id}"),
            user_id,
            gate,
            stage: 0,
            map: 1,
            group_leader,
            leader: false,
        }
    }

    /// Account `account` (user id `user_id`, hero `hero{user_id}`) on `server`'s map 200,
    /// running or not, with its seat (none: no group gate).
    fn seated(
        hub: &mut crate::game::hub::Hub,
        (account, server, user_id): (&str, &str, i32),
        seat: Option<GateSeat>,
        running: bool,
    ) -> View {
        let mut notes = crate::game::hub::Notes::default();
        match seat {
            Some(seat) => notes.post(seat),
            None => notes.withdraw::<GateSeat>(),
        }
        let name = format!("hero{user_id}");
        let who = crate::game::hub::Who {
            account,
            server: Some(server),
            user_id,
            name: &name,
            map: Some(200),
            running,
        };
        hub.exchange(&who, notes, crate::game::hub::Stamp(0))
    }

    /// The board is the account's game server's seats, its own too.
    #[test]
    fn the_board_is_built_from_the_fleets_view() {
        let seat = |stage| GateSeat {
            gate: BoardGate::Hades,
            stage,
            group_leader: Some(9),
        };
        let mut hub = crate::game::hub::Hub::default();
        seated(&mut hub, ("a", "de2", 9), Some(seat(2)), true);
        seated(&mut hub, ("b", "de2", 5), None, true);
        seated(&mut hub, ("c", "int1", 6), Some(seat(2)), true);
        let view = seated(&mut hub, ("d", "de2", 7), Some(seat(2)), true);
        let board = Board::of(&view);
        let ids: Vec<_> = board.0.iter().map(|e| (e.user_id, e.leader)).collect();
        assert_eq!(ids, [(7, false), (9, true)]);
        let mine = board.mine(9).unwrap();
        assert_eq!(
            (mine.account.as_str(), mine.stage, mine.map),
            ("hero9", 2, 200)
        );
        assert_eq!(mine.group_leader, 9);
    }

    /// A paused (or logging-out) account with a gate's module isn't on the board, so it never
    /// leads it, though its id is the lowest.
    #[test]
    fn a_paused_account_is_off_the_board() {
        let seat = GateSeat {
            gate: BoardGate::Hades,
            stage: 0,
            group_leader: None,
        };
        let mut hub = crate::game::hub::Hub::default();
        seated(&mut hub, ("paused", "de2", 1), Some(seat.clone()), true);
        seated(&mut hub, ("paused", "de2", 1), Some(seat.clone()), false);
        let view = seated(&mut hub, ("running", "de2", 7), Some(seat), true);
        let board = Board::of(&view);
        let ids: Vec<_> = board.0.iter().map(|e| (e.user_id, e.leader)).collect();
        assert_eq!(ids, [(7, true)]);
    }

    #[test]
    fn the_board_leads_by_group_then_lowest_id() {
        use BoardGate::{Hades, Low};
        // Nobody grouped: the lowest id leads each gate.
        let board = Board::new(vec![
            entry(9, Hades, 0),
            entry(7, Hades, 0),
            entry(8, Low, 0),
        ]);
        let leaders: Vec<_> = board
            .0
            .iter()
            .filter(|e| e.leader)
            .map(|e| e.user_id)
            .collect();
        assert_eq!(leaders, [7, 8]);
        assert_eq!(board.leader(9).map(|e| e.user_id), Some(7));
        assert_eq!(board.mates(9).map(|e| e.user_id).collect::<Vec<_>>(), [7]);
        // One leading a group leads; one in another's group doesn't.
        let board = Board::new(vec![
            entry(7, Hades, 3),
            entry(9, Hades, 9),
            entry(8, Hades, 0),
        ]);
        assert_eq!(board.leader(7).map(|e| e.user_id), Some(9));
        assert_eq!(board.leader(5), None);
    }

    #[test]
    fn the_run_waits_for_the_board_on_its_stage() {
        let mut world = world();
        world.map_id = Some(1);
        let mut hold = BoardHold::default();
        assert_eq!(hold.wait(&world, 0), None);
        let mut other_stage = entry(30, BoardGate::Hades, 0);
        other_stage.stage = 2;
        world.board = Board::new(vec![
            entry(7, BoardGate::Hades, 7),
            entry(20, BoardGate::Hades, 0),
            other_stage,
        ]);
        assert_eq!(
            hold.wait(&world, 1000).as_deref(),
            Some("Waiting for board (1/2 ready)")
        );
        // At most a minute.
        assert!(hold.wait(&world, 60_000).is_some());
        assert_eq!(hold.wait(&world, 61_000), None);
        // In the group on the map: ready.
        world.board = Board::new(vec![
            entry(7, BoardGate::Hades, 7),
            entry(20, BoardGate::Hades, 7),
        ]);
        assert_eq!(hold.wait(&world, 62_000), None);
    }

    #[test]
    fn the_board_leader_invites_into_a_group_of_unknown_size() {
        let mut world = world();
        world.group = Some(Group {
            leader: 7,
            max_size: 0,
            open: false,
            members: [(7, crate::game::world::Member::default())]
                .into_iter()
                .collect(),
        });
        world.board = Board::new(vec![
            entry(7, BoardGate::Hades, 0),
            entry(40, BoardGate::Hades, 0),
        ]);
        let mut keeper = GroupKeeper::default();
        assert_eq!(
            tick(&mut keeper, &world, &Profile::default(), 0),
            [GroupOrder::InviteId(40)]
        );
    }

    #[test]
    fn the_fleets_group_leader_invites_its_members_and_they_take_it() {
        let mut world = world();
        let profile = Profile::default();
        let mut keeper = GroupKeeper::default();
        world.pact = Some(PactRole {
            leader: 7,
            members: vec![40, 41],
        });
        // Leading: each member invited by id, one at a time, once.
        assert_eq!(
            tick(&mut keeper, &world, &profile, 0),
            [GroupOrder::InviteId(40)]
        );
        assert_eq!(
            tick(&mut keeper, &world, &profile, 1000),
            [GroupOrder::InviteId(41)]
        );
        assert!(tick(&mut keeper, &world, &profile, 2000).is_empty());
        // Both in: nothing to do. One kicked by the server (a reconnect): invited again once its
        // invite lapsed.
        let member = || crate::game::world::Member::default();
        world.group = Some(Group {
            leader: 7,
            max_size: 8,
            open: false,
            members: [(7, member()), (40, member())].into_iter().collect(),
        });
        assert!(tick(&mut keeper, &world, &profile, 30_000).is_empty());
        assert_eq!(
            tick(&mut keeper, &world, &profile, 61_000),
            [GroupOrder::InviteId(41)]
        );
        // As a member: the leader's invite taken, an untagged stranger's not.
        let mut world = self::world();
        world.pact = Some(PactRole {
            leader: 5,
            members: vec![7],
        });
        for (from, name) in [(30, "Other"), (5, "Lead")] {
            world.apply(
                &Message::InvitationInitializationCommand(InvitationInitializationCommand {
                    inviterId: from,
                    inviterName: name.into(),
                    candidateId: 7,
                    ..Default::default()
                }),
                0,
            );
        }
        assert_eq!(
            tick(&mut GroupKeeper::default(), &world, &profile, 1000),
            [GroupOrder::Accept(5)]
        );
    }

    #[test]
    fn the_group_manager_kicks_none_of_the_fleets_group() {
        use crate::game::world::{Member, Portal};
        let mut world = world();
        world.map_id = Some(2);
        world.portals.insert(
            1,
            Portal {
                x: 0,
                y: 0,
                design: 1,
            },
        );
        let member = |map| Member {
            map,
            active: true,
            ..Member::default()
        };
        world.group = Some(Group {
            leader: 7,
            max_size: 8,
            open: false,
            members: [(7, member(2)), (30, member(4))].into_iter().collect(),
        });
        world.pact = Some(PactRole {
            leader: 7,
            members: vec![30],
        });
        let mut profile = profile();
        profile.behaviours.group_manager.enabled = true;
        profile.behaviours.group_manager.kick_no_invited = true;
        profile.group.invite_tag = Some("mates".into());
        let mut keeper = GroupKeeper::default();
        for at in [0, 31_000, 62_000] {
            let mut orders = Orders::default();
            keeper.manage(&world, &profile, at, &mut orders);
            assert!(orders.group.is_empty(), "{at}");
        }
    }

    #[test]
    fn the_board_leader_invites_by_id_and_its_invite_is_taken() {
        let mut world = world();
        let profile = Profile::default();
        let mut keeper = GroupKeeper::default();
        world.board = Board::new(vec![
            entry(7, BoardGate::Hades, 0),
            entry(40, BoardGate::Hades, 0),
        ]);
        // No tag needed: the mate is invited by id, once.
        assert_eq!(
            tick(&mut keeper, &world, &profile, 0),
            [GroupOrder::InviteId(40)]
        );
        assert!(tick(&mut keeper, &world, &profile, 2000).is_empty());
        // As the mate: the leader's invite is taken, without Accept invites on.
        world.board = Board::new(vec![
            entry(7, BoardGate::Hades, 0),
            entry(5, BoardGate::Hades, 0),
        ]);
        world.apply(
            &Message::InvitationInitializationCommand(InvitationInitializationCommand {
                inviterId: 5,
                inviterName: "Lead".into(),
                candidateId: 7,
                ..Default::default()
            }),
            3000,
        );
        assert_eq!(
            tick(&mut keeper, &world, &profile, 4000),
            [GroupOrder::Accept(5)]
        );
    }
}
