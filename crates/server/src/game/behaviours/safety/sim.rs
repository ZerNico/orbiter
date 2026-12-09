//! Flee scenarios played through the safety on a simple kinematic map: 3-3's portals, the hero
//! flying where the safety (or else the module) sends it, enemies chasing at their speed, seen
//! only within the client's view, firing within their range and taking shield and hull at a
//! steady rate. Some are real flee episodes (positions and rates from their death replays), the
//! rest made up. `cargo test -p orbiter-server safety::sim -- --ignored --nocapture` prints the
//! table.

use super::*;
use crate::game::testing::with_hero;
use crate::game::world::Motion;
use orbiter_protocol::*;

/// 3-3's portals: to 2-4, 3-4 and 3-2.
const PORTALS: [(i32, i32); 3] = [(2000, 2000), (2000, 11500), (18500, 11500)];
/// How far the client shows other ships.
const VIEW: f64 = 2000.0;
/// A jump done this long after it's asked, still taking fire meanwhile.
const JUMP_TIME: Ms = 1500;
const STEP: Ms = 100;
const END: Ms = 90_000;

#[derive(Clone, Copy)]
enum Policy {
    /// Flies at the hero, holding 300 off.
    Chase,
    /// Stays where it is (and fires once the hero comes within range).
    Camp,
    /// Keeps `keep` off the hero until `dive`, then chases.
    Shadow { keep: f64, dive: Ms },
    /// Keeps 1000 off the hero until `dive`, then gets in front of it, 650 ahead on its way
    /// (as the hunter at 09:43 did, hovering between it and the portal).
    CutOff { dive: Ms },
}

#[derive(Clone, Copy)]
struct Foe {
    at: (f64, f64),
    speed: f64,
    policy: Policy,
}

struct Scenario {
    name: &'static str,
    hero: (f64, f64),
    speed: f64,
    /// Hull and shield together, and what one enemy in range takes a second.
    pool: f64,
    dps: f64,
    /// Where the module flies when the safety lets it.
    module_to: (f64, f64),
    foes: Vec<Foe>,
}

#[derive(Debug)]
struct Outcome {
    /// The places the safety headed for, in turn.
    places: Vec<(i32, i32)>,
    /// Through a portal at, or destroyed at.
    through: Option<Ms>,
    dead: Option<Ms>,
    /// Hull and shield left at the end, and where the hero ended.
    left: f64,
    end: (i32, i32),
}

fn rounded(p: (f64, f64)) -> (i32, i32) {
    (p.0.round() as i32, p.1.round() as i32)
}

fn step_towards(from: (f64, f64), to: (f64, f64), by: f64) -> (f64, f64) {
    let (dx, dy) = (to.0 - from.0, to.1 - from.1);
    let d = dx.hypot(dy);
    if d <= by || d == 0.0 {
        return to;
    }
    (from.0 + dx / d * by, from.1 + dy / d * by)
}

/// A step towards the spot `keep` off `hero` on the line from it.
fn keep_off(at: (f64, f64), hero: (f64, f64), keep: f64, by: f64) -> (f64, f64) {
    let d = (at.0 - hero.0).hypot(at.1 - hero.1).max(1.0);
    let k = keep / d;
    step_towards(
        at,
        (hero.0 + (at.0 - hero.0) * k, hero.1 + (at.1 - hero.1) * k),
        by,
    )
}

fn motion(from: (f64, f64), to: (f64, f64), speed: f64, now: Ms) -> Motion {
    let d = (to.0 - from.0).hypot(to.1 - from.1);
    Motion {
        from: rounded(from),
        to: rounded(to),
        start: now,
        duration: if d < 1.0 {
            0
        } else {
            (d / speed * 1000.0) as Ms
        },
    }
}

