//! Calls that act in the game for an account: its map, In-Game Windows, group, quests and
//! events.

use std::sync::Arc;

use super::{Fleet, NOT_IN_GAME, REPAIR_BOT, State, Status, saved_dosid, unix_ms};
use crate::api::{
    ApiError, ClientAction, EquipmentAction, GameWindow, GroupAction, HangarAction, MapAction,
    Reply, VoucherAction, WindowAction,
};
use crate::game;

impl Fleet {
    /// The hangar switch asked for by hand.
    pub(super) fn switch_hangar(
        self: &Arc<Self>,
        state: &mut State,
        id: String,
        hangar: i32,
    ) -> Result<Reply, ApiError> {
        state.find(&id)?;
        self.hangar_switch(state, &id, i64::from(hangar), false)?;
        Ok(Reply::SwitchHangar {})
    }

    pub(super) fn group(
        &self,
        state: &mut State,
        id: String,
        action: GroupAction,
    ) -> Result<Reply, ApiError> {
        use game::behaviours::group::GroupOrder;
        state.find(&id)?;
        let connection = state.connection(&id)?;
        let order = match action.clone() {
            GroupAction::Leave => GroupOrder::Leave,
            GroupAction::Kick { member } => GroupOrder::Kick(member),
            GroupAction::Lead { member } => GroupOrder::Lead(member),
            GroupAction::Invite { name } => GroupOrder::InviteName(name),
            GroupAction::InviteId { player } => GroupOrder::InviteId(player),
            GroupAction::Accept { inviter } => GroupOrder::Accept(inviter),
            GroupAction::Decline { inviter } => GroupOrder::Decline(inviter),
        };
        connection
            .events
            .send_all([game::bot::group_message(order)]);
        self.pact_follows(state, &id, &action)?;
        Ok(Reply::Group {})
    }

    pub(super) fn refresh_clan(&self, state: &mut State, id: String) -> Result<Reply, ApiError> {
        state.find(&id)?;
        let connection = state.connection(&id)?;
        let request = orbiter_protocol::LoginInitClanRequest {};
        (connection.events).send_all([orbiter_protocol::Message::LoginInitClanRequest(request)]);
        Ok(Reply::RefreshClan {})
    }

    pub(super) fn visit_quest_giver(
        &self,
        state: &mut State,
        id: String,
    ) -> Result<Reply, ApiError> {
        state.find(&id)?;
        if !state.live.get(&id).is_some_and(|l| l.running) {
            return Err(ApiError::new("Start the bot to fly to the quest giver"));
        }
        let connection = state.connection(&id)?;
        connection.events.world().giver_asks += 1;
        Ok(Reply::VisitQuestGiver {})
    }

    pub(super) fn accept_quest(
        &self,
        state: &mut State,
        id: String,
        quest: i32,
        urgent: bool,
    ) -> Result<Reply, ApiError> {
        use orbiter_protocol::{
            DiminishingQuestAcceptQuestRequest, Message, QuestAcceptRequest, QuestListRequest,
        };
        state.find(&id)?;
        let connection = state.connection(&id)?;
        tracing::info!(account = %id, "taking quest {quest}");
        connection.events.send_all(if urgent {
            vec![Message::DiminishingQuestAcceptQuestRequest(
                DiminishingQuestAcceptQuestRequest {
                    questId: quest,
                    acceptabilityStatus: Some(Box::default()),
                },
            )]
        } else {
            vec![
                Message::QuestAcceptRequest(QuestAcceptRequest { questId: quest }),
                Message::QuestListRequest(QuestListRequest {}),
            ]
        });
        Ok(Reply::AcceptQuest {})
    }

    pub(super) fn cancel_quest(
        &self,
        state: &mut State,
        id: String,
        quest: i32,
    ) -> Result<Reply, ApiError> {
        use orbiter_protocol::{Message, QuestListRequest};
        state.find(&id)?;
        let connection = state.connection(&id)?;
        tracing::info!(account = %id, "giving up quest {quest}");
        connection.events.send_all(vec![
            crate::game::requests::cancel_quest(quest),
            Message::QuestListRequest(QuestListRequest {}),
        ]);
        Ok(Reply::CancelQuest {})
    }

