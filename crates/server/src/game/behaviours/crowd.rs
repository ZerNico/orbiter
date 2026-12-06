//! Crowd Avoidance: enough ships close by (NPCs, enemies, maybe allies), and the hero
//! moves away from the nearest of them, as far as the radius and 1500 more, until it gets
//! there, the crowd thins out, the map changes or 20 s pass. Never mid-collect, nor by a portal
//! or a battle station.

use crate::api::{Profile, ShipKind};
use crate::game::bot::Orders;
use crate::game::geometry::{Nearest, along, distance};
use crate::game::world::{Ms, World};

const BY_PORTAL: f64 = 500.0;
const BY_STATION: f64 = 1000.0;
const AWAY: f64 = 1500.0;
const ARRIVED: f64 = 200.0;
const GIVE_UP: Ms = 20_000;
const MAP_MARGIN: i32 = 300;
/// The collector beam and booty timer modifiers: the hero is collecting.
const COLLECTING: [i16; 2] = [90, 72];

#[derive(Default)]
pub struct CrowdAvoidance {
    flee: Option<Flee>,
}

/// A move away from something: to a point past it, until there, the map changes or it's given up
/// ([`GIVE_UP`]). Avoid NPCs moves away the same way.
pub(crate) struct Flee {
    pub to: (i32, i32),
    map: Option<u32>,
    since: Ms,
}

impl Flee {
    /// Away from `threat`, `reach` off it, kept within the map.
    pub(crate) fn away(
        world: &World,
        threat: (i32, i32),
        here: (i32, i32),
        reach: f64,
        now: Ms,
    ) -> Self {
        let (w, h) = world.size();
        let away = along(threat, here, reach);
        Self {
            to: (
                away.0.clamp(MAP_MARGIN, w - MAP_MARGIN),
                away.1.clamp(MAP_MARGIN, h - MAP_MARGIN),
            ),
            map: world.map_id,
            since: now,
        }
    }

    /// Still under way: on the same map, not there yet, not given up.
    pub(crate) fn going(&self, world: &World, here: (i32, i32), now: Ms) -> bool {
        world.map_id == self.map
            && distance(here, self.to) > ARRIVED
            && now.saturating_sub(self.since) <= GIVE_UP
    }
}

impl CrowdAvoidance {
    /// After the module: `true` while it moves the hero away (its move replaces the module's).
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        let settings = &profile.behaviours.crowd;
        let Some(hero) = &world.hero else {
            return false;
        };
        let collecting = (world.effects.get(&hero.user_id))
            .is_some_and(|on| COLLECTING.iter().any(|m| on.contains(m)));
        if !settings.enabled
            || collecting
            || !(settings.npcs || settings.enemies || settings.allies)
        {
            self.flee = None;
            return false;
        }
        let here = hero.motion.at(now);
        let members = world.group.as_ref().map(|g| &g.members);
        let in_group = |id: i32| members.is_some_and(|m| m.contains_key(&id));
        let counted = |reach: f64| {
            (world.ships.values())
                .filter(|s| distance(here, s.motion.at(now)) <= reach)
                // An enemy, or blacklisted (Anti Push's offender), not in the group; an ally
                // neither, of the hero's own clan or in the group.
                .filter(|s| {
                    let blacklisted = world.blacklisted.contains_key(&s.user_id);
                    let own_clan = hero.clan_id != 0 && s.clan_id == hero.clan_id;
                    match s.kind(hero.faction) {
                        ShipKind::Npc => settings.npcs,
                        ShipKind::Enemy => settings.enemies && !in_group(s.user_id),
                        ShipKind::Ally if blacklisted => settings.enemies && !in_group(s.user_id),
                        ShipKind::Ally => settings.allies && (in_group(s.user_id) || own_clan),
                        // Ships are never the hero's P.E.T.
                        ShipKind::Pet => false,
                    }
                })
                .collect::<Vec<_>>()
        };
        let radius = f64::from(settings.radius);
        let count = settings.count as usize;
        if let Some(flee) = &self.flee {
            if flee.going(world, here, now) && counted(radius + AWAY).len() >= count {
                orders.move_to = Some(flee.to);
                return true;
            }
            self.flee = None;
        }
        let crowd = counted(radius);
        if crowd.len() < count {
            return false;
        }
        let by_portal = (world.portals.values()).any(|p| distance(here, (p.x, p.y)) <= BY_PORTAL);
        let by_station = (world.stations.values())
            .any(|s| s.kind == "battlestation" && distance(here, (s.x, s.y)) <= BY_STATION);
        if by_portal || by_station {
            return false;
        }
        let Some(nearest) = crowd.iter().map(|s| s.motion.at(now)).nearest(here, |&p| p) else {
            return false;
        };
        let flee = Flee::away(world, nearest, here, radius + AWAY, now);
        tracing::info!("crowd: {} ships within {radius}, moving away", crowd.len());
        orders.move_to = Some(flee.to);
        self.flee = Some(flee);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{ShipCreateCommand, ShipInitializationCommand};

    #[test]
    fn five_npcs_close_by_and_the_hero_moves_away() {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 5,
            factionId: 1,
            x: 5000,
            y: 5000,
            ..Default::default()
        });
        let mut profile = Profile::default();
        profile.behaviours.crowd.enabled = true;
        let mut crowd = CrowdAvoidance::default();
        let npc = |world: &mut World, id: i32| {
            spawn(
                world,
                ShipCreateCommand {
                    userId: id,
                    npc: true,
                    x: 5100 + id,
                    y: 5000,
                    ..Default::default()
                },
            );
        };
        for id in 1..=4 {
            npc(&mut world, id);
        }
        let mut orders = Orders::default();
        assert!(!crowd.tick(&world, &profile, 0, &mut orders));
        npc(&mut world, 5);
        let mut orders = Orders::default();
        assert!(crowd.tick(&world, &profile, 0, &mut orders));
        // Away from the nearest (east of the hero): west, 1800 from it.
        assert_eq!(orders.move_to, Some((5101 - 1800, 5000)));
        // Given up after 20 s.
        assert!(crowd.tick(&world, &profile, 10_000, &mut Orders::default()));
    }

    /// A blacklisted player counts as an enemy, an ally only of the
    /// hero's own clan or group.
    #[test]
    fn a_blacklisted_player_is_an_enemy_and_allies_are_the_own_clan() {
        let mut world = with_hero(ShipInitializationCommand {
            mapId: 5,
            factionId: 1,
            clanId: 7,
            x: 5000,
            y: 5000,
            ..Default::default()
        });
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 2,
                factionId: 1,
                clanId: 7,
                x: 5100,
                y: 5000,
                ..Default::default()
            },
        );
        let mut profile = Profile::default();
        profile.behaviours.crowd.enabled = true;
        profile.behaviours.crowd.count = 1;
        profile.behaviours.crowd.npcs = false;
        let tick = |world: &World, profile: &Profile| {
            CrowdAvoidance::default().tick(world, profile, 0, &mut Orders::default())
        };
        assert!(!tick(&world, &profile));
        profile.behaviours.crowd.allies = true;
        assert!(tick(&world, &profile));
        profile.behaviours.crowd.allies = false;
        world.blacklisted.insert(2, 60_000);
        assert!(tick(&world, &profile));
    }
}
