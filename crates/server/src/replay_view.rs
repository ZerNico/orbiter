//! A death replay read for the replay window: the
//! recording's frames go into a [`World`] as they came, and each second the map is taken down
//! as the map view draws it; the hero's death, kills, the first hit after a quiet spell, map
//! changes and captchas become the timeline's marks; the packets are listed by name (one's
//! fields on demand, [`packet`]) and the log lines put on the same clock.

use orbiter_protocol::Message;

use crate::api::{
    GameView, ReplayEvent, ReplayEventKind, ReplayFrame, ReplayLogLine, ReplayScene, ReplayView,
};
use crate::game::world::World;
use crate::replay::{WINDOW_MS, frames};

/// The map is taken down this often.
const FRAME_MS: u32 = 1000;
/// A hit on the hero after this long without one marks the timeline "attacked".
const QUIET_MS: u32 = 10_000;
/// A packet's name, or `? <id>` for one this protocol can't read.
fn name(body: &[u8]) -> (Option<Message>, String) {
    match Message::decode(body) {
        Ok(message) => {
            let name = message.name().to_owned();
            (Some(message), name)
        }
        Err(_) => {
            let id = body
                .get(..2)
                .map_or(0, |b| u16::from_be_bytes([b[0], b[1]]));
            (None, format!("? {id}"))
        }
    }
}

/// The replay of a recording saved at `saved_unix_ms` (its last frame), with its log's text.
pub fn read(bytes: &[u8], log: &str, saved_unix_ms: u64) -> Result<ReplayView, String> {
    let frames = frames(bytes)?;
    let end = frames.last().map_or(0, |f| f.0);
    let first = frames.first().map_or(0, |f| f.0);
    let start = first.max(end.saturating_sub(WINDOW_MS));
    let wall_start = saved_unix_ms.saturating_sub(u64::from(end));

    let mut world = World::default();
    let mut view = ReplayView {
        wall_start,
        start,
        end,
        frames: Vec::new(),
        scenes: Vec::new(),
        events: Vec::new(),
        names: Vec::new(),
        packets: Vec::new(),
        first_packet: 0,
        log: log_lines(log, saved_unix_ms, wall_start),
    };
    let mut names = std::collections::HashMap::new();
    let mut next_frame = start;
    let mut last_hit: Option<u32> = None;
    for (n, &(at, body)) in frames.iter().enumerate() {
        // The map as it was before this frame changed it.
        while next_frame < at && next_frame <= end {
            take_frame(&world, next_frame, &mut view);
            next_frame += FRAME_MS;
        }
        let (message, packet) = name(body);
        if at >= start {
            if view.packets.is_empty() {
                view.first_packet = n as u32;
            }
            let next = names.len() as u32;
            let index = *names.entry(packet.clone()).or_insert_with(|| {
                view.names.push(packet);
                next
            });
            view.packets.push((at, index));
        }
        let Some(message) = message else { continue };
        // The bot's own move: the hero flies as it did live.
        if let Message::MoveRequest(m) = &message {
            world.move_hero_out(m.targetX, m.targetY, u64::from(at));
            continue;
        }
        let before = Before::of(&world);
        let event = marks_before(&world, &message, at, &mut last_hit);
        world.apply(&message, u64::from(at));
        if at < start {
            continue;
        }
        view.events.extend(event);
        view.events.extend(marks_after(&world, &before, at));
    }
    take_frame(&world, end, &mut view);
    // The killer comes after the hero's destruction, on the kill screen.
    if let (Some(death), Some(mark)) = (
        &world.death,
        (view.events.iter_mut()).rfind(|e| e.kind == ReplayEventKind::Death),
    ) && !death.killer.is_empty()
    {
        mark.text = format!("Destroyed by {}", death.killer);
    }
    Ok(view)
}

/// What the marks after a message compare with.
struct Before {
    map: Option<u32>,
    dead: bool,
    captcha: bool,
}

impl Before {
    fn of(world: &World) -> Self {
        Before {
            map: world.map_id,
            dead: world.death.is_some(),
            captcha: world.captcha.is_some(),
        }
    }
}