    pub(super) fn game_window(
        &self,
        state: &mut State,
        id: String,
        window: GameWindow,
    ) -> Result<Reply, ApiError> {
        state.find(&id)?;
        let status = state.status_of(&id);
        let live = state.live.get(&id);
        let context = game::windows::Context {
            connection: match status {
                Status::Offline => "DISCONNECTED",
                Status::Connecting => "CONNECTING",
                Status::Online => "CONNECTED",
                Status::LoggingOut => "LOGGING OUT",
            },
            logging_out: status == Status::LoggingOut,
            running: live.is_some_and(|l| l.running),
            auto_loadout: (state.find(&id).ok())
                .is_some_and(|a| state.flown(a).1.behaviours.auto_loadout.enabled),
        };
        let game = live.and_then(|l| l.game.as_ref());
        let view = match live.and_then(|l| l.connection.as_ref()) {
            Some(c) => {
                let now = c.events.now();
                let mut world = c.events.world();
                // The page reads its data itself, on a map.
                if world.hero.is_some()
                    && world.map_id.is_some()
                    && !context.logging_out
                    && let Some(orders) = game::windows::load(window, &mut world, now)
                {
                    let profile = (state.find(&id).ok())
                        .map(|a| state.flown(a).1)
                        .unwrap_or_default();
                    (c.events).send_all(game::bot::send(orders, &mut world, &profile, now));
                }
                game::windows::view(window, &world, game, &context, now)
            }
            None => game::windows::view(window, &game::world::World::default(), None, &context, 0),
        };
        Ok(Reply::GameWindow {
            view: Box::new(view),
        })
    }

    pub(super) fn window_action(
        self: &Arc<Self>,
        state: &mut State,
        id: String,
        action: WindowAction,
    ) -> Result<Reply, ApiError> {
        let account = state.find(&id)?;
        let (_, profile) = state.flown(account);
        if action != ClientAction::CancelLogout.into() {
            state.not_logging_out(&id)?;
        }
        if let WindowAction::Vouchers(VoucherAction::VoucherRedeem { code }) = &action {
            let code = code.trim();
            if code.is_empty() {
                return Err(ApiError::new("Type a voucher code"));
            }
            if state.status_of(&id) != Status::Online {
                return Err(ApiError::new(NOT_IN_GAME));
            }
            let dosid = saved_dosid(account)
                .ok_or_else(|| ApiError::new("No website session for this account"))?;
            self.redeem_voucher(&id, dosid, code.to_owned());
            return Ok(Reply::WindowAction {});
        }
        let connection = state.connection(&id)?;
        let events = &connection.events;
        let now = events.now();
        let mut world = events.world();
        on_map(&world)?;
        if let WindowAction::Hangar(HangarAction::HangarDockSwitch { .. }) = action
            && world.dock_switch.is_none()
            && !world.equip_ready
            && !state.live.get(&id).is_some_and(|l| l.running)
        {
            return Err(ApiError::new("Start the bot to fly to the dock"));
        }
        tracing::info!(account = %id, "in-game window: {action:?}");
        let docking = action == EquipmentAction::EquipmentDock.into();
        let orders = game::windows::act_at(action, &mut world, now).map_err(ApiError::new)?;
        let sent = game::bot::send(orders, &mut world, &profile, now);
        drop(world);
        events.send_all(sent);
        events.touch();
        // Stopped, the bot ticks for the stay at the dock alone.
        if docking && state.status_of(&id) == Status::Online {
            self.spawn_bot(state.live_mut(&id), &id);
        }
        Ok(Reply::WindowAction {})
    }