fn run(s: &Scenario) -> Outcome {
    let max = s.pool.round() as i64;
    let mut world = with_hero(ShipInitializationCommand {
        userId: 7,
        factionId: 1,
        x: s.hero.0 as i32,
        y: s.hero.1 as i32,
        speed: s.speed as i32,
        hitPoints: max,
        hitMax: max,
        ..Default::default()
    });
    for (id, &(x, y)) in PORTALS.iter().enumerate() {
        world.apply(
            &Message::JumpgateCreateCommand(JumpgateCreateCommand {
                gateId: id as i32 + 1,
                x,
                y,
                ..Default::default()
            }),
            0,
        );
    }
    let mut profile = Profile::default();
    profile.running.run_by_line_of_sight = true;
    profile.running.max_sight_distance = 4000;
    profile.running.stop_running_out_of_sight = true;
    let mut safety = Safety::new(1);
    let (mut hero, mut pool) = (s.hero, s.pool);
    let mut foes = s.foes.clone();
    // Where each was a step ago: what the client sees it fly.
    let mut was: Vec<(f64, f64)> = foes.iter().map(|f| f.at).collect();
    let mut target = s.module_to;
    let mut out = Outcome {
        places: Vec::new(),
        through: None,
        dead: None,
        left: 0.0,
        end: (0, 0),
    };
    let mut jump_at: Option<Ms> = None;
    let mut now = 0;
    while now < END {
        // The enemies the client shows, firing once within range.
        world.ships.clear();
        let mut firing = 0;
        for (i, f) in foes.iter().enumerate() {
            let d = (f.at.0 - hero.0).hypot(f.at.1 - hero.1);
            if d > VIEW {
                continue;
            }
            let id = 100 + i as i32;
            world.apply(
                &Message::ShipCreateCommand(ShipCreateCommand {
                    userId: id,
                    factionId: 2,
                    x: f.at.0 as i32,
                    y: f.at.1 as i32,
                    ..Default::default()
                }),
                now,
            );
            let ship = world.ships.get_mut(&id).unwrap();
            ship.motion = Motion {
                from: rounded(was[i]),
                to: rounded(f.at),
                start: now.saturating_sub(STEP),
                duration: STEP,
            };
            let diving = match f.policy {
                Policy::Shadow { dive, .. } | Policy::CutOff { dive } => now >= dive,
                _ => true,
            };
            if d <= ENEMY_RANGE && diving {
                ship.laser_target = Some(7);
                firing += 1;
            }
        }
        // The hero hit.
        pool -= s.dps * firing as f64 * STEP as f64 / 1000.0;
        if pool <= 0.0 {
            out.dead = Some(now);
            break;
        }
        if let Some(at) = jump_at
            && now >= at + JUMP_TIME
        {
            out.through = Some(now);
            out.left = pool;
            break;
        }
        {
            let h = world.hero.as_mut().unwrap();
            h.hitpoints = pool.round() as i64;
            h.motion = motion(hero, target, s.speed, now);
        }
        let mut orders = Orders::default();
        let free = safety.tick(&world, &profile, now, &mut orders);
        if let Some(p) = safety.place.as_ref().map(Place::at)
            && out.places.last() != Some(&p)
        {
            out.places.push(p);
        }
        if orders.jump && jump_at.is_none() {
            jump_at = Some(now);
        }
        if let Some(to) = orders.move_to {
            target = (f64::from(to.0), f64::from(to.1));
        } else if free {
            target = s.module_to;
        }
        if jump_at.is_none() {
            hero = step_towards(hero, target, s.speed * STEP as f64 / 1000.0);
        }
        was = foes.iter().map(|f| f.at).collect();
        for f in &mut foes {
            let by = f.speed * STEP as f64 / 1000.0;
            let d = (f.at.0 - hero.0).hypot(f.at.1 - hero.1);
            f.at = match f.policy {
                Policy::Camp => f.at,
                Policy::Shadow { keep, dive } if now < dive => keep_off(f.at, hero, keep, by),
                Policy::CutOff { dive } if now < dive => keep_off(f.at, hero, 1000.0, by),
                Policy::CutOff { .. } => {
                    let (dx, dy) = (target.0 - hero.0, target.1 - hero.1);
                    let len = dx.hypot(dy).max(1.0);
                    let ahead = (hero.0 + dx / len * 650.0, hero.1 + dy / len * 650.0);
                    step_towards(f.at, ahead, by)
                }
                _ if d <= 300.0 => f.at,
                _ => step_towards(f.at, hero, by),
            };
        }
        now += STEP;
    }
    if out.through.is_none() && out.dead.is_none() {
        out.left = pool;
    }
    out.end = rounded(hero);
    out
}