/// Marks only seen before `message` changes the world: a kill (the ship goes) and a hit.
fn marks_before(
    world: &World,
    message: &Message,
    at: u32,
    last_hit: &mut Option<u32>,
) -> Option<ReplayEvent> {
    let hero = world.hero.as_ref()?.user_id;
    match message {
        Message::ShipDestroyedCommand(d) if d.destroyedUserId != hero => {
            let ship = world.ships.get(&d.destroyedUserId)?;
            (ship.hero_hits > 0).then(|| ReplayEvent {
                at,
                kind: ReplayEventKind::Kill,
                text: format!("Killed {}", ship.name),
            })
        }
        Message::AttackHitCommand(hit) if hit.victimId == hero && hit.attackerId != hero => {
            let quiet = last_hit.is_none_or(|last| at.saturating_sub(last) >= QUIET_MS);
            *last_hit = Some(at);
            quiet.then(|| ReplayEvent {
                at,
                kind: ReplayEventKind::Attacked,
                text: match world.ships.get(&hit.attackerId) {
                    Some(ship) => format!("Attacked by {}", ship.name),
                    None => "Attacked".into(),
                },
            })
        }
        _ => None,
    }
}

/// Marks of what a message changed: a death, a map, a captcha.
fn marks_after(world: &World, before: &Before, at: u32) -> Vec<ReplayEvent> {
    let mut marks = Vec::new();
    let mut mark = |kind, text: String| marks.push(ReplayEvent { at, kind, text });
    if world.death.is_some() && !before.dead {
        mark(ReplayEventKind::Death, "Destroyed".into());
    }
    if let Some(map) = world.map_id
        && before.map.is_some_and(|m| m != map)
    {
        mark(ReplayEventKind::Map, crate::game::world::map_name(map));
    }
    if world.captcha.is_some() && !before.captcha {
        mark(ReplayEventKind::Captcha, "Captcha".into());
    }
    marks
}

/// Takes the map down at `at`, its scene shared with the frame before if that's the same.
fn take_frame(world: &World, at: u32, view: &mut ReplayView) {
    let Some(game) = world.view(u64::from(at)) else {
        return;
    };
    let GameView {
        map_id,
        map_name,
        map_width,
        map_height,
        x,
        y,
        target,
        arrives_in,
        hitpoints,
        hitpoints_max,
        shield,
        shield_max,
        focus,
        ships,
        entities,
        portals,
        stations,
        zones,
        ..
    } = game;
    let scene = ReplayScene {
        entities,
        portals,
        stations,
        zones,
    };
    if view.scenes.last() != Some(&scene) {
        view.scenes.push(scene);
    }
    view.frames.push(ReplayFrame {
        at,
        scene: view.scenes.len() as u32 - 1,
        map_id,
        map_name,
        map_width,
        map_height,
        x,
        y,
        target,
        arrives_in,
        hitpoints,
        hitpoints_max,
        shield,
        shield_max,
        focus,
        ships,
    });
}

/// The log's lines on the replay's clock: each line's `HH:MM:SS.mmm` (UTC) is put on the day
/// the replay was saved, the line before midnight on the day before. A line without a time
/// goes with the line before it.
fn log_lines(log: &str, saved_unix_ms: u64, wall_start: u64) -> Vec<ReplayLogLine> {
    const DAY: u64 = 86_400_000;
    let saved_day = saved_unix_ms / DAY * DAY;
    let mut at = 0;
    (log.lines())
        .filter(|line| !line.is_empty())
        .map(|line| {
            if let Some(of_day) = time_of_day(line) {
                let mut wall = saved_day + of_day;
                if wall > saved_unix_ms + 60_000 {
                    wall -= DAY;
                }
                at = u32::try_from(wall.saturating_sub(wall_start)).unwrap_or(u32::MAX);
            }
            ReplayLogLine {
                at,
                text: line.to_owned(),
            }
        })
        .collect()
}