    pub(super) fn move_hero(
        self: &Arc<Self>,
        state: &mut State,
        id: String,
        x: i32,
        y: i32,
    ) -> Result<Reply, ApiError> {
        let (_, profile) = state.flown(state.find(&id)?);
        // Moving would break the logout off.
        state.not_logging_out(&id)?;
        let connection = state.connection(&id)?;
        let events = &connection.events;
        let now = events.now();
        let mut world = events.world();
        // A click flies there
        // around what the bot avoids, with the bot running too (any move the bot asks
        // for later replaces it), and drops a jump asked for from the map's menu that
        // hasn't happened yet.
        on_map(&world)?;
        let to = (x.max(0), y.max(0));
        if !game::pathfinder::reachable(&world, &profile, to, now) {
            return Err(ApiError::new("No way there"));
        }
        world.by_hand = Some(game::manual::ByHand::Move(to));
        world.route = None;
        let orders = game::bot::Orders {
            move_to: Some(to),
            ..Default::default()
        };
        let sent = game::bot::send(orders, &mut world, &profile, now);
        let view = world.view(now);
        drop(world);
        events.send_all(sent);
        // Stopped, the bot ticks for the flight alone.
        if state.status_of(&id) == Status::Online {
            self.spawn_bot(state.live_mut(&id), &id);
        }
        // The UI sees the new flight now, not at the next push.
        state.live_mut(&id).game = view;
        self.upserted(state, &id);
        Ok(Reply::MoveHero {})
    }

    pub(super) fn map_action(
        self: &Arc<Self>,
        state: &mut State,
        id: String,
        action: MapAction,
    ) -> Result<Reply, ApiError> {
        use orbiter_protocol::{
            AttackAbortLaserRequest, MenuActionRequest, MenuActionRequestActionType, Message,
            SourceType,
        };
        state.find(&id)?;
        state.not_logging_out(&id)?;
        let connection = state.connection(&id)?;
        let events = Arc::clone(&connection.events);
        let now = events.now();
        let mut world = events.world();
        on_map(&world)?;
        match action {
            MapAction::Repair => {
                let item = world
                    .menu
                    .get(REPAIR_BOT)
                    .ok_or_else(|| ApiError::new("No repair bot on the item bar"))?;
                let action_type = if item.one_shot {
                    MenuActionRequestActionType::ACTIVATE
                } else {
                    MenuActionRequestActionType::SELECT
                };
                drop(world);
                events.send_all([Message::MenuActionRequest(MenuActionRequest {
                    menuItemId: REPAIR_BOT.into(),
                    actionType: action_type,
                    sourceType: SourceType::ITEM_BAR,
                })]);
            }
            MapAction::StopAttack => {
                drop(world);
                events.send_all([Message::AttackAbortLaserRequest(AttackAbortLaserRequest {})]);
            }
            MapAction::Jump { portal } => {
                if now < game::manual::JUMP_AFTER_LOGIN {
                    return Err(ApiError::new("Jump blocked just after the login"));
                }
                if !world.portals.contains_key(&portal) {
                    return Err(ApiError::new("That gate isn't there any more"));
                }
                world.by_hand = Some(game::manual::ByHand::Jump(portal));
                drop(world);
                tracing::info!(account = %id, "jumping through gate {portal} by hand");
                // Stopped, the bot ticks for the jump alone.
                if state.status_of(&id) == Status::Online {
                    self.spawn_bot(state.live_mut(&id), &id);
                }
            }
        }
        Ok(Reply::MapAction {})
    }

    pub(super) fn event_action(
        &self,
        state: &mut State,
        id: String,
        event: String,
        action: String,
    ) -> Result<Reply, ApiError> {
        state.find(&id)?;
        let connection = state.connection(&id)?;
        let messages = game::events::action_messages(&connection.events.world(), &event, &action)
            .map_err(ApiError::new)?;
        connection.events.send_all(messages);
        Ok(Reply::EventAction {})
    }

    pub(super) fn event_pages(&self, state: &mut State, id: String) -> Result<Reply, ApiError> {
        state.find(&id)?;
        let Some(live) = state.live.get(&id) else {
            return Ok(Reply::EventPages { pages: vec![] });
        };
        let rewards: Vec<_> = (live
            .stats
            .lock()
            .unwrap()
            .event_rewards
            .iter()
            .rev()
            .cloned())
        .collect();
        let titles = &state.quest_text.data.titles;
        let pages = live.connection.as_ref().map_or_else(Vec::new, |c| {
            let unix = unix_ms();
            game::events::pages(&c.events.world(), &rewards, titles, c.events.now(), unix)
        });
        Ok(Reply::EventPages { pages })
    }
}

/// The hero is on a map: a hand action has something to act on.
fn on_map(world: &game::world::World) -> Result<(), ApiError> {
    (world.hero.as_ref())
        .map(|_| ())
        .ok_or_else(|| ApiError::new("The ship isn't there yet"))
}
