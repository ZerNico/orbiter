//! The requests sent as they are: what a module or behaviour pushes to [`Orders::requests`]
//! (through [`Orders::request`]), and the small messages several orders are made of.
//!
//! [`Orders::requests`]: super::bot::Orders::requests
//! [`Orders::request`]: super::bot::Orders::request

use orbiter_protocol::{
    ApotheosisProgressRequest, ApplyClanRequest, CaptchaCollectRequest, ClanSearchNameTagRequest,
    DiminishingQuestAcceptQuestRequest, EternalBlacklightChooseOptionRequest,
    MapAssetActivationRequest, Message, MiniClientRewardClaimRequest, PublicWorldBossRequest,
    QuestAcceptRequest, QuestCancelRequest, QuestInfoRequest, QuestListRequest,
    QuestPrivilegeRequest, SkylabActionRequest, SlotBarConfigSetRequest, SpaceSearchRequest,
    SpaceSearchRequestAction, StrikeAndExitInfoRequest, UIButtonTriggerRequest,
};

/// A map asset used: a station, a quest giver, a refinery.
pub fn asset(id: i32) -> Message {
    Message::MapAssetActivationRequest(MapAssetActivationRequest { mapAssetId: id })
}

/// A button of the client's menu pressed (`UIButtonTriggerRequest`).
pub fn button(item: impl Into<String>) -> Message {
    Message::UIButtonTriggerRequest(UIButtonTriggerRequest {
        itemId: item.into(),
    })
}

/// The bonus calendar's reward claimed.
pub fn claim_calendar() -> Message {
    Message::MiniClientRewardClaimRequest(MiniClientRewardClaimRequest {})
}

/// A quest taken, then the list again: the free slots and the quest's status.
pub fn accept_quest(id: i32) -> [Message; 2] {
    [
        Message::QuestAcceptRequest(QuestAcceptRequest { questId: id }),
        Message::QuestListRequest(QuestListRequest {}),
    ]
}

/// The urgent quest taken.
pub fn accept_urgent(id: i32) -> Message {
    Message::DiminishingQuestAcceptQuestRequest(DiminishingQuestAcceptQuestRequest {
        questId: id,
        acceptabilityStatus: Some(Box::default()),
    })
}

/// What a quest asks for.
/// The quest list asked for (at a giver: its offers too).
pub fn quest_list() -> Message {
    Message::QuestListRequest(QuestListRequest {})
}

pub fn quest_info(id: i32) -> Message {
    Message::QuestInfoRequest(QuestInfoRequest { questId: id })
}

/// A quest selected in the HUD (the one the client tracks).
pub fn track_quest(id: i32) -> Message {
    Message::QuestPrivilegeRequest(QuestPrivilegeRequest { questId: id })
}

/// An item (`menuItemId`) put on a slot bar: to slot 4 of the bar, from slot 10 of
/// none.
pub fn slot_bar(bar: String, item: String) -> Message {
    Message::SlotBarConfigSetRequest(SlotBarConfigSetRequest {
        menuItemId: item,
        slotIdTo: 4,
        slotBarIdTo: bar,
        slotIdFrom: 10,
        slotBarIdFrom: String::new(),
    })
}

/// The clans looked up by name or tag.
pub fn search_clan(lookup: String) -> Message {
    Message::ClanSearchNameTagRequest(ClanSearchNameTagRequest { lookup })
}

/// An application to a clan.
pub fn apply_clan(clan_id: i32) -> Message {
    Message::ApplyClanRequest(ApplyClanRequest {
        message: String::new(),
        clanId: clan_id,
    })
}

/// The world boss's info.
pub fn boss_info() -> Message {
    Message::PublicWorldBossRequest(PublicWorldBossRequest { action: 0 })
}

/// An Eternal Blacklight booster option picked (1 to 3).
pub fn ebg_option(option: i32) -> Message {
    Message::EternalBlacklightChooseOptionRequest(EternalBlacklightChooseOptionRequest {
        choosenOption: option,
    })
}

/// The Galaxy Trek's daily missions: the window's button first, as the client does.
pub fn trek_missions() -> [Message; 2] {
    [
        button("space_search"),
        Message::SpaceSearchRequest(SpaceSearchRequest {
            count: 0,
            action: SpaceSearchRequestAction::ssMissionList,
            id: 0,
        }),
    ]
}

/// The Vortex of Greed's info.
pub fn vog_info() -> Message {
    Message::StrikeAndExitInfoRequest(StrikeAndExitInfoRequest {})
}

/// The Kristallon Apotheosis's progress.
pub fn apotheosis_info() -> Message {
    Message::ApotheosisProgressRequest(ApotheosisProgressRequest {})
}

/// A captcha box collected (its index).
pub fn captcha(index: i32) -> Message {
    Message::CaptchaCollectRequest(CaptchaCollectRequest { index })
}

/// A Skylab action (`SkylabActionRequest`): a refresh all empty, a module's upgrade, set active
/// or inactive (no ore), or a transport of Promerium and Seprom (no module).
pub fn skylab(construction: &str, subaction: &str, promerium: i32, seprom: i32) -> Message {
    Message::SkylabActionRequest(SkylabActionRequest {
        construction: construction.into(),
        subaction: subaction.into(),
        countPromerium: promerium,
        countSeprom: seprom,
        ..SkylabActionRequest::default()
    })
}

/// A quest given up (`QuestCancelRequest`): its slot free again.
pub fn cancel_quest(id: i32) -> Message {
    Message::QuestCancelRequest(QuestCancelRequest { questId: id })
}
