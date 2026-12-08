//! The Clan pages: the clan, its members, applications, diplomacy, bases and the search.

use super::parts::{
    age, cards, chip, empty, go, loading, menu, number, plain, primary, read_age, table,
};
use crate::api::{
    Cell, Chip, ClanAction, Coin, Input, InputKind, Item, Kpi, Layout, Look, Money, Section, Tone,
    WindowPage,
};
use crate::game::bot::Orders;
use crate::game::cbs::CbsOrder;
use crate::game::clan::{ClanRecord, NewsKind};
use crate::game::fmt::{ago, dash, left, thousands};
use crate::game::world::{Ms, World, due};

/// Not in a clan, by the ship or the server's answer.
fn clanless(world: &World) -> bool {
    world.clan.clanless || world.hero.as_ref().is_some_and(|h| h.clan_id == 0)
}

/// The clan record and its age, or why there's none: not in a clan, or being read (a skeleton
/// of `kpis` key numbers and rows of `look`).
fn clan_record<'a>(
    page: &mut WindowPage,
    world: &'a World,
    now: Ms,
    kpis: u8,
    look: Look,
) -> Option<&'a ClanRecord> {
    let Some(c) = (world.clan.record.as_ref()).filter(|_| !clanless(world)) else {
        page.state = if clanless(world) {
            empty("Not in a clan")
        } else {
            loading("Reading the clan…", kpis, look)
        };
        return None;
    };
    page.age = read_age("record", c.at, now);
    Some(c)
}

fn company(id: i32) -> &'static str {
    crate::game::company::name(id).unwrap_or("–")
}

/// Why this account can't do what needs `right` now (a kick and
/// the like): no record, the right missing, or another action awaiting its answer.
fn clan_block(world: &World, right: &str, now: Ms) -> Option<String> {
    let Some(record) = &world.clan.record else {
        return Some("Refresh first".into());
    };
    let me = world.hero_id().unwrap_or(0);
    if !record.has_right(me, right) {
        return Some(format!("Lacks '{right}'"));
    }
    busy(world, now)
}

/// The action awaiting its answer, if any, worded.
fn busy(world: &World, now: Ms) -> Option<String> {
    world.clan.awaiting(now).map(|ask| {
        use crate::game::clan::Ask;
        match ask {
            Ask::Kick(_) => "A removal is already awaiting the server",
            Ask::Leave => "Leaving is already awaiting the server",
            Ask::Payout(_) => "A payout is already awaiting the server",
            Ask::Accept(_) | Ask::Decline(_) => "A decision is already awaiting the server",
        }
        .into()
    })
}

/// Why this account can't leave its clan now: none read, it leads it, or an action is awaited.
fn leave_block(world: &World, now: Ms) -> Option<String> {
    let Some(record) = world.clan.record.as_ref().filter(|_| !clanless(world)) else {
        return Some("Not in a clan".into());
    };
    if world.hero_is(record.leader_id) {
        return Some("The leader can't leave".into());
    }
    busy(world, now)
}

fn clan_may(world: &World, right: &str, now: Ms) -> Result<(), String> {
    clan_block(world, right, now).map_or(Ok(()), Err)
}

/// The last action's answer, or the one awaited, under `label`.
fn clan_last(label: &str, world: &World, now: Ms) -> Kpi {
    if world.clan.awaiting(now).is_some() {
        return Kpi::new(label, "awaiting the server").tone(Tone::Run);
    }
    match &world.clan.last {
        Some((text, ok, at)) => Kpi::new(label, text.clone())
            .sub(ago(*at, now))
            .tone(if *ok { Tone::Ok } else { Tone::Bad }),
        None => Kpi::new(label, "–").tone(Tone::Mute),
    }
}

