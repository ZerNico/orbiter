//! The N.O.V.A. page.

use orbiter_protocol::Message;

use super::parts::{cards, chip, fill, initials, menu, plain, primary, wait};
use crate::api::{Item, Kpi, NovaAction, Section, Tone, WindowPage};
use crate::game::bot::{NovaOrder, Orders};
use crate::game::fmt::{capital, thousands};
use crate::game::world::World;

pub(super) fn nova(page: &mut WindowPage, world: &World) {
    page.actions.push(plain("Refresh", NovaAction::Refresh));
    if world.nova.roster_at.is_none() {
        page.waiting = wait(
            "Reading the captains…",
            Some(primary("Refresh", NovaAction::Refresh)),
        );
        return;
    }
    if world.nova.captains.is_empty() {
        page.waiting = wait("No captains on this account", None);
        return;
    }
    let count = world.nova.captains.len() as i64;
    page.kpis.push(Kpi {
        hint: Some(format!("{count} / 30")),
        bar: Some(fill(count, 30, Tone::Run)),
        ..Kpi::new("Captains", count.to_string())
    });
    if let Some((e, max)) = world.nova.energy {
        page.kpis.push(Kpi {
            hint: Some(format!(
                "{} / {}",
                thousands(e.into()),
                thousands(max.into())
            )),
            bar: Some(fill(e.into(), max.into(), Tone::Run)),
            ..Kpi::new("Energy", thousands(e.into()))
        });
    }
    let active = world.nova.captains.get(&world.nova.equipped);
    page.kpis.push(Kpi {
        value: active.is_none().then(|| "none".into()),
        wide: true,
        chips: active.map_or_else(Vec::new, |c| {
            (c.perks.iter()).map(|p| chip(perk(p), Tone::Ok)).collect()
        }),
        ..Kpi::new("Active perks", "")
    });
    let mut list: Vec<(&i32, &crate::game::world::Captain)> = world.nova.captains.iter().collect();
    list.sort_by_key(|(id, _)| **id != world.nova.equipped);
    let rows = (list.into_iter())
        .map(|(id, c)| {
            let on = *id == world.nova.equipped;
            let mut it = Item::new(id, c.name.clone()).sub(format!(
                "Energy {} / {}",
                thousands(c.energy.into()),
                thousands(c.max_energy.into())
            ));
            it.initials = Some(initials(&c.name));
            it.meta = (c.perks.iter()).map(|p| (perk(p), level(p))).collect();
            it = if on {
                it.tone(Tone::Ok)
                    .chip("Equipped", Tone::Ok)
                    .act(plain("Unequip", NovaAction::Toggle { captain: *id }))
            } else {
                it.act(primary("Equip", NovaAction::Toggle { captain: *id }))
            };
            for (i, p) in c.perks.iter().enumerate().take(2) {
                if p.max_level > 0 {
                    it = it.act(
                        menu(
                            &format!("Upgrade perk {}", i + 1),
                            NovaAction::UpgradePerk {
                                captain: *id,
                                perk: i as i32,
                            },
                        )
                        .off((p.level >= p.max_level).then_some("At its max level")),
                    );
                }
            }
            it.act(
                menu("Dismiss", NovaAction::Dismiss { captain: *id })
                    .off(on.then_some("Unequip it first")),
            )
        })
        .collect();
    page.sections
        .push(Section::new("Captains", cards(4), rows, ""));
}

/// `Damage +8.0%`.
fn perk(p: &crate::game::world::Perk) -> String {
    format!(
        "{} +{:.1}%",
        capital(&p.kind.trim_start_matches("perk_").replace('_', " ")),
        p.bonus
    )
}

pub(super) fn level(p: &crate::game::world::Perk) -> String {
    if p.max_level > 0 {
        format!("Lv {}/{}", p.level, p.max_level)
    } else {
        String::new()
    }
}

fn captain(command: &str, id: i32) -> Message {
    Message::CaptainActionRequest(orbiter_protocol::CaptainActionRequest {
        command: command.into(),
        captainId: id,
        perkId: 0,
        upgradeLevel: 0,
    })
}

