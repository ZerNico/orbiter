//! The P.E.T. page.

use super::parts::{cards, hull, initials, plain, primary, w, wait};
use crate::api::{Act, ActStyle, Fill, Item, Line, PetAction, Section, Timer, Tone, WindowPage};
use crate::game::behaviours::pet::PetOrder;
use crate::game::bot::Orders;
use crate::game::fmt::{capital, icon, thousands};
use crate::game::world::{Ms, World};

pub(super) fn pet(page: &mut WindowPage, world: &World, now: Ms) {
    use orbiter_protocol::PetGearType;
    let p = &world.pet;
    if !p.has_pet {
        page.waiting = wait("No P.E.T. on this ship", None);
        return;
    }
    let (state, tone) = if !p.repaired {
        ("Destroyed", Tone::Bad)
    } else if p.active {
        ("Out", Tone::Ok)
    } else {
        ("In the hangar", Tone::None)
    };
    let title = if p.name.is_empty() {
        "P.E.T.".to_owned()
    } else {
        p.name.clone()
    };
    let mut it = Item::new("pet", title).chip(state, tone);
    if !p.loot.is_empty() {
        it.icon = Some(icon(&p.loot));
    }
    if p.level > 0 {
        it.subtitle = Some(format!("Level {}", p.level));
    }
    if let Some((hp, max)) = p.hp {
        it.lines.push(Line {
            label: "HP".into(),
            fill: Some(hull(hp.into(), max.into())),
            ..Line::default()
        });
    }
    if let Some((s, max)) = p.shield {
        it.lines.push(Line {
            label: "Shield".into(),
            fill: Some(Fill {
                have: s.into(),
                need: max.into(),
                tone: Tone::Run,
            }),
            ..Line::default()
        });
    }
    if let Some(fuel) = p.fuel {
        it.lines.push(if p.fuel_max > 0 {
            Line {
                label: "Fuel".into(),
                fill: Some(Fill {
                    have: fuel,
                    need: p.fuel_max,
                    tone: if fuel * 4 < p.fuel_max {
                        Tone::Warn
                    } else {
                        Tone::Mute
                    },
                }),
                ..Line::default()
            }
        } else {
            Line {
                label: "Fuel".into(),
                text: Some(thousands(fuel)),
                ..Line::default()
            }
        });
    }
    it = it.act(if p.active {
        primary("Recall", PetAction::Recall)
    } else {
        primary("Launch", PetAction::Launch).off((!p.repaired).then_some("Repair it first"))
    });
    it = it.act(Act::new(
        "Repair",
        w(PetAction::Repair),
        if p.repaired {
            ActStyle::Plain
        } else {
            ActStyle::Go
        },
    ));
    it = it.act(plain("Buy fuel", PetAction::BuyFuel));
    page.sections.push(Section::new("", cards(2), vec![it], ""));
    let gear = |id: i16| {
        PetGearType::from_i16(id).map_or_else(
            |_| format!("Gear {id}"),
            |g| capital(&format!("{g:?}").to_lowercase().replace('_', " ")),
        )
    };
    let gears = (p.gears.iter())
        .map(|(id, usable)| {
            let mut g = Item::new(id, gear(*id));
            g.initials = Some(initials(&g.title));
            let cooldown = p.cooldowns.get(id).filter(|until| **until > now);
            if p.gear == Some(*id) {
                g = g.tone(Tone::Ok).chip("Active", Tone::Ok);
            } else if let Some(until) = cooldown {
                g.timer = Some(Timer {
                    left_s: ((until - now) / 1000) as i64,
                    total_s: None,
                });
            }
            g.faded = !*usable;
            if p.gear == Some(*id) {
                return g;
            }
            g.act(
                plain("Use", PetAction::Gear { gear: *id })
                    .off((!*usable).then_some("Not available")),
            )
        })
        .collect::<Vec<_>>();
    let count = gears.len();
    page.sections
        .push(Section::new("Gears", cards(0), gears, "No gears known yet").count(count));
}

pub(super) fn act(action: PetAction, orders: &mut Orders) {
    orders.pet.push(match action {
        PetAction::Launch => PetOrder::Launch,
        PetAction::Recall => PetOrder::PutAway,
        PetAction::Repair => PetOrder::Repair,
        PetAction::BuyFuel => PetOrder::BuyFuel,
        PetAction::Gear { gear } => PetOrder::Gear(gear),
    });
}