/// General Info.
pub(super) fn clan(page: &mut WindowPage, world: &World, now: Ms) {
    let Some(c) = clan_record(page, world, now, 4, Look::Cards) else {
        return;
    };
    let mut card = Item::new("clan", c.name.clone()).sub(format!(
        "Leader {} · Founded {} · Clan ID {}",
        c.leader, c.founded, c.id
    ));
    card.initials = Some(format!("[{}]", c.tag));
    if c.company != 0 {
        card.chip = Some(chip(company(c.company), Tone::Run));
    }
    if !c.teamspeak.is_empty() {
        card.meta.push(("TeamSpeak".into(), c.teamspeak.clone()));
    }
    page.kpis
        .push(Kpi::new("Members", c.member_count.to_string()));
    page.kpis
        .push(Kpi::new("Ranking", format!("#{}", c.ranking)));
    page.kpis.push(Kpi {
        money: Some(Money {
            coin: Coin::Credits,
            amount: c.credits as f64,
        }),
        ..Kpi::new("Credits", "")
    });
    page.kpis.push(Kpi::new("Tax rate", format!("{}%", c.tax)));
    page.actions.push(
        plain("Leave clan", ClanAction::Leave)
            .off(leave_block(world, now))
            .confirm(format!(
                "Leave [{}] {}? Joining another clan is blocked for 48 hours.",
                c.tag, c.name
            )),
    );
    if world.clan.awaiting(now) == Some(crate::game::clan::Ask::Leave) {
        page.notice = Some("Leaving the clan…".into());
    } else if let Some((text, false, _)) = &world.clan.last
        && text.starts_with(crate::game::clan::LEAVE_REFUSED)
    {
        page.notice = Some(format!("The server {text}"));
    }
    page.sections
        .push(Section::new("", cards(1), vec![card], ""));
    if !c.description.is_empty() {
        page.sections.push(Section::new(
            "Description",
            Layout::Text,
            vec![Item::new("description", c.description.clone())],
            "",
        ));
    }
}

/// Members: the roster with Send credits and Kick member, and who left.
pub(super) fn clan_members(page: &mut WindowPage, world: &World, now: Ms) {
    let Some(c) = clan_record(page, world, now, 4, Look::Table) else {
        return;
    };
    let me = world.hero_id().unwrap_or(0);
    page.kpis
        .push(Kpi::new("Members", c.members.len().to_string()));
    page.kpis.push(Kpi {
        money: Some(Money {
            coin: Coin::Credits,
            amount: c.credits as f64,
        }),
        ..Kpi::new("Clan credits", "")
    });
    let rights: Vec<Chip> = [
        (crate::game::clan::HIRE, "hire"),
        (crate::game::clan::FIRE, "kick"),
        (crate::game::clan::PAYOUT, "pay"),
    ]
    .iter()
    .filter(|(right, _)| c.has_right(me, right))
    .map(|(_, word)| chip(*word, Tone::Ok))
    .collect();
    page.kpis.push(if rights.is_empty() {
        Kpi::new("Your rights", "none of hire / kick / pay").tone(Tone::Mute)
    } else {
        Kpi {
            chips: rights,
            ..Kpi::new("Your rights", "")
        }
    });
    page.kpis.push(clan_last("Last kick / payout", world, now));
    let pay_block = clan_block(world, crate::game::clan::PAYOUT, now);
    let kick_block = clan_block(world, crate::game::clan::FIRE, now);
    let rows = (c.members.iter())
        .map(|m| {
            let (role, tone) = if m.user_id == c.leader_id {
                ("Leader".to_owned(), Tone::Warn)
            } else {
                (c.rank_name(m.rank_id).to_owned(), Tone::None)
            };
            let most = i64::from(m.max_payout).min(c.credits).max(0);
            let pay = plain(
                "Send credits",
                ClanAction::Payout {
                    user: m.user_id,
                    amount: 0,
                    reason: String::new(),
                },
            )
            .with(number(
                "amount",
                Some("Credits"),
                most.min(1),
                1,
                Some(most),
            ))
            .with(Input {
                field: "reason".into(),
                label: None,
                kind: InputKind::Text {
                    placeholder: "Reason (tax log)".into(),
                    optional: true,
                },
            })
            .off(
                pay_block
                    .clone()
                    .or_else(|| (most <= 0).then(|| "No payout".into())),
            )
            .confirm(format!("Pay {} out of the clan treasury?", m.name));
            let kick = menu("Kick member", ClanAction::Kick { user: m.user_id })
                .off(kick_block.clone().or_else(|| {
                    (m.user_id == me)
                        .then(|| "That's this account: Leave clan is on General Info".into())
                }))
                .confirm(format!(
                    "Kick {} from the clan? They would have to apply again.",
                    m.name
                ));
            Item::new(m.user_id, m.name.clone())
                .cells(vec![
                    Cell::text(m.name.clone()),
                    Cell::text(company(m.faction)),
                    Cell::text(role).tone(tone).chip(),
                    Cell::text(thousands(m.ep)),
                    Cell::text(m.joined.clone()).tone(Tone::Mute),
                    if m.map.is_empty() {
                        Cell::text("–").tone(Tone::Mute)
                    } else {
                        Cell::text(m.map.clone())
                    },
                ])
                .act(pay)
                .act(kick)
        })
        .collect::<Vec<_>>();
    let mut s = Section::new(
        "Members",
        table(&[
            ("Name", false),
            ("Faction", false),
            ("Clan role", false),
            ("EP", true),
            ("Joined", false),
            ("Map", false),
        ]),
        rows,
        "No members listed",
    )
    .count(c.members.len());
    s.filter = true;
    page.sections.push(s);
    let left = (c.news_of(&[NewsKind::MemberLeft]))
        .map(|n| {
            Item::new(n.id, n.subject()).cells(vec![
                Cell::text(n.subject()),
                Cell::text(n.date.clone()).tone(Tone::Mute),
            ])
        })
        .collect::<Vec<_>>();
    if !left.is_empty() {
        page.sections.push(
            Section::new(
                "Left the clan",
                table(&[("Player", false), ("Date", false)]),
                left,
                "",
            )
            .count(c.news_of(&[NewsKind::MemberLeft]).count()),
        );
    }
}