/// [`super::act_at`] for these actions.
pub(super) fn act(
    action: NovaAction,
    world: &mut World,
    orders: &mut Orders,
) -> Result<(), String> {
    use NovaAction as A;
    match action {
        A::Refresh => {
            orders.windows.push("nova");
            orders.nova = Some(NovaOrder::Roster);
            orders.requests.push(captain("getResources", 0));
        }
        A::Toggle { captain } => {
            if !world.nova.captains.contains_key(&captain) {
                return Err("Select a captain".into());
            }
            orders.nova = Some(NovaOrder::Toggle(captain));
        }
        A::Dismiss { captain: id } => {
            if id == world.nova.equipped {
                return Err("Unequip it first".into());
            }
            if !world.nova.captains.contains_key(&id) {
                return Err("Select a captain".into());
            }
            orders.requests.push(captain("dismissCaptain", id));
        }
        A::UpgradePerk { captain: id, perk } => {
            let c = world.nova.captains.get(&id).ok_or("Select a captain")?;
            let p = (usize::try_from(perk).ok())
                .and_then(|i| c.perks.get(i))
                .ok_or_else(|| format!("This captain has no perk {}", perk + 1))?;
            if p.level >= p.max_level {
                return Err("Perk already at its max level".into());
            }
            orders.requests.push(Message::CaptainActionRequest(
                orbiter_protocol::CaptainActionRequest {
                    command: "upgradePerk".into(),
                    captainId: id,
                    perkId: p.id,
                    upgradeLevel: p.level + 1,
                },
            ));
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::GameWindow;
    use crate::game::windows::testing::*;
    use crate::game::windows::{act, view};

    #[test]
    fn nova_upgrades_a_perk() {
        use crate::game::world::{Captain, Perk};
        let mut world = World::default();
        world.nova.captains.insert(
            7,
            Captain {
                name: "Ann".into(),
                energy: 1,
                max_energy: 2,
                perks: vec![
                    Perk {
                        id: 31,
                        level: 2,
                        max_level: 5,
                        ..Default::default()
                    },
                    Perk {
                        id: 32,
                        level: 5,
                        max_level: 5,
                        ..Default::default()
                    },
                ],
            },
        );
        let upgrade = |perk| NovaAction::UpgradePerk { captain: 7, perk };
        let extra = act(upgrade(0), &mut world).unwrap().requests;
        assert_eq!(
            extra,
            vec![Message::CaptainActionRequest(
                orbiter_protocol::CaptainActionRequest {
                    command: "upgradePerk".into(),
                    captainId: 7,
                    perkId: 31,
                    upgradeLevel: 3,
                }
            )]
        );
        assert_eq!(
            act(upgrade(1), &mut world).unwrap_err(),
            "Perk already at its max level"
        );
        assert_eq!(
            act(upgrade(2), &mut world).unwrap_err(),
            "This captain has no perk 3"
        );
    }

    #[test]
    fn nova_dismisses_only_a_captain_not_equipped() {
        let mut world = World::default();
        world.nova.captains.insert(
            7,
            crate::game::world::Captain {
                name: "Ann".into(),
                energy: 1,
                max_energy: 2,
                perks: vec![crate::game::world::Perk {
                    kind: "perk_hp".into(),
                    bonus: 5.0,
                    ..Default::default()
                }],
            },
        );
        world.nova.roster_at = Some(0);
        world.nova.equipped = 7;
        assert_eq!(
            act(NovaAction::Dismiss { captain: 7 }, &mut world).unwrap_err(),
            "Unequip it first"
        );
        world.nova.equipped = 0;
        let extra = act(NovaAction::Dismiss { captain: 7 }, &mut world)
            .unwrap()
            .requests;
        assert_eq!(extra, vec![captain("dismissCaptain", 7)]);
        let v = view(GameWindow::Nova, &world, None, &context(), 0);
        let ann = item(&v, "7");
        assert_eq!(ann.meta[0].0, "Hp +5.0%");
        assert_eq!(
            labels(ann),
            [("Equip".into(), None), ("Dismiss".into(), None)]
        );
        world.nova.equipped = 7;
        let v = view(GameWindow::Nova, &world, None, &context(), 0);
        assert_eq!(
            labels(item(&v, "7")),
            [
                ("Unequip".into(), None),
                ("Dismiss".into(), Some("Unequip it first".into()))
            ]
        );
    }
}
