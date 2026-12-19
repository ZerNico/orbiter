//! The Quests and Urgent Quest pages.

use super::parts::{cards, empty, fill, table, tabs_of};
use crate::api::{
    Act, ActStyle, Cell, GameView, Item, Kpi, Layout, Line, Run, Section, Timer, Tone, WindowPage,
};
use crate::game::fmt::capital;
use crate::game::world::World;

pub(super) fn quests(page: &mut WindowPage, world: &World, game: Option<&GameView>) {
    let quests = game.map_or(&[][..], |g| &g.quests[..]);
    let running: Vec<_> = quests.iter().filter(|q| q.status == "running").collect();
    let listed: Vec<_> = quests.iter().filter(|q| q.status != "running").collect();
    page.actions.push(Act::new(
        "Visit quest giver",
        Run::VisitQuestGiver,
        ActStyle::Plain,
    ));
    page.kpis.push(if world.quest_givers.is_empty() {
        Kpi::new("Quest giver", "Closed").tone(Tone::Mute)
    } else {
        Kpi::new("Quest giver", "In range").tone(Tone::Ok)
    });
    if let Some(s) = world.quest_slots {
        page.kpis.push(Kpi::new("Slots", s.to_string()).sub("free"));
    }
    page.kpis
        .push(Kpi::new("Running", running.len().to_string()));
    page.kpis
        .push(Kpi::new("On offer", listed.len().to_string()));
    let title = |q: &crate::api::QuestView| {
        if q.name.is_empty() {
            format!("Quest {}", q.id)
        } else {
            q.name.clone()
        }
    };
    let cards_ = (running.iter())
        .map(|q| {
            let mut it = Item::new(q.id, title(q))
                .sub(capital(&q.kind.to_lowercase()))
                .act(
                    Act::new("Cancel", Run::CancelQuest { quest: q.id }, ActStyle::Menu)
                        .confirm(format!("Give up {}?", title(q))),
                );
            it.lines = q.conditions.iter().map(condition).collect();
            let goal: i64 = q.conditions.iter().map(|c| c.goal.max(1)).sum();
            let got: i64 = (q.conditions.iter())
                .map(|c| {
                    if c.done {
                        c.goal.max(1)
                    } else {
                        c.progress.min(c.goal)
                    }
                })
                .sum();
            if q.conditions.iter().all(|c| c.done) {
                it.tone(Tone::Ok).chip("Complete", Tone::Ok)
            } else {
                it.chip(
                    format!("{}%", (got * 100).checked_div(goal).unwrap_or(0)),
                    Tone::None,
                )
            }
        })
        .collect();
    page.sections
        .push(Section::new("Running", cards(3), cards_, "No running quest").count(running.len()));
    let rows: Vec<Item> = (listed.iter())
        .map(|q| {
            let kind = capital(&q.kind.to_lowercase());
            let status = match q.status.as_str() {
                "available" => Cell::text("Available").chip(),
                other => Cell::text(capital(other)).chip().tone(Tone::Mute),
            };
            Item::new(q.id, title(q))
                .group(kind.clone())
                .cells(vec![
                    Cell::text(title(q)),
                    Cell::text(kind).tone(Tone::Mute),
                    Cell::text(q.min_level.to_string()),
                    status,
                ])
                .act(
                    Act::new(
                        "Accept",
                        Run::AcceptQuest {
                            quest: q.id,
                            urgent: false,
                        },
                        ActStyle::Plain,
                    )
                    .off((q.status != "available").then_some("Not available")),
                )
        })
        .collect();
    let mut s = Section::new(
        "Quest list",
        table(&[
            ("Quest", false),
            ("Type", false),
            ("Level", true),
            ("Status", false),
        ]),
        rows,
        "No quest list yet (the server sends it at login)",
    );
    s.count = Some(s.items.len().to_string());
    s.tabs = tabs_of(
        s.items
            .iter()
            .filter_map(|i| i.group.as_deref())
            .collect::<Vec<_>>(),
    );
    if s.tabs.len() <= 2 {
        s.tabs.clear();
    }
    page.sections.push(s);
}

fn condition(c: &crate::api::QuestConditionView) -> Line {
    if c.goal > 1 {
        Line {
            label: c.what.clone(),
            fill: Some(fill(c.progress, c.goal, Tone::Run)),
            text: None,
            done: c.done,
        }
    } else {
        Line {
            label: c.what.clone(),
            fill: None,
            text: None,
            done: c.done,
        }
    }
}

pub(super) fn urgent(page: &mut WindowPage, game: Option<&GameView>) {
    let Some(q) = game.and_then(|g| g.urgent.as_ref()) else {
        page.state = empty("No urgent quest on offer");
        return;
    };
    let running = q.status == "running";
    let mut it = Item::new(
        q.id,
        if q.name.is_empty() {
            format!("Quest {}", q.id)
        } else {
            q.name.clone()
        },
    )
    .chip(
        if running { "Running" } else { "Offered" },
        if running { Tone::Run } else { Tone::None },
    );
    it.timer = game.and_then(|g| g.urgent_left_s).map(|s| Timer {
        left_s: s,
        total_s: None,
    });
    it.lines = q.conditions.iter().map(condition).collect();
    it = it.act(
        Act::new(
            "Accept",
            Run::AcceptQuest {
                quest: q.id,
                urgent: true,
            },
            ActStyle::Primary,
        )
        .off(running.then_some("Running")),
    );
    page.sections
        .push(Section::new("", Layout::Hero, vec![it], ""));
}