/// Applications: Accept or Remove each.
pub(super) fn clan_applications(page: &mut WindowPage, world: &World, now: Ms) {
    let Some(c) = clan_record(page, world, now, 3, Look::Table) else {
        return;
    };
    let me = world.hero_id().unwrap_or(0);
    page.kpis
        .push(Kpi::new("Applications", c.applications.len().to_string()));
    page.kpis.push(if c.has_right(me, crate::game::clan::HIRE) {
        Kpi::new("Your right", "may accept and remove").tone(Tone::Ok)
    } else {
        Kpi::new("Your right", "lacks 'hiremember'").tone(Tone::Mute)
    });
    page.kpis.push(clan_last("Last decision", world, now));
    let block = clan_block(world, crate::game::clan::HIRE, now);
    let rows = (c.applications.iter())
        .map(|a| {
            Item::new(a.id, a.name.clone())
                .cells(vec![
                    Cell::text(a.name.clone()),
                    Cell::text(company(a.company)),
                    Cell::text(a.level.to_string()),
                    Cell::text(thousands(a.ep)),
                    Cell::text(a.date.clone()).tone(Tone::Mute),
                    Cell::text(a.message.clone()),
                ])
                .act(go("Accept", ClanAction::Accept { apply: a.id }).off(block.clone()))
                .act(
                    menu("Remove", ClanAction::Decline { apply: a.id })
                        .off(block.clone())
                        .confirm(format!("Remove {}'s application?", a.name)),
                )
        })
        .collect::<Vec<_>>();
    let mut s = Section::new(
        "Applications",
        table(&[
            ("Player", false),
            ("Company", false),
            ("Level", true),
            ("EP", true),
            ("Applied", false),
            ("Message", false),
        ]),
        rows,
        "No applications",
    )
    .count(c.applications.len());
    s.filter = true;
    page.sections.push(s);
}