/// `12:34:56.789 …`'s milliseconds of the day.
fn time_of_day(line: &str) -> Option<u64> {
    let t = line.get(..12)?.as_bytes();
    if t[2] != b':' || t[5] != b':' || t[8] != b'.' {
        return None;
    }
    let n = |r: std::ops::Range<usize>| std::str::from_utf8(&t[r]).ok()?.parse::<u64>().ok();
    Some(((n(0..2)? * 60 + n(3..5)?) * 60 + n(6..8)?) * 1000 + n(9..12)?)
}

/// The recording's `n`th packet: its name, size and fields, for the packet pane.
pub fn packet(bytes: &[u8], n: usize) -> Option<String> {
    let frames = frames(bytes).ok()?;
    let &(_, body) = frames.get(n)?;
    let (message, name) = name(body);
    Some(match message {
        Some(message) => format!("{name}  ({} bytes)\n{message:#?}", body.len()),
        None => format!("{name}  ({} bytes)\n{body:02x?}", body.len()),
    })
}

#[cfg(test)]
mod tests {
    use orbiter_protocol::*;

    use super::*;

    fn ship(id: i32, name: &str, npc: bool, x: i32, y: i32) -> Message {
        Message::ShipCreateCommand(ShipCreateCommand {
            userId: id,
            userName: name.into(),
            typeId: "ship".into(),
            npc,
            x,
            y,
            factionId: 2,
            ..Default::default()
        })
    }

    fn hit(attacker: i32, victim: i32) -> Message {
        Message::AttackHitCommand(AttackHitCommand {
            attackerId: attacker,
            victimId: victim,
            damage: 1000,
            victimHitpoints: 50_000,
            ..Default::default()
        })
    }

    fn destroyed(id: i32) -> Message {
        Message::ShipDestroyedCommand(ShipDestroyedCommand {
            destroyedUserId: id,
            ..Default::default()
        })
    }

    /// A death as the ring keeps it: the opening, then twelve minutes on the map, the last of
    /// them a fight, written by the same writer as a death replay.
    fn recording() -> Vec<u8> {
        let hero = Message::ShipInitializationCommand(ShipInitializationCommand {
            userId: 7,
            userName: "Hero".into(),
            typeId: "ship_aegis".into(),
            mapId: 1,
            factionId: 1,
            x: 1000,
            y: 1000,
            hitPoints: 100_000,
            hitMax: 200_000,
            ..Default::default()
        });
        let mut messages = vec![
            (0, hero.clone()),
            (100, ship(20, "-=[ Streuner ]=-", true, 1500, 1000)),
        ];
        // The window: from 2:00 on.
        messages.push((
            125_000,
            Message::ShipInitializationCommand(ShipInitializationCommand {
                mapId: 2,
                ..match hero {
                    Message::ShipInitializationCommand(h) => h,
                    _ => unreachable!(),
                }
            }),
        ));
        messages.extend([
            (130_000, ship(21, "-=[ Lordakia ]=-", true, 2000, 1000)),
            (131_000, hit(7, 21)),
            (132_000, destroyed(21)),
            (140_000, ship(22, "Raider", false, 3000, 1000)),
            (141_000, hit(22, 7)),
            (145_000, hit(22, 7)),
            (160_000, hit(22, 7)),
            (170_000, destroyed(7)),
        ]);
        let bodies: Vec<(u32, Vec<u8>)> = (messages.into_iter())
            .map(|(at, m)| (at, m.encode()))
            .chain([(171_000, vec![0xff, 0xfe, 1])])
            .collect();
        let frames: Vec<(u32, &[u8])> = bodies.iter().map(|(a, b)| (*a, b.as_slice())).collect();
        let dir = crate::store::TestDir::new();
        let path = crate::replay::save_death(&dir, "a1", 1_700_000_000, &frames, &[]).unwrap();
        std::fs::read(&path).unwrap()
    }

