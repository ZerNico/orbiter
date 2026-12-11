//! The death log: the hull and shield over the last ten seconds, and on each
//! death an entry of where, doing what, killed by whom, and who was around.

use std::collections::{BTreeMap, VecDeque};

use super::fmt::thousands;
use super::world::{Ms, World, killer_label, map_name};
use crate::api::ShipKind;
use crate::game::geometry::distance;

/// A sample a second, kept ten seconds.
const SAMPLE: Ms = 1000;
const HISTORY: Ms = 10_000;
/// Who counts as around (`RANGE`).
const RANGE: f64 = 2000.0;

/// What the bot was doing, for the entry.
pub struct Doing<'a> {
    pub module: &'a str,
    pub profile: &'a str,
}

#[derive(Default)]
pub struct DeathLog {
    samples: VecDeque<(Ms, i64, i32)>,
    /// Deaths this session.
    deaths: u32,
    /// The death last written, by when it came.
    seen: Option<Ms>,
}

impl DeathLog {
    /// Samples the hull; on a new death, gives its entry, without the time (the writer adds it).
    pub fn tick(&mut self, world: &World, doing: &Doing, now: Ms) -> Option<String> {
        let hero = world.hero.as_ref()?;
        // Once the kill screen says who: the hero's destruction comes first, nameless.
        if let Some(death) = &world.death
            && !death.options.is_empty()
            && self.seen != Some(death.at)
        {
            self.seen = Some(death.at);
            self.deaths += 1;
            let samples: Vec<_> = (self.samples.drain(..))
                .filter(|&(at, ..)| now.saturating_sub(at) <= HISTORY)
                .collect();
            let (x, y) = hero.motion.at(now);
            let mut map = world.map_id.map_or_else(|| "-".to_owned(), map_name);
            if let Some(wave) = world.gate_wave {
                map = format!("{map} (wave {wave})");
            }
            let config = world.config.map_or("-".to_owned(), |c| c.to_string());
            let formation = (world.formation.as_deref())
                .map_or("-", |f| f.trim_start_matches("drone_formation_"));
            let killer = killer_label(death.killer.trim(), &death.cause, true);
            let history: String = samples
                .iter()
                .map(|&(at, hp, shield)| {
                    let ago = (now.saturating_sub(at) as f64 / 1000.0).round();
                    format!(
                        "-{ago}s {}/{}, ",
                        thousands(hp),
                        thousands(i64::from(shield))
                    )
                })
                .collect();
            let history = if history.is_empty() {
                "(no samples) ".to_owned()
            } else {
                history
            };
            return Some(format!(
                "Death {} this session\n  Map: {map} at ({x}, {y})\n  Module: {} (running) | Profile: {}\n  Config: {config} | Formation: {formation}\n  Killed by: {killer}\n  HP/shield, last 10 s: {history}at death {}/{}\n  Enemies in range: {}",
                self.deaths,
                doing.module,
                doing.profile,
                thousands(hero.hitpoints),
                thousands(i64::from(hero.shield)),
                around(world, now),
            ));
        }
        if world.death.is_none()
            && hero.hitpoints_max > 0
            && self
                .samples
                .back()
                .is_none_or(|&(at, ..)| now >= at + SAMPLE)
        {
            self.samples.push_back((now, hero.hitpoints, hero.shield));
            while self
                .samples
                .front()
                .is_some_and(|&(at, ..)| now.saturating_sub(at) > HISTORY)
            {
                self.samples.pop_front();
            }
        }
        None
    }
}