/// Diplomacy: the relations, wars first, and the war history from the news.
pub(super) fn clan_diplomacy(page: &mut WindowPage, world: &World, now: Ms) {
    let Some(c) = clan_record(page, world, now, 4, Look::Table) else {
        return;
    };
    let count = |kind| c.diplomacy.iter().filter(|d| d.kind == kind).count();
    page.kpis.push(Kpi::new("Allies", count(1).to_string()));
    page.kpis.push(Kpi::new("NAPs", count(2).to_string()));
    let wars = count(3);
    page.kpis
        .push(Kpi::new("Wars", wars.to_string()).tone(if wars > 0 {
            Tone::Bad
        } else {
            Tone::None
        }));
    let history: Vec<_> = c
        .news_of(&[NewsKind::WarDeclared, NewsKind::WarEnded])
        .collect();
    page.kpis
        .push(Kpi::new("War history", history.len().to_string()));
    let mut relations: Vec<_> = c.diplomacy.iter().collect();
    relations.sort_by_key(|d| (d.kind != 3, d.kind));
    let rows = (relations.iter())
        .map(|d| {
            let tone = match d.kind {
                1 => Tone::Ok,
                3 => Tone::Bad,
                _ => Tone::Run,
            };
            Item::new(d.id, d.clan.clone()).cells(vec![
                Cell::text(d.clan.clone()),
                Cell::text(d.type_name()).tone(tone).chip(),
                Cell::text(d.since.clone()).tone(Tone::Mute),
                Cell::text(d.days_left.to_string()),
            ])
        })
        .collect();
    page.sections.push(
        Section::new(
            "Current relations",
            table(&[
                ("Clan", false),
                ("Type", false),
                ("Since", false),
                ("Days left", true),
            ]),
            rows,
            "No relations",
        )
        .count(relations.len()),
    );
    let rows = (history.iter())
        .map(|n| {
            let event = if n.kind == NewsKind::WarDeclared {
                "War declared"
            } else {
                "War ended"
            };
            Item::new(n.id, n.subject()).cells(vec![
                Cell::text(n.date.clone()).tone(Tone::Mute),
                Cell::text(n.subject()),
                Cell::text(event),
            ])
        })
        .collect();
    page.sections.push(Section::new(
        "War history",
        table(&[("Date", false), ("Clan", false), ("Event", false)]),
        rows,
        "No history",
    ));
}

/// `+1.50%`.
pub(super) fn bonus(v: f32) -> String {
    format!("{v:+.2}%")
}

/// Bases: the clan's stations and what they add up to.
pub(super) fn clan_bases(page: &mut WindowPage, world: &World, now: Ms) {
    let Some(b) = &world.clan.bases else {
        page.state = if clanless(world) {
            empty("Not in a clan")
        } else {
            loading("Reading the stations…", 8, Look::Table)
        };
        return;
    };
    page.age = read_age("overview", b.at, now);
    let sum = |f: fn(&crate::game::clan::Station) -> f32| b.list.iter().map(f).sum::<f32>();
    for (label, value) in [
        ("Your stations", b.stations.to_string()),
        ("All stations (since the beginning)", b.all.to_string()),
        ("Most at the same time", b.most_at_once.to_string()),
        ("Destroyed", b.destroyed.to_string()),
        (
            "Longest owned",
            dash((!b.owned_longest.is_empty()).then(|| b.owned_longest.clone())),
        ),
        ("Total honour", bonus(sum(|s| s.honour))),
        ("Total EP", bonus(sum(|s| s.xp))),
        ("Total damage", bonus(sum(|s| s.damage))),
    ] {
        page.kpis.push(Kpi::new(label, value));
    }
    let rows = (b.list.iter())
        .map(|s| {
            Item::new(s.id, s.name.clone()).cells(vec![
                Cell::text(s.map.clone()),
                Cell::text(s.faction()),
                Cell::text(s.name.clone()),
                if s.deflector_on {
                    Cell::text("ON").tone(Tone::Ok).chip()
                } else {
                    Cell::text("OFF").tone(Tone::Bad).chip()
                },
                Cell::text(if s.deflector_s > 0 {
                    left(i64::from(s.deflector_s))
                } else {
                    "--:--".into()
                }),
                Cell::text(format!("{}/{}", s.modules, s.max_modules)),
                Cell::text(bonus(s.honour)),
                Cell::text(bonus(s.xp)),
                Cell::text(bonus(s.damage)),
            ])
        })
        .collect();
    page.sections.push(
        Section::new(
            "Stations",
            table(&[
                ("Map", false),
                ("Faction", false),
                ("Station", false),
                ("Deflector", false),
                ("Time", true),
                ("Modules", true),
                ("Honour", true),
                ("EP", true),
                ("Damage", true),
            ]),
            rows,
            "No stations",
        )
        .count(b.list.len()),
    );
}

