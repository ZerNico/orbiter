//! The Starmap and Battle Station pages.

use std::collections::BTreeMap;

use super::parts::{age, cards, chip, hull, plain, primary, table, wait};
use crate::api::{Cell, ClanAction, ClientAction, Item, Kpi, Section, Tone, WindowPage};
use crate::game::cbs::Standing;
use crate::game::fmt::{ago, left, thousands};
use crate::game::world::{Ms, World, due, map_name};

pub(super) fn battle_station(page: &mut WindowPage, world: &World, now: Ms) {
    let cbs = &world.cbs;
    let in_range =
        (cbs.build.is_some() || cbs.manage.is_some()) && due(cbs.out_of_range, 10_000, now);
    page.actions.push(plain("Stations", ClanAction::Stations));
    page.kpis.push(if in_range {
        Kpi::new("Range", "In range").tone(Tone::Ok)
    } else {
        Kpi::new("Range", "Out of range").tone(Tone::Warn)
    });
    page.kpis.push(cbs.build.as_ref().map_or_else(
        || Kpi::new("Build window", "–").tone(Tone::Mute),
        |b| {
            let k = Kpi::new("Build window", format!("{:.0}%", b.own_progress * 100.0))
                .sub(format!("best {:.0}%", b.best_progress * 100.0));
            if b.build_ready { k.tone(Tone::Ok) } else { k }
        },
    ));
    page.kpis.push(
        Kpi::new(
            "To place",
            cbs.build.as_ref().map_or(0, |b| b.stock.len()).to_string(),
        )
        .sub("modules"),
    );
    if let Some((e, at)) = cbs.error {
        page.notice = Some(format!("Last refusal {}: {e:?}", ago(at, now)));
    }
    let module = |m: &crate::game::cbs::Module| {
        let mut it = Item::new(m.item, format!("{:?}", m.kind)).sub(m.owner.clone());
        it.level = Some(format!("L{}", m.level));
        it.bar = Some(hull(i64::from(m.hp), i64::from(m.hp_max)));
        it.meta.push((
            "HP".into(),
            format!(
                "{} / {}",
                thousands(i64::from(m.hp)),
                thousands(i64::from(m.hp_max))
            ),
        ));
        it
    };
    for status in cbs.status.values() {
        let word = if status.shielded { "Shielded" } else { "Open" };
        let mut s = Section::new(
            &status.name,
            cards(5),
            status.modules.iter().map(module).collect(),
            "No modules",
        );
        s.count = Some(format!("{word} · {}", left(status.secs_left(now))));
        page.sections.push(s);
    }
    if let Some(b) = &cbs.build {
        page.sections.push(
            Section::new(
                "Asteroid",
                cards(5),
                b.placed.iter().map(module).collect(),
                "Nothing placed",
            )
            .count(b.placed.len()),
        );
        page.sections.push(
            Section::new(
                "In stock",
                cards(5),
                b.stock.iter().map(module).collect(),
                "None in stock",
            )
            .count(b.stock.len()),
        );
    }
    if page.sections.is_empty() {
        page.waiting = wait(
            "No station seen yet · fly to a clan station or an asteroid",
            None,
        );
    }
}

pub(super) fn starmap(page: &mut WindowPage, world: &World, now: Ms) {
    let list = &world.cbs.starmap;
    page.actions
        .push(plain("Refresh clan list", ClanAction::Stations));
    let fitted = world.amount(crate::game::jump_cpu::JUMP_CPU) > 0
        || world.menu.contains_key(crate::game::jump_cpu::JUMP_CPU);
    page.kpis.push(if fitted {
        Kpi::new("Jump CPU", "Fitted")
    } else {
        Kpi::new("Jump CPU", "None").tone(Tone::Mute)
    });
    let Some(at) = world.cbs.starmap_at else {
        page.waiting = wait(
            "Reading the station list…",
            Some(primary("Refresh clan list", ClanAction::Stations)),
        );
        return;
    };
    page.age = age("list", at, now);
    let ours = list.iter().filter(|e| e.standing == Standing::Own).count();
    page.kpis
        .push(Kpi::new("Stations", list.len().to_string()).sub(format!("· {ours} ours")));
    if let Some((_, news)) = &world.jump_cpu {
        page.kpis.push(Kpi::new("CPU says", news.join(" ")));
    }
    let standing = |s: Standing| match s {
        Standing::Asteroid => ("Free", Tone::None),
        Standing::Own => ("Ours", Tone::Ok),
        Standing::Hostile => ("Enemy", Tone::Bad),
        Standing::Neutral => ("Neutral", Tone::Mute),
    };
    let mut maps: BTreeMap<u32, Standing> = BTreeMap::new();
    for e in list {
        // A map shows its most telling standing: ours, then enemy, then free.
        let rank = |s: &Standing| match s {
            Standing::Own => 0,
            Standing::Hostile => 1,
            Standing::Asteroid => 2,
            Standing::Neutral => 3,
        };
        let entry = maps.entry(e.map).or_insert(e.standing);
        if rank(&e.standing) < rank(entry) {
            *entry = e.standing;
        }
    }
    page.kpis.push(Kpi {
        value: None,
        wide: true,
        chips: (maps.iter())
            .map(|(map, s)| {
                let here = world.map_id == Some(*map);
                chip(
                    if here {
                        format!("{} ◉", map_name(*map))
                    } else {
                        map_name(*map)
                    },
                    if here { Tone::Run } else { standing(*s).1 },
                )
            })
            .collect(),
        ..Kpi::new("Maps", "")
    });
    let rows = (list.iter())
        .map(|e| {
            let (word, tone) = standing(e.standing);
            Item::new(format!("{}|{}", e.map, e.name), e.name.clone())
                .cells(vec![
                    Cell::text(e.name.clone()),
                    Cell::text(map_name(e.map)),
                    Cell::text(word).tone(tone).chip(),
                    if e.clan.is_empty() {
                        Cell::text("–").tone(Tone::Mute)
                    } else {
                        Cell::text(e.clan.clone())
                    },
                ])
                .act(
                    plain("Jump", ClientAction::StarmapJump { map: e.map })
                        .off((world.map_id == Some(e.map)).then_some("You're here")),
                )
        })
        .collect();
    page.sections.push(Section::new(
        "Stations and asteroids",
        table(&[
            ("Asteroid", false),
            ("Map", false),
            ("Status", false),
            ("Clan", false),
        ]),
        rows,
        "No stations listed",
    ));
}