fn scenarios() -> Vec<Scenario> {
    vec![
        // a595672b7c 09:43: Lu (about 430/s) first seen 1.3k off, the hero (about 340/s)
        // heading for 2-4; once in range about 18k a second.
        Scenario {
            name: "a595 09:43 (real)",
            hero: (10250.0, 2706.0),
            speed: 340.0,
            pool: 398_000.0,
            dps: 18_000.0,
            module_to: (13225.0, 7208.0),
            foes: vec![Foe {
                at: (10528.0, 3993.0),
                speed: 430.0,
                policy: Policy::CutOff { dive: 10_000 },
            }],
        },
        // The same at 09:43:33, the hunter already between it and 2-4, the hull at 176k: where
        // the turning back and forth began.
        Scenario {
            name: "a595 09:43:33, hunter ahead (real)",
            hero: (3378.0, 2139.0),
            speed: 340.0,
            pool: 176_000.0,
            dps: 18_000.0,
            module_to: (13225.0, 7208.0),
            foes: vec![Foe {
                at: (2715.0, 2328.0),
                speed: 430.0,
                policy: Policy::CutOff { dive: 0 },
            }],
        },
        // a78626cdaf 09:45: about 470/s, first seen 1.8k off, the hero at 300/s; 426k gone in
        // 2 s.
        Scenario {
            name: "a786 09:45 (real)",
            hero: (15444.0, 11033.0),
            speed: 300.0,
            pool: 426_000.0,
            dps: 210_000.0,
            module_to: (15000.0, 10000.0),
            foes: vec![Foe {
                at: (16943.0, 10084.0),
                speed: 470.0,
                policy: Policy::Chase,
            }],
        },
        // 4794d1b3e3 09:16 (made up from its log): an enemy shadowing 1.5k off, not diving.
        Scenario {
            name: "4794 09:16 shadow (approx.)",
            hero: (9000.0, 6000.0),
            speed: 350.0,
            pool: 400_000.0,
            dps: 20_000.0,
            module_to: (9000.0, 6000.0),
            foes: vec![Foe {
                at: (9000.0, 4500.0),
                speed: 360.0,
                policy: Policy::Shadow {
                    keep: 1500.0,
                    dive: END,
                },
            }],
        },
        Scenario {
            name: "camper at the nearest portal",
            hero: (3800.0, 3200.0),
            speed: 350.0,
            pool: 400_000.0,
            dps: 20_000.0,
            module_to: (3800.0, 3200.0),
            foes: vec![Foe {
                at: (2300.0, 2300.0),
                speed: 400.0,
                policy: Policy::Camp,
            }],
        },
        Scenario {
            name: "faster enemy closing from behind",
            hero: (5000.0, 2800.0),
            speed: 350.0,
            pool: 400_000.0,
            dps: 20_000.0,
            module_to: (5000.0, 2800.0),
            foes: vec![Foe {
                at: (6600.0, 3500.0),
                speed: 450.0,
                policy: Policy::Chase,
            }],
        },
        Scenario {
            name: "out of view, then dives",
            hero: (6000.0, 4000.0),
            speed: 350.0,
            pool: 400_000.0,
            dps: 25_000.0,
            module_to: (6000.0, 4000.0),
            foes: vec![Foe {
                at: (7500.0, 4800.0),
                speed: 450.0,
                policy: Policy::Shadow {
                    keep: 2200.0,
                    dive: 15_000,
                },
            }],
        },
        Scenario {
            name: "two enemies, one ahead, one behind",
            hero: (5000.0, 3000.0),
            speed: 350.0,
            pool: 400_000.0,
            dps: 15_000.0,
            module_to: (5000.0, 3000.0),
            foes: vec![
                Foe {
                    at: (3600.0, 2500.0),
                    speed: 380.0,
                    policy: Policy::Chase,
                },
                Foe {
                    at: (6500.0, 3600.0),
                    speed: 420.0,
                    policy: Policy::Chase,
                },
            ],
        },
    ]
}

fn describe(o: &Outcome) -> String {
    let name = |p: &(i32, i32)| match PORTALS.iter().position(|q| q == p) {
        Some(0) => "2-4".to_owned(),
        Some(1) => "3-4".to_owned(),
        Some(2) => "3-2".to_owned(),
        _ => format!("{p:?}"),
    };
    let route: Vec<String> = o.places.iter().map(name).collect();
    let end = match (o.through, o.dead) {
        (Some(t), _) => format!(
            "through at {:.1}s, {:.0}k left",
            t as f64 / 1000.0,
            o.left / 1000.0
        ),
        (_, Some(t)) => format!("destroyed at {:.1}s", t as f64 / 1000.0),
        _ => match PORTALS.iter().position(|p| distance(*p, o.end) <= RADIUS) {
            Some(_) => format!("parked at a portal, {:.0}k left", o.left / 1000.0),
            None => format!("in space at {:?}, {:.0}k left", o.end, o.left / 1000.0),
        },
    };
    format!(
        "{} | {} switch(es) | {end}",
        route.join(" > "),
        o.places.len().saturating_sub(1)
    )
}

/// Prints every scenario's outcome.
#[test]
#[ignore]
fn table() {
    for s in scenarios() {
        println!("{:<36} {}", s.name, describe(&run(&s)));
    }
}

fn outcome(name: &str) -> Outcome {
    let all = scenarios();
    run(all.iter().find(|s| s.name == name).unwrap())
}

/// The death on 3-3 at 09:43: the faster hunter between it and 2-4, it ran on for 2-4 and got
/// through instead of turning for the far corner and back.
#[test]
fn a_faster_hunter_on_the_way_to_the_nearest_portal_is_outrun_to_it() {
    let o = outcome("a595 09:43:33, hunter ahead (real)");
    assert!(o.through.is_some(), "{}", describe(&o));
    assert_eq!(o.places, vec![PORTALS[0]], "{}", describe(&o));
}

/// An enemy keeping its distance never makes it switch more than once, nor back.
#[test]
fn a_shadowing_enemy_never_flips_the_way() {
    let o = outcome("4794 09:16 shadow (approx.)");
    assert!(o.places.len() <= 2, "{}", describe(&o));
    assert!(o.dead.is_none(), "{}", describe(&o));
}

/// Gone from view, it doesn't hand the ship back and get caught when the enemy dives in.
#[test]
fn an_enemy_stepping_out_of_view_and_diving_back_finds_it_gone() {
    let o = outcome("out of view, then dives");
    // Still at the portal when it dives (at 15 s), through at once.
    assert!(o.through.is_some_and(|t| t < 25_000), "{}", describe(&o));
}