/// Bases Logs: the newest page, and older ones on Load more.
pub(super) fn clan_bases_log(page: &mut WindowPage, world: &World, now: Ms) {
    let Some(log) = &world.clan.log else {
        page.state = if clanless(world) {
            empty("Not in a clan")
        } else {
            loading("Reading the log…", 1, Look::Table)
        };
        return;
    };
    page.actions.push(
        plain("Load more", ClanAction::Log { more: true })
            .off((!log.more()).then_some("Nothing more to load")),
    );
    page.age = read_age("page", log.at, now);
    page.kpis.push(Kpi::new(
        "Showing",
        format!("{} of {}", log.entries.len(), log.total),
    ));
    let rows = (log.entries.iter().enumerate())
        .map(|(i, e)| {
            Item::new(
                i,
                format!("{} {} {} {}", e.station, e.map, e.label(), e.user),
            )
            .cells(vec![
                Cell::text(e.when()).tone(Tone::Mute),
                Cell::text(e.station.clone()),
                Cell::text(e.map.clone()),
                Cell::text(e.label()),
                Cell::text(e.user.clone()),
                Cell::text(e.details()),
            ])
        })
        .collect();
    let mut s = Section::new(
        "Station log",
        table(&[
            ("Date", false),
            ("Station", false),
            ("Map", false),
            ("Event", false),
            ("Player", false),
            ("Details", false),
        ]),
        rows,
        "no entries loaded",
    );
    s.filter = true;
    page.sections.push(s);
}

/// Find clan: search by name or tag, and apply to one.
pub(super) fn clan_find(page: &mut WindowPage, world: &World, now: Ms) {
    page.actions.push(
        primary(
            "Search",
            ClanAction::Search {
                lookup: String::new(),
            },
        )
        .with(Input {
            field: "lookup".into(),
            label: None,
            kind: InputKind::Text {
                placeholder: "Clan name or tag".into(),
                optional: false,
            },
        }),
    );
    let in_clan = !clanless(world);
    if let Some((lookup, at)) = &world.clan.searched {
        page.age = age("search", *at, now);
        if !matches!(&world.clan.found, Some((l, _)) if l == lookup) {
            page.notice = Some(format!("Searching for “{lookup}”…"));
        }
    }
    if let Some((clan, ok)) = world.clan_applied {
        page.kpis.push(
            Kpi::new("Last application", if ok { "sent" } else { "refused" })
                .sub(format!("clan #{clan}"))
                .tone(if ok { Tone::Ok } else { Tone::Bad }),
        );
    }
    let Some((lookup, clans)) = &world.clan.found else {
        page.state = empty("Search a clan by name or tag");
        return;
    };
    let rows = (clans.iter())
        .map(|f| {
            let applied = world.clan_applied == Some((f.id, true));
            Item::new(f.id, format!("{} {}", f.tag, f.name))
                .cells(vec![
                    Cell::text(f.tag.clone()),
                    Cell::text(f.name.clone()),
                    Cell::text(f.members.to_string()),
                    Cell::text(f.leader.clone()),
                    Cell::text(f.id.to_string()).mono(),
                ])
                .act(
                    plain("Apply", ClanAction::Apply { clan: f.id }).off(if in_clan {
                        Some("Already in a clan")
                    } else if applied {
                        Some("Applied")
                    } else {
                        None
                    }),
                )
        })
        .collect();
    page.sections.push(
        Section::new(
            &format!("Clans for “{lookup}”"),
            table(&[
                ("Tag", false),
                ("Name", false),
                ("Members", true),
                ("Leader", false),
                ("ID", true),
            ]),
            rows,
            "No clans came back for that.",
        )
        .count(clans.len()),
    );
}

/// Asked under `every` since `at`: that ask's answer is awaited, nothing is sent again.
fn asked_lately(at: Option<Ms>, every: Ms, now: Ms) -> bool {
    !due(at, every, now)
}