/// The enemy players within range, nearest first, then the NPCs by name.
fn around(world: &World, now: Ms) -> String {
    let Some(hero) = &world.hero else {
        return "none".into();
    };
    let here = hero.motion.at(now);
    let mut near: Vec<_> = (world.ships.values())
        .map(|s| (s, distance(here, s.motion.at(now))))
        .filter(|&(s, d)| d <= RANGE && s.kind(hero.faction) != ShipKind::Ally)
        .collect();
    near.sort_by(|a, b| a.1.total_cmp(&b.1));
    let attacking = |s: &super::world::Ship| s.fires_at(hero.user_id);
    let mut parts: Vec<String> = (near.iter())
        .filter(|(s, _)| !s.npc)
        .map(|(s, d)| {
            let fire = if attacking(s) { " attacking" } else { "" };
            format!("{} {}{fire}", s.name, d.round())
        })
        .collect();
    // NPCs by name, nearest group first: how many, how many firing.
    let mut order = Vec::new();
    let mut npcs: BTreeMap<&str, (u32, u32)> = BTreeMap::new();
    for (s, _) in near.iter().filter(|(s, _)| s.npc) {
        let entry = npcs.entry(&s.name).or_insert_with(|| {
            order.push(s.name.as_str());
            (0, 0)
        });
        entry.0 += 1;
        entry.1 += u32::from(attacking(s));
    }
    for name in order {
        let (n, firing) = npcs[name];
        parts.push(match (n, firing) {
            (1, 1) => format!("{name} attacking"),
            (1, _) => name.to_owned(),
            (n, 0) => format!("{name} x{n}"),
            (n, k) => format!("{name} x{n} ({k} attacking)"),
        });
    }
    if parts.is_empty() {
        "none".into()
    } else {
        parts.join(", ")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{
        AttributeHitpointUpdateCommand, DestructionCause, DestructionTypeModule,
        KillScreenPostCommand, Message, ShipCreateCommand, ShipInitializationCommand,
    };

    #[test]
    fn a_death_is_written_once_with_what_led_to_it() {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 29,
            userId: 7,
            factionId: 1,
            x: 1000,
            y: 2000,
            hitPoints: 120_000,
            hitMax: 200_000,
            shield: 5000,
            shieldMax: 10_000,
            ..Default::default()
        });
        for (id, x) in [(10, 1100), (11, 1200)] {
            spawn(
                &mut world,
                ShipCreateCommand {
                    userId: id,
                    userName: "-=[ Kristallon ]=-".into(),
                    npc: true,
                    x,
                    y: 2000,
                    ..Default::default()
                },
            );
        }
        let doing = Doing {
            module: "NPC Killer",
            profile: "default",
        };
        let mut log = DeathLog::default();
        assert_eq!(log.tick(&world, &doing, 0), None);
        world.apply(
            &Message::AttributeHitpointUpdateCommand(AttributeHitpointUpdateCommand {
                hitpointsNow: 3000,
                hitpointsMax: 200_000,
            }),
            1000,
        );
        assert_eq!(log.tick(&world, &doing, 1000), None);
        world.apply(
            &Message::KillScreenPostCommand(KillScreenPostCommand {
                killerName: "-=[ Kristallon ]=-".into(),
                cause: Some(Box::new(DestructionTypeModule {
                    cause: DestructionCause::NPC,
                })),
                options: vec![Some(Box::new(orbiter_protocol::KillScreenOptionModule {
                    repairType: Some(Box::new(orbiter_protocol::KillScreenOptionTypeModule {
                        repairTypeValue: orbiter_protocol::OptionType::BASIC_REPAIR,
                    })),
                    affordableForPlayer: true,
                    ..Default::default()
                }))],
                ..Default::default()
            }),
            1500,
        );
        // On a gate's 3rd wave.
        world.gate_wave = Some(3);
        let entry = log.tick(&world, &doing, 1500).expect("an entry");
        assert_eq!(
            entry,
            "Death 1 this session\n  Map: 4-5 (wave 3) at (1000, 2000)\n  Module: NPC Killer (running) | Profile: default\n  Config: - | Formation: -\n  Killed by: -=[ Kristallon ]=- (NPC)\n  HP/shield, last 10 s: -2s 120,000/5,000, -1s 3,000/5,000, at death 0/5,000\n  Enemies in range: -=[ Kristallon ]=- x2"
        );
        assert_eq!(log.tick(&world, &doing, 2000), None);
    }
}
