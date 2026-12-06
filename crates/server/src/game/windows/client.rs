//! The client's own windows: the window list and frames, Logout and the chat.

use orbiter_protocol::Message;

use super::parts::{loading, plain, table, w};
use super::{Context, Seen, panel_of};
use crate::api::Look;
use crate::api::{
    Act, ActStyle, Cell, ClientAction, Item, Kpi, Layout, Run, Section, Tab, Tone, WindowPage,
};
use crate::game::bot::Orders;
use crate::game::world::{Ms, World};

/// The chat, shown in the account's side panel: Reconnect, a tab per
/// room and one of whispers, and the line to send to the picked room.
pub(super) fn chat(p: &mut WindowPage, world: &World) {
    use crate::game::chat::{Link, WHISPERS};
    let c = &world.chat;
    let time = |at: i64| {
        chrono::DateTime::from_timestamp_millis(at).map_or(String::new(), |t| {
            t.with_timezone(&chrono::Local)
                .format("%H:%M:%S")
                .to_string()
        })
    };
    p.actions = vec![plain("Reconnect", ClientAction::ChatReconnect)];
    p.notice = c.banned.clone();
    let mut items = Vec::new();
    for room in &c.rooms {
        for (i, line) in room.lines.iter().enumerate() {
            let sender = match &line.clan_tag {
                Some(tag) if !tag.is_empty() => format!("[{tag}] {}", line.sender),
                _ => line.sender.clone(),
            };
            let tone = if line.is_system() {
                Tone::Mute
            } else if line.is_mod() {
                Tone::Warn
            } else if line.sender == c.username {
                Tone::Run
            } else {
                Tone::None
            };
            items.push(
                Item::new(format!("{}{i}", room.path), "")
                    .group(room.path.as_str())
                    .tone(tone)
                    .cells(vec![
                        Cell::text(time(line.at)).mono(),
                        Cell::text(sender).tone(tone),
                        Cell::text(line.text.as_str()),
                    ]),
            );
        }
    }
    for (i, w) in c.whispers.iter().enumerate() {
        let who = if w.outgoing {
            format!("[→ {}]", w.user)
        } else {
            format!("[← {}]", w.user)
        };
        let tone = if w.outgoing { Tone::Run } else { Tone::None };
        items.push(
            Item::new(format!("{WHISPERS}{i}"), "")
                .group(WHISPERS)
                .tone(tone)
                .cells(vec![
                    Cell::text(time(w.at)).mono(),
                    Cell::text(who).tone(tone),
                    Cell::text(w.text.as_str()),
                ]),
        );
    }
    let mut tabs: Vec<Tab> = (c.rooms.iter())
        .map(|r| Tab {
            id: r.path.clone(),
            label: r.label(),
            on: c.active.as_deref() == Some(r.path.as_str()),
            act: None,
            switch: false,
        })
        .collect();
    tabs.push(Tab {
        id: WHISPERS.into(),
        label: "Whispers".into(),
        on: c.active.is_none(),
        act: None,
        switch: false,
    });
    let send = Act::new(
        "Send",
        w(ClientAction::ChatSend {
            room: String::new(),
            text: String::new(),
        }),
        ActStyle::Primary,
    )
    .off((!c.connected).then_some("Chat is disconnected - use Retry to send messages"));
    let retry = (!c.connected).then(|| {
        let display = world.seen.settings.display.displayChat;
        if c.link == Link::Down {
            plain("Retry", ClientAction::ChatReconnect)
                .off((!display).then_some("Display chat is off in User Settings"))
        } else {
            plain("Retrying…", ClientAction::ChatReconnect).off(Some("Retrying…"))
        }
    });
    let mut section = Section::new(
        "",
        Layout::Chat {
            send: Box::new(send),
            retry: retry.map(Box::new),
        },
        items,
        "",
    );
    section.tabs = tabs;
    p.sections = vec![section];
}

// The parts a page is built of: buttons, key numbers, sections, items.

pub(super) fn logout(page: &mut WindowPage, world: &World, context: &Context) {
    let premium = world.hero.as_ref().is_some_and(|h| h.premium);
    let mut it = Item::new(
        "logout",
        if context.logging_out {
            "Logging out"
        } else {
            "Idle"
        },
    )
    .sub(format!(
        "{} · {} s countdown",
        context.connection.to_lowercase(),
        if premium { 5 } else { 20 }
    ));
    if context.logging_out {
        it = it.tone(Tone::Warn).act(Act::new(
            "Cancel logout",
            w(ClientAction::CancelLogout),
            ActStyle::Plain,
        ));
    } else {
        it = it.act(
            Act::new("Log out", Run::LogOut, ActStyle::Primary)
                .off((context.connection != "CONNECTED").then_some("Not in the game")),
        );
    }
    page.sections
        .push(Section::new("", Layout::Hero, vec![it], ""));
    page.foot = Some(format!("Broken off {}× this session", world.logout_broken));
}