/// [`super::act_at`] for these actions.
pub(super) fn act(
    action: ClanAction,
    world: &mut World,
    now: Ms,
    orders: &mut Orders,
) -> Result<(), String> {
    use ClanAction as A;
    match action {
        A::Stations => {
            let c = &mut world.clan;
            if asked_lately(c.bases_asked, crate::game::clan::BASES_EVERY, now) {
                return Ok(());
            }
            c.bases_asked = Some(now);
            orders.cbs.push(CbsOrder::ClanInfo);
        }
        A::Refresh => {
            let c = &mut world.clan;
            if asked_lately(c.record_asked, crate::game::clan::RECORD_EVERY, now) {
                return Ok(());
            }
            c.record_asked = Some(now);
            orders.requests.push(crate::game::clan::record());
        }
        A::Log { more } => {
            let c = &mut world.clan;
            let start = match (&c.log, more) {
                (Some(log), true) if log.more() => log.entries.len() as i32,
                (_, true) => return Err("Nothing more to load".into()),
                (_, false) => 0,
            };
            if asked_lately(c.log_asked, crate::game::clan::LOG_EVERY, now) {
                return Ok(());
            }
            c.log_asked = Some(now);
            orders.requests.push(crate::game::clan::log(start));
        }
        A::Kick { user } => {
            clan_may(world, crate::game::clan::FIRE, now)?;
            if world.hero_is(user) {
                return Err("That's this account: Leave clan is on General Info".into());
            }
            let record = world.clan.record.as_ref().ok_or("Refresh first")?;
            record.member(user).ok_or("Select a member")?;
            world.clan.asked = Some((crate::game::clan::Ask::Kick(user), now));
            orders.requests.push(crate::game::clan::kick(user));
        }
        A::Leave => {
            if let Some(why) = leave_block(world, now) {
                return Err(why);
            }
            world.clan.asked = Some((crate::game::clan::Ask::Leave, now));
            orders.requests.push(crate::game::clan::leave());
        }
        A::Payout {
            user,
            amount,
            reason,
        } => {
            clan_may(world, crate::game::clan::PAYOUT, now)?;
            let record = world.clan.record.as_ref().ok_or("Refresh first")?;
            let m = record.member(user).ok_or("Select a member")?;
            let most = i64::from(m.max_payout).min(record.credits);
            if amount <= 0 {
                return Err("Type an amount".into());
            }
            if i64::from(amount) > most {
                return Err(format!("At most {}", thousands(most)));
            }
            world.clan.asked = Some((crate::game::clan::Ask::Payout(user), now));
            orders.requests.push(crate::game::clan::payout(
                user,
                amount,
                reason.trim().into(),
            ));
        }
        A::Accept { apply } | A::Decline { apply } => {
            clan_may(world, crate::game::clan::HIRE, now)?;
            let record = world.clan.record.as_ref().ok_or("Refresh first")?;
            if !record.applications.iter().any(|a| a.id == apply) {
                return Err("Select an application".into());
            }
            let (ask, message) = match action {
                A::Accept { .. } => (
                    crate::game::clan::Ask::Accept(apply),
                    crate::game::clan::accept(apply),
                ),
                _ => (
                    crate::game::clan::Ask::Decline(apply),
                    crate::game::clan::decline(apply),
                ),
            };
            world.clan.asked = Some((ask, now));
            orders.requests.push(message);
        }
        A::Search { lookup } => {
            let lookup = lookup.trim();
            if lookup.is_empty() {
                return Err("Type a clan name or tag first.".into());
            }
            world.clan.searched = Some((lookup.into(), now));
            orders
                .requests
                .push(crate::game::clan::search(lookup.into()));
        }
        A::Apply { clan } => {
            if world.hero.as_ref().is_some_and(|h| h.clan_id != 0) {
                return Err("Already in a clan".into());
            }
            orders.requests.push(crate::game::clan::apply_to(clan));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use orbiter_protocol::Message;

    use super::*;
    use crate::api::GameWindow;
    use crate::game::windows::testing::*;
    use crate::game::windows::{act_at, badge, badges, view};

    #[test]
    fn clan_members_are_kicked_and_paid_with_the_right_and_a_question() {
        let mut world = in_clan(&["firemember", "payout"]);
        let v = view(GameWindow::ClanMembers, &world, None, &context(), 0);
        assert_eq!(texts(item(&v, "8"))[..3], ["Bob", "–", "–"]);
        let bob = act_of(item(&v, "8"), "Kick member");
        assert_eq!(bob.disabled, None);
        assert!(bob.confirm.as_deref().unwrap().starts_with("Kick Bob"));
        // Never this account; the payout is bounded by the treasury.
        let me = act_of(item(&v, "7"), "Kick member");
        assert!(
            me.disabled
                .as_deref()
                .unwrap()
                .starts_with("That's this account")
        );
        let pay = act_of(item(&v, "8"), "Send credits");
        assert!(pay.confirm.is_some());
        assert!(matches!(
            pay.inputs[0].kind,
            InputKind::Number {
                max: Some(30_000),
                ..
            }
        ));
        assert!(act_at(ClanAction::Kick { user: 7 }, &mut world, 0).is_err());
        let too_much = ClanAction::Payout {
            user: 8,
            amount: 30_001,
            reason: String::new(),
        };
        assert_eq!(
            act_at(too_much, &mut world, 0),
            Err("At most 30,000".into())
        );
        let sent = act_at(ClanAction::Kick { user: 8 }, &mut world, 0)
            .unwrap()
            .requests;
        assert!(matches!(&sent[..], [Message::DeleteClanMemberRequest(k)] if k.removeUserID == 8));
        // One at a time until the server answers, or for 10 s.
        let pay = ClanAction::Payout {
            user: 8,
            amount: 100,
            reason: " fuel ".into(),
        };
        assert_eq!(
            act_at(pay.clone(), &mut world, 5_000),
            Err("A removal is already awaiting the server".into())
        );
        let sent = act_at(pay, &mut world, 10_000).unwrap().requests;
        assert!(matches!(&sent[..], [Message::PayoutClanRequest(p)] if p.reason == "fuel"));
    }

    #[test]
    fn this_account_leaves_its_clan_after_a_question() {
        let leave = |world: &World, now| {
            let v = view(GameWindow::Clan, world, None, &context(), now);
            let act = (v.page.actions.iter()).find(|a| a.label == "Leave clan");
            (act.cloned(), v.page.notice)
        };
        let mut world = in_clan(&[]);
        let (act, _) = leave(&world, 0);
        let act = act.unwrap();
        assert_eq!(act.disabled, None);
        assert!(act.confirm.unwrap().contains("48 hours"));
        let sent = act_at(ClanAction::Leave, &mut world, 0).unwrap().requests;
        assert!(matches!(&sent[..], [Message::LeaveClanRequest(_)]));
        // One at a time; the page says it's on its way.
        assert_eq!(
            act_at(ClanAction::Leave, &mut world, 1_000),
            Err("Leaving is already awaiting the server".into())
        );
        assert_eq!(leave(&world, 1_000).1.as_deref(), Some("Leaving the clan…"));
        // Refused: the server's reason shows, and it may be tried again.
        let refused = orbiter_protocol::LeaveClanCommand {
            success: false,
            errorMsg: Some(Box::new(orbiter_protocol::BaseStackCommand {
                stringBasekey: "clan_errmsg_leave_at_station".into(),
                ..Default::default()
            })),
        };
        world.apply(&Message::LeaveClanCommand(refused), 2_000);
        assert_eq!(
            leave(&world, 2_000).1.as_deref(),
            Some("The server refused: leaving the clan clan_errmsg_leave_at_station")
        );
        act_at(ClanAction::Leave, &mut world, 3_000).unwrap();
        // Out: no clan, the hero's too, and nothing more to leave.
        let left = orbiter_protocol::LeaveClanCommand {
            success: true,
            errorMsg: None,
        };
        world.apply(&Message::LeaveClanCommand(left), 4_000);
        assert_eq!(world.hero.as_ref().unwrap().clan_id, 0);
        let v = view(GameWindow::Clan, &world, None, &context(), 4_000);
        assert!(v.page.actions.is_empty());
        assert_eq!(
            act_at(ClanAction::Leave, &mut world, 5_000),
            Err("Not in a clan".into())
        );
    }

    #[test]
    fn the_leader_can_t_leave() {
        let mut world = in_clan(&[]);
        world.clan.record.as_mut().unwrap().leader_id = 7;
        let v = view(GameWindow::Clan, &world, None, &context(), 0);
        let act = (v.page.actions.iter())
            .find(|a| a.label == "Leave clan")
            .unwrap();
        assert_eq!(act.disabled.as_deref(), Some("The leader can't leave"));
        assert!(act_at(ClanAction::Leave, &mut world, 0).is_err());
    }

    #[test]
    fn clan_actions_need_the_rank_s_right() {
        let mut world = in_clan(&[]);
        let v = view(GameWindow::ClanApplications, &world, None, &context(), 0);
        let dee = item(&v, "900");
        assert_eq!(
            act_of(dee, "Accept").disabled.as_deref(),
            Some("Lacks 'hiremember'")
        );
        assert!(act_of(dee, "Remove").confirm.is_some());
        assert_eq!(kpi(&v, "Your right").as_deref(), Some("lacks 'hiremember'"));
        assert!(act_at(ClanAction::Accept { apply: 900 }, &mut world, 0).is_err());
        assert!(act_at(ClanAction::Kick { user: 8 }, &mut world, 0).is_err());
        let mut world = in_clan(&["hiremember"]);
        let sent = act_at(ClanAction::Decline { apply: 900 }, &mut world, 0)
            .unwrap()
            .requests;
        assert!(matches!(&sent[..], [Message::ApplyDeclineRequest(d)] if d.applyId == 900));
        assert!(act_at(ClanAction::Accept { apply: 1 }, &mut world, 20_000).is_err());
        // The applications show as a badge.
        assert!(
            badges(&world, None, 0).contains(&(GameWindow::ClanApplications, badge("1", false)))
        );
    }

    #[test]
    fn the_bases_log_loads_its_pages_and_a_search_finds_clans() {
        let mut world = in_clan(&[]);
        let v = view(GameWindow::ClanBasesLogs, &world, None, &context(), 0);
        assert_eq!(waiting(&v).as_deref(), Some("Reading the log…"));
        let more = ClanAction::Log { more: true };
        assert_eq!(
            act_at(more.clone(), &mut world, 0),
            Err("Nothing more to load".into())
        );
        let sent = act_at(ClanAction::Log { more: false }, &mut world, 0)
            .unwrap()
            .requests;
        assert!(
            matches!(&sent[..], [Message::BattleStationHistoryListRequest(r)] if r.startIndex == 0)
        );
        world.apply(
            &Message::BattleStationHistoryListCommand(
                orbiter_protocol::BattleStationHistoryListCommand {
                    startIndex: 0,
                    total: 120,
                    commandList: vec![Some(Box::new(
                        orbiter_protocol::BattleStationHistoryInfoCommand {
                            r#type: "BUILD_START".into(),
                            stationName: "Alpha".into(),
                            buildSeconds: 600,
                            ..Default::default()
                        },
                    ))],
                },
            ),
            1_000,
        );
        let v = view(GameWindow::ClanBasesLogs, &world, None, &context(), 1_000);
        assert_eq!(kpi(&v, "Showing").as_deref(), Some("1 of 120"));
        assert_eq!(texts(item(&v, "0"))[3..], ["Build Start", "", "Build 10m"]);
        // At most every 2 s (a press sooner waits for the last one); then from where the loaded
        // ones end.
        assert!(
            act_at(more.clone(), &mut world, 1_500)
                .unwrap()
                .requests
                .is_empty()
        );
        let sent = act_at(more, &mut world, 2_000).unwrap().requests;
        assert!(
            matches!(&sent[..], [Message::BattleStationHistoryListRequest(r)] if r.startIndex == 1)
        );

        assert!(act_at(ClanAction::Search { lookup: " ".into() }, &mut world, 0).is_err());
        let sent = act_at(
            ClanAction::Search {
                lookup: "ORB".into(),
            },
            &mut world,
            3_000,
        )
        .unwrap()
        .requests;
        assert!(matches!(&sent[..], [Message::ClanFilterSearchRequest(s)] if s.lookup == "ORB"));
        world.apply(
            &Message::ClanFilterSearchInfoCommand(orbiter_protocol::ClanFilterSearchInfoCommand {
                count: 1,
                list: vec![Some(Box::new(orbiter_protocol::ClanInfoCommand {
                    clanId: 5,
                    clanTag: "ORB".into(),
                    clanName: "Orbit".into(),
                    memberCount: 12,
                    ..Default::default()
                }))],
            }),
            3_100,
        );
        let v = view(GameWindow::ClanFind, &world, None, &context(), 3_100);
        let orb = item(&v, "5");
        assert_eq!(texts(orb), ["ORB", "Orbit", "12", "", "5"]);
        // This account is in a clan already.
        assert_eq!(
            labels(orb),
            [("Apply".into(), Some("Already in a clan".into()))]
        );
    }
}