    #[test]
    fn a_saved_death_reads_as_a_replay() {
        let bytes = recording();
        let saved = 1_700_000_000_000;
        let log = "22:12:10.000  INFO Flying\n22:13:20.000  WARN Destroyed\n  more of it\n";
        let view = read(&bytes, log, saved).unwrap();

        // The last ten minutes of the 171 s, all of it.
        assert_eq!((view.start, view.end), (0, 171_000));
        assert_eq!(view.wall_start, saved - 171_000);
        assert_eq!(view.packets.len(), 12);
        assert_eq!(
            view.names[view.packets[0].1 as usize],
            "ShipInitializationCommand"
        );
        assert_eq!(view.names[view.packets[11].1 as usize], "? 65534");

        let marks: Vec<_> = (view.events.iter())
            .map(|e| (e.at, e.kind, e.text.as_str()))
            .collect();
        assert_eq!(
            marks,
            [
                (125_000, ReplayEventKind::Map, "1-2"),
                (132_000, ReplayEventKind::Kill, "Killed -=[ Lordakia ]=-"),
                (141_000, ReplayEventKind::Attacked, "Attacked by Raider"),
                // 145 s is within the quiet spell; 160 s is past it.
                (160_000, ReplayEventKind::Attacked, "Attacked by Raider"),
                (170_000, ReplayEventKind::Death, "Destroyed"),
            ]
        );

        // A frame a second, and one at the end.
        assert_eq!(view.frames.len(), 172);
        let at_135 = &view.frames[135];
        assert_eq!((at_135.at, at_135.map_id, at_135.x), (135_000, 2, 1000));
        assert!(
            at_135.ships.is_empty(),
            "the Streuner left with the map, the Lordakia died"
        );
        let first = |frame: &ReplayFrame| frame.ships.values().next().unwrap().name.clone();
        assert_eq!(first(&view.frames[131]), "-=[ Lordakia ]=-");
        let at_150 = &view.frames[150];
        assert_eq!(first(at_150), "Raider");
        assert!(view.frames[171].hitpoints == 0);
        // Scenes are shared while nothing but ships changes.
        assert!(view.scenes.len() < 5, "{}", view.scenes.len());

        // The log on the same clock: saved at 22:13:20 UTC.
        assert_eq!(view.log[0].at, 171_000 - 70_000);
        assert_eq!(view.log[1].at, 171_000);
        assert_eq!(view.log[2].at, 171_000);
    }

    #[test]
    fn the_hero_flies_where_the_bot_sent_it() {
        let hero = Message::ShipInitializationCommand(ShipInitializationCommand {
            userId: 7,
            mapId: 1,
            x: 1000,
            y: 1000,
            speed: 300,
            hitPoints: 100_000,
            hitMax: 100_000,
            ..Default::default()
        });
        let sent = Message::MoveRequest(MoveRequest {
            positionX: 1000,
            positionY: 1000,
            targetX: 4000,
            targetY: 1000,
        });
        let bodies = [
            (0, hero.encode()),
            (1000, sent.encode()),
            (6000, vec![0, 0]),
        ];
        let frames: Vec<(u32, &[u8])> = bodies.iter().map(|(a, b)| (*a, b.as_slice())).collect();
        let mut bytes = Vec::new();
        crate::replay::write_recording(&mut bytes, &frames).unwrap();
        let view = read(&bytes, "", 6000).unwrap();
        let at_3 = &view.frames[3];
        assert_eq!((at_3.at, at_3.x, at_3.y), (3000, 1600, 1000));
        assert_eq!(at_3.target, Some(crate::api::MapPoint { x: 4000, y: 1000 }));
    }

    #[test]
    fn a_long_session_shows_its_last_ten_minutes() {
        let frames = [(0, &b"\0\0"[..]), (700_000, b"\0\0"), (900_000, b"\0\0")];
        let mut bytes = Vec::new();
        crate::replay::write_recording(&mut bytes, &frames).unwrap();
        let view = read(&bytes, "", 1_000_000).unwrap();
        assert_eq!((view.start, view.end), (300_000, 900_000));
        assert_eq!(view.first_packet, 1);
        assert_eq!(view.packets.len(), 2);
    }

    #[test]
    fn a_packet_reads_with_its_fields() {
        let bytes = recording();
        let text = packet(&bytes, 3).unwrap();
        assert!(text.starts_with("ShipCreateCommand  ("), "{text}");
        assert!(text.contains("Lordakia"), "{text}");
        assert!(packet(&bytes, 99).is_none());
        assert!(read(b"nope", "", 0).is_err());
    }
}