/// A feature bar's name, by its type.
fn bar_name(kind: i16) -> String {
    match kind {
        0 => "Unassigned".into(),
        1 => "Top toolbar".into(),
        2 => "Shortcuts".into(),
        3 => "New features".into(),
        other => format!("Bar {other}"),
    }
}

/// The Windows page: every feature bar item and window frame the server
/// reported, with the bars it's on, whether its button shows, and its frame on the stage.
pub(super) fn windows(page: &mut WindowPage, world: &World) {
    let seen = &world.seen;
    let mut ids: Vec<&str> = Vec::new();
    for bar in seen.bars.values() {
        for (id, _) in &bar.items {
            if !ids.contains(&id.as_str()) {
                ids.push(id);
            }
        }
    }
    for id in seen.frames.keys() {
        if !ids.contains(&id.as_str()) {
            ids.push(id);
        }
    }
    if ids.is_empty() {
        page.state = loading("Waiting for the game's windows…", 4, Look::Table);
        return;
    }
    let mut shown = 0;
    let mut open_n = 0;
    let rows: Vec<Item> = (ids.iter())
        .map(|id| {
            let on: Vec<(i16, bool)> = (seen.bars.iter())
                .filter_map(|(kind, bar)| {
                    let (_, visible) = bar.items.iter().find(|(i, _)| i == id)?;
                    Some((*kind, *visible))
                })
                .collect();
            let button = on.iter().any(|(_, v)| *v);
            let frame = seen.frames.get(*id);
            let open = seen.is_open(id);
            shown += usize::from(button);
            open_n += usize::from(open);
            let mut it = Item::new(id, *id)
                .tone(if open { Tone::Ok } else { Tone::None })
                .cells(vec![
                    Cell::text(*id),
                    Cell::text(if on.is_empty() {
                        "–".into()
                    } else {
                        on.iter()
                            .map(|(k, _)| bar_name(*k))
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .tone(Tone::Mute),
                    if button {
                        Cell::text("Shown").chip()
                    } else {
                        Cell::text("Hidden").chip().tone(Tone::Mute)
                    },
                    if open {
                        Cell::text("Open").chip().tone(Tone::Ok)
                    } else {
                        Cell::text("–").tone(Tone::Mute)
                    },
                    Cell::text(frame.map_or("–".into(), |f| {
                        format!("{},{}  {} × {}", f.x, f.y, f.width, f.height)
                    }))
                    .tone(Tone::Mute),
                ]);
            it.frame = frame.map(|f| [f.x, f.y, f.width, f.height]);
            if let Some(f) = frame.filter(|f| !f.title.is_empty()) {
                it.subtitle = Some(f.title.clone());
            }
            if open {
                it.act(plain(
                    "Close",
                    ClientAction::WindowShow {
                        item: (*id).into(),
                        open: false,
                    },
                ))
            } else {
                it.act(
                    plain(
                        "Open",
                        ClientAction::WindowShow {
                            item: (*id).into(),
                            open: true,
                        },
                    )
                    .off(if *id == "logout" {
                        Some("Use the Logout page")
                    } else if on.is_empty() {
                        Some("No button opens it")
                    } else if !button {
                        Some("No button shown")
                    } else {
                        None
                    }),
                )
            }
        })
        .collect();
    page.kpis
        .push(Kpi::new("Feature bars", seen.bars.len().to_string()));
    page.kpis.push(Kpi::new("Buttons shown", shown.to_string()));
    page.kpis
        .push(Kpi::new("Frames", seen.frames.len().to_string()));
    page.kpis.push(Kpi::new("Open", open_n.to_string()));
    let framed: Vec<Item> = rows.iter().filter(|r| r.frame.is_some()).cloned().collect();
    if !framed.is_empty() {
        page.sections
            .push(Section::new("Placement", Layout::Placement, framed, ""));
    }
    let mut s = Section::new(
        "Windows",
        table(&[
            ("Item", false),
            ("Bar", false),
            ("Button", false),
            ("Open", false),
            ("Frame", false),
        ]),
        rows,
        "",
    );
    s.count = Some(s.items.len().to_string());
    s.filter = true;
    page.sections.push(s);
}

/// A window of the client shown or hidden, as on Unity: its frame (as known, else 300 × 200 at
/// 0,0) with `maximized` the state asked, then, to show it, its button pressed. Kept as Orbiter's
/// own, as the server never echoes.
fn show_window(world: &mut World, item: &str, open: bool) -> Result<Vec<Message>, String> {
    if item.is_empty() {
        return Err("Select a window".into());
    }
    let seen = &mut world.seen;
    let frame = seen.frames.get(item).cloned().unwrap_or_default();
    let was_open = seen.is_open(item);
    if open {
        if item == "logout" {
            return Err("Pressing it starts a logout: use the Logout page".into());
        }
        if was_open {
            return Err("Already open".into());
        }
        let buttons: Vec<bool> = (seen.bars.values())
            .filter_map(|b| b.items.iter().find(|(i, _)| i == item).map(|(_, v)| *v))
            .collect();
        if buttons.is_empty() {
            return Err("No feature-bar button opens it".into());
        }
        if !buttons.contains(&true) {
            return Err("The server shows no button for it".into());
        }
    } else if !was_open {
        return Err("Not open".into());
    }
    let width = if frame.width > 0 { frame.width } else { 300 };
    let height = if frame.height > 0 { frame.height } else { 200 };
    let mut sent = vec![Message::UIWindowUpdateRequest(
        orbiter_protocol::UIWindowUpdateRequest {
            itemId: item.into(),
            height,
            width,
            posX: frame.x,
            posY: frame.y,
            maximized: open,
        },
    )];
    if open {
        sent.push(Message::UIButtonTriggerRequest(
            orbiter_protocol::UIButtonTriggerRequest {
                itemId: item.into(),
            },
        ));
    } else {
        seen.open.retain(|o| *o != item);
    }
    seen.frames.insert(
        item.into(),
        Frame {
            width,
            height,
            open,
            local: true,
            ..frame
        },
    );
    Ok(sent)
}

pub(super) fn act(
    action: ClientAction,
    world: &mut World,
    now: Ms,
    orders: &mut Orders,
) -> Result<(), String> {
    use ClientAction as A;
    match action {
        A::ChatSend { room, text } => world.chat.send(&room, &text, now)?,
        A::ChatReconnect => world.chat.reconnect(now),
        A::OpenPanel { window } => {
            let id = panel_of(window).ok_or("This window has no panel in the game")?;
            if id == "logout" {
                return Err("Opening it starts a logout: use Log out".into());
            }
            orders.windows.push(id);
        }
        A::UseItem { item } => {
            let m = world.menu.get(&item).ok_or("Not on the item bar")?;
            if m.blocked || !m.available {
                return Err("Not available now".into());
            }
            orders.use_items.push(item);
        }
        A::CancelLogout => orders.cancel_logout = true,
        A::StarmapJump { map } => {
            if world.map_id == Some(map) {
                return Err("Already on that map".into());
            }
            // The star map, the map picked, then the jump.
            orders.use_buttons.push("spacemap".into());
            orders.legacy.push(format!("JCPU|S|{map}"));
            orders.legacy.push("JCPU|J".into());
        }
        A::WindowShow { item, open } => orders.requests.extend(show_window(world, &item, open)?),
    }
    Ok(())
}

/// A feature bar of the client (`UIFeatureBarCommand`): its items in order, and whether each
/// button shows. Kept by its type (`FeatureBarType`).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Bar {
    pub items: Vec<(String, bool)>,
}

/// A window's frame (`WindowItemCommand`): its title (a text key),
/// place and size, whether it's open, and whether Orbiter set it (the server never echoes).
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Frame {
    pub title: String,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub open: bool,
    pub local: bool,
}

impl Seen {
    /// [`Seen::apply`] for the feature bars and window frames.
    pub(super) fn apply_client(&mut self, message: &Message) {
        match message {
            Message::UILayoutCommand(layout) => {
                for bar in layout.featureBars.iter().flatten() {
                    self.bar(bar);
                }
            }
            Message::UIFeatureBarCommand(bar) => self.bar(bar),
            Message::WindowItemCommand(w) => self.frame(w),
            _ => {}
        }
    }

    /// A feature bar, and the frames of its windows (`UILayoutCommand`).
    fn bar(&mut self, bar: &orbiter_protocol::UIFeatureBarCommand) {
        use orbiter_protocol::AnyItemCommand;
        let mut items = Vec::new();
        for item in bar.featureBarItems.iter().flatten() {
            match item.as_ref() {
                AnyItemCommand::ItemCommand(i) => items.push((i.itemId.clone(), i.visible)),
                AnyItemCommand::WindowItemCommand(w) => {
                    items.push((w.itemId.clone(), w.visible));
                    self.frame(w);
                }
            }
        }
        self.bars.insert(bar.featureBarType as i16, Bar { items });
    }

    /// A window's frame, if it has a size; open when shown and maximized.
    fn frame(&mut self, w: &orbiter_protocol::WindowItemCommand) {
        if w.width <= 0 || w.height <= 0 || w.itemId.is_empty() {
            return;
        }
        self.frames.insert(
            w.itemId.clone(),
            Frame {
                title: w.windowTitle.clone(),
                x: w.posX,
                y: w.posY,
                width: w.width,
                height: w.height,
                open: w.visible && w.maximized,
                local: false,
            },
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::GameWindow;
    use crate::game::windows::testing::*;
    use crate::game::windows::{Context, act, view};

    #[test]
    fn log_out_is_offered_only_in_the_game() {
        let world = World::default();
        let v = view(GameWindow::Logout, &world, None, &context(), 0);
        assert_eq!(act_of(item(&v, "logout"), "Log out").disabled, None);
        let away = Context {
            connection: "CONNECTING",
            logging_out: false,
            running: false,
            auto_loadout: false,
        };
        let v = view(GameWindow::Logout, &world, None, &away, 0);
        let off = act_of(item(&v, "logout"), "Log out").disabled.clone();
        assert_eq!(off.as_deref(), Some("Not in the game"));
    }

    #[test]
    fn the_windows_page_reads_the_layout_and_shows_and_hides_windows() {
        use orbiter_protocol::{AnyItemCommand, FeatureBarType, ItemCommand};
        let mut world = World::default();
        let window = |id: &str, visible, maximized| {
            Some(Box::new(AnyItemCommand::WindowItemCommand(Box::new(
                orbiter_protocol::WindowItemCommand {
                    itemId: id.into(),
                    visible,
                    maximized,
                    posX: 10,
                    posY: 20,
                    width: 400,
                    height: 300,
                    windowTitle: "title_shop".into(),
                    ..Default::default()
                },
            ))))
        };
        let button = |id: &str, visible| {
            Some(Box::new(AnyItemCommand::ItemCommand(Box::new(
                ItemCommand {
                    itemId: id.into(),
                    visible,
                    ..Default::default()
                },
            ))))
        };
        world.seen.apply(
            &Message::UIFeatureBarCommand(orbiter_protocol::UIFeatureBarCommand {
                featureBarType: FeatureBarType::GAME_FEATURE_BAR,
                featureBarItems: vec![
                    window("shop", true, true),
                    window("auction", true, false),
                    button("pilot_sheet", false),
                    button("logout", true),
                ],
                featureBarOrder: String::new(),
                featureBarPosition: String::new(),
            }),
            0,
        );
        let v = view(GameWindow::Windows, &world, None, &context(), 0);
        assert_eq!(kpi(&v, "Feature bars").as_deref(), Some("1"));
        assert_eq!(kpi(&v, "Open").as_deref(), Some("1"));
        let row = |id: &str| {
            let s = v
                .page
                .sections
                .iter()
                .find(|s| s.title == "Windows")
                .unwrap();
            s.items.iter().find(|i| i.key == id).unwrap().clone()
        };
        let shop = row("shop");
        assert_eq!(
            texts(&shop),
            vec!["shop", "Top toolbar", "Shown", "Open", "10,20  400 × 300"]
        );
        assert_eq!(shop.frame, Some([10, 20, 400, 300]));
        assert_eq!(shop.subtitle.as_deref(), Some("title_shop"));
        assert_eq!(labels(&shop), [("Close".into(), None)]);
        assert_eq!(texts(&row("pilot_sheet"))[2..4], ["Hidden", "–"]);
        assert_eq!(
            labels(&row("pilot_sheet")),
            [("Open".into(), Some("No button shown".into()))]
        );
        let placed = v
            .page
            .sections
            .iter()
            .find(|s| s.title == "Placement")
            .unwrap();
        assert_eq!(placed.items.len(), 2);

        let show = |item: &str, open| ClientAction::WindowShow {
            item: item.into(),
            open,
        };
        assert_eq!(
            act(show("shop", true), &mut world).unwrap_err(),
            "Already open"
        );
        assert_eq!(
            act(show("auction", false), &mut world).unwrap_err(),
            "Not open"
        );
        assert_eq!(
            act(show("pilot_sheet", true), &mut world).unwrap_err(),
            "The server shows no button for it"
        );
        assert_eq!(
            act(show("galaxy", true), &mut world).unwrap_err(),
            "No feature-bar button opens it"
        );
        assert!(act(show("logout", true), &mut world).is_err());
        // Shown: its frame as the server placed it, maximized, then its button pressed.
        let extra = act(show("auction", true), &mut world).unwrap().requests;
        assert_eq!(
            extra,
            vec![
                Message::UIWindowUpdateRequest(orbiter_protocol::UIWindowUpdateRequest {
                    itemId: "auction".into(),
                    height: 300,
                    width: 400,
                    posX: 10,
                    posY: 20,
                    maximized: true,
                }),
                Message::UIButtonTriggerRequest(orbiter_protocol::UIButtonTriggerRequest {
                    itemId: "auction".into(),
                }),
            ]
        );
        let v = view(GameWindow::Windows, &world, None, &context(), 0);
        assert_eq!(kpi(&v, "Open").as_deref(), Some("2"));
        // Hidden: only the frame, not maximized; a window without one gets 300 × 200 at 0,0.
        world.seen.open.insert("ggBuilder");
        let extra = act(show("ggBuilder", false), &mut world).unwrap().requests;
        assert_eq!(
            extra,
            vec![Message::UIWindowUpdateRequest(
                orbiter_protocol::UIWindowUpdateRequest {
                    itemId: "ggBuilder".into(),
                    height: 200,
                    width: 300,
                    posX: 0,
                    posY: 0,
                    maximized: false,
                }
            )]
        );
        assert!(!world.seen.open.contains("ggBuilder"));
        assert!(world.seen.frames["ggBuilder"].local);
    }

    #[test]
    fn the_chat_page_tabs_its_rooms_and_whispers() {
        use crate::game::chat::{Line, Room, WHISPERS, Whisper};
        let mut world = World::default();
        let v = view(GameWindow::Chat, &world, None, &context(), 0);
        let Layout::Chat { send, retry } = &v.page.sections[0].layout else {
            panic!("not a chat");
        };
        assert_eq!(
            send.disabled.as_deref(),
            Some("Chat is disconnected - use Retry to send messages")
        );
        assert_eq!(retry.as_ref().unwrap().label, "Retry");
        assert!(
            act(
                ClientAction::ChatSend {
                    room: String::new(),
                    text: "hi".into()
                },
                &mut world
            )
            .is_err()
        );

        let chat = &mut world.chat;
        chat.connected = true;
        chat.username = "Hero".into();
        let line = |sender: &str, role: &str| Line {
            sender: sender.into(),
            text: "hi".into(),
            role: role.into(),
            clan_tag: Some("ABC".into()),
            at: 0,
        };
        chat.rooms = vec![Room {
            name: "global_en".into(),
            path: "/room/sys/global_en/".into(),
            kind: "global".into(),
            lines: [line("Bob", "chatter"), line("System", "system")].into(),
        }];
        chat.active = Some("/room/sys/global_en/".into());
        chat.whispers.push_back(Whisper {
            user: "Ann".into(),
            text: "psst".into(),
            outgoing: true,
            at: 0,
        });
        let v = view(GameWindow::Chat, &world, None, &context(), 0);
        let section = &v.page.sections[0];
        let tabs: Vec<_> = (section.tabs.iter())
            .map(|t| (t.label.as_str(), t.on))
            .collect();
        assert_eq!(tabs, [("Global", true), ("Whispers", false)]);
        let Layout::Chat { send, retry } = &section.layout else {
            panic!("not a chat");
        };
        assert_eq!((send.disabled.as_ref(), retry.as_ref()), (None, None));
        let cells: Vec<Vec<&str>> = (section.items.iter())
            .map(|i| i.cells[1..].iter().map(|c| c.text.as_str()).collect())
            .collect();
        assert_eq!(
            cells,
            [
                vec!["[ABC] Bob", "hi"],
                vec!["[ABC] System", "hi"],
                vec!["[→ Ann]", "psst"]
            ]
        );
        assert_eq!(section.items[1].tone, Tone::Mute);
        assert_eq!(section.items[2].group.as_deref(), Some(WHISPERS));
    }
}
