//! PvP Defense: an enemy player opening fire on
//! the hero is fought back, the module set aside ("Taking over the module slot to fight back"), at
//! most once per Time between activations. With Switch ship config, it fights in the fight
//! config (the flee config at Use flee config below HP), in a formation it picks each tick from
//! both ships' shield and HP; it fires RSB, RB-214, x4 or LCB-10, DCR-250 and PLT-3030 in turn,
//! its items (ISH, Orcus' assimilate, Energy Leech, the Spectrum's ability, EMP, SMB, PLD-8)
//! under their HP or distance, at most one every 600 ms, sends the P.E.T. out on Guard or HP-Link,
//! and moves round the attacker, zig-zagging, or holding off it in DIAMOND. At Flee below HP it
//! runs straight away (an EMP and a cloak first, mines behind it) until nobody targets it, it is
//! 1500 away or 15 s have passed. It stands down after Stand down after seconds in which nobody
//! targets it and its damage doesn't land (never in the first 5 s), with the attacker gone (3 s
//! after the activation), beyond Maximum engage range while nobody targets it, or on a
//! galaxy-gate map with Skip galaxy gate maps. An attacker that kills the hero Anti-push deaths
//! times is ignored for Anti-push ignore time.

use std::collections::BTreeMap;

use crate::api::{
    Formation, MovementStyle, NpcFlag, NpcRow, Profile, PvpDefenseSettings, ShipMode,
};
use crate::game::behaviours::pet::gear;
use crate::game::bot::Orders;
use crate::game::geometry::{Nearest, along, distance};
use crate::game::items::{EMP, ISH, LCB, LEECH, ORCUS, PLD8, RSB, X4};
use crate::game::modules::npc_killer::{Fight, Host, row_for};
use crate::game::modules::{NpcKiller, npc_key};
use crate::game::pathfinder::obstacles;
use crate::game::rng::Rng;
use crate::game::world::{Hero, Ms, Ship, World, due, secs};

/// The attacker lost this soon after the activation: waited for.
const GRACE: Ms = 3000;
/// No stand-down this soon after the activation, nor beyond the engage range.
const SETTLE: Ms = 5000;
/// The stand-down counts once a second.
const COUNT_GAP: Ms = 1000;
/// The attacker's HP fell this recently: our damage lands.
const LANDING: Ms = 1500;
/// Between two items, two EMPs, two P.E.T. orders, two moves.
const ITEM_GAP: Ms = 600;
const EMP_GAP: Ms = 30_000;
const PET_GAP: Ms = 5000;
const MOVE_GAP: Ms = 500;
/// PLD-8 at most this often.
const PLD_GAP: Ms = 500;
/// DCR-250 and PLT-3030 swap this often.
const ROCKET_SWAP: Ms = 5000;
/// The hero's HP fell this recently: under fire.
const HURT: Ms = 3000;
/// The hero's shield fell this recently.
const SHIELD_FALLING: Ms = 2000;
const ISH_RANGE: f64 = 800.0;
const EMP_RANGE: f64 = 700.0;
/// A shield this strong counts as strong.
const STRONG: i32 = 50_000;
/// The zig-zag this far off the attacker.
const ZIG_ZAG: f64 = 450.0;
/// DIAMOND holds this far off the attacker, RSB usable or not.
const KITE_RSB: f64 = 400.0;
const KITE: f64 = 700.0;
/// Fleeing: this far straight away each step, a mine this often, WHEEL this close, done this far
/// or this long.
const FLEE_STEP: f64 = 1000.0;
const MINE_GAP: Ms = 4000;
const WHEEL_RANGE: f64 = 800.0;
const SAFE: f64 = 1500.0;
const FLEE_TIMEOUT: Ms = 15_000;
const RB: &str = "ammunition_laser_rb-214";
/// RB-214 only while more than this is left.
const RB_MIN: i64 = 1000;
const DCR: &str = "ammunition_specialammo_dcr-250";
const PLT: &str = "ammunition_rocket_plt-3030";
const SMB: &str = "equipment_extra_cpu_smb-01";
const SPECTRUM: &str = "ability_spectrum";
const SLM: &str = "ammunition_mine_slm-01";
const DDM: &str = "ammunition_mine_ddm-01";
const CLOAKS: [&str; 4] = [
    "equipment_extra_cpu_cl04k-xs",
    "equipment_extra_cpu_cl04k-m",
    "equipment_extra_cpu_cl04k-xl",
    "equipment_extra_cpu_cl04k",
];

/// A value tick to tick, and when it last fell.
#[derive(Default)]
struct Trend {
    last: Option<i64>,
    fell_at: Option<Ms>,
}

impl Trend {
    fn note(&mut self, value: i64, now: Ms) {
        if self.last.is_some_and(|was| value < was) {
            self.fell_at = Some(now);
        }
        self.last = Some(value);
    }

    fn fell(&self, now: Ms, within: Ms) -> bool {
        !due(self.fell_at, within, now)
    }
}

#[derive(Default)]
pub struct PvpDefense {
    killer: Option<NpcKiller>,
    /// Fighting this attacker, activated then; the last activation, for
    /// Time between activations.
    attacker: Option<i32>,
    since: Ms,
    activated_at: Option<Ms>,
    /// The stand-down's count, counted next then.
    counter: u32,
    next_count: Ms,
    /// Deaths by attacker, and attackers ignored until then.
    deaths: BTreeMap<i32, u32>,
    ignored: BTreeMap<i32, Ms>,
    seen_death: Option<Ms>,
    /// The last item, EMP, PLD-8, P.E.T. order.
    item_at: Option<Ms>,
    emp_at: Option<Ms>,
    pld_at: Option<Ms>,
    pet_at: Option<Ms>,
    /// The P.E.T. gear wanted while defending.
    gear: Option<i16>,
    /// On DCR-250 (else PLT-3030), since; none before the first.
    rocket: Option<(bool, Ms)>,
    /// The last move, where to, the orbit's angle, the zig-zag's side.
    moved_at: Option<Ms>,
    point: Option<(i32, i32)>,
    angle: f64,
    zig_left: bool,
    /// Fleeing since, cloaked or not, the last mine.
    fled_at: Option<Ms>,
    mine_at: Option<Ms>,
    /// The hero's HP and shield, the attacker's HP (and whose).
    hp: Trend,
    shield: Trend,
    foe: (i32, Trend),
    rng: Rng,
}

/// An enemy player firing at the hero, the nearest, that isn't ignored.
fn attacker(world: &World, hero: &Hero, ignored: &BTreeMap<i32, Ms>, now: Ms) -> Option<i32> {
    let here = hero.motion.at(now);
    (world.ships.values())
        .filter(|s| {
            !s.npc
                && s.fires_at(hero.user_id)
                && s.kind(hero.faction) == crate::api::ShipKind::Enemy
                && ignored.get(&s.user_id).is_none_or(|&until| now >= until)
        })
        .nearest(here, |s| s.motion.at(now))
        .map(|s| s.user_id)
}

/// Any player targets the hero.
fn targeted(world: &World, hero: &Hero) -> bool {
    (world.ships.values()).any(|s| !s.npc && s.fires_at(hero.user_id))
}

/// A share, 0 with no whole.
fn ratio(now: i64, max: i64) -> f64 {
    if max > 0 {
        now as f64 / max as f64
    } else {
        0.0
    }
}

/// The laser: RSB-75 while enough is left and it's ready, else RB-214 while plenty is left,
/// else x4 or LCB-10.
fn laser(world: &World, s: &PvpDefenseSettings) -> &'static str {
    let item = |id| world.menu.get(id);
    if s.use_rsb
        && item(RSB).is_some_and(|i| i.count >= i64::from(s.rsb_min.max(1)) && i.activatable)
    {
        RSB
    } else if item(RB).is_some_and(|i| i.count > RB_MIN) {
        RB
    } else if s.use_x4_ammo {
        X4
    } else {
        LCB
    }
}

impl PvpDefense {
    /// The P.E.T. gear it wants now, over the module's.
    pub fn pet_gear(&self) -> Option<i16> {
        self.attacker.and(self.gear)
    }

    /// Defending now (`state != IDLE`).
    pub fn active(&self) -> bool {
        self.attacker.is_some()
    }

    /// The P.E.T. sent out, whatever the page says, while fighting.
    pub fn pet_out(&self) -> bool {
        self.attacker.is_some() && self.fled_at.is_none()
    }

    /// A death while defending, counted against the attacker.
    pub fn note_death(&mut self, world: &World, profile: &Profile, now: Ms) {
        let s = &profile.behaviours.pvp_defense;
        let Some(death) = &world.death else { return };
        if self.seen_death == Some(death.at) {
            return;
        }
        self.seen_death = Some(death.at);
        if let Some(id) = self.attacker.take() {
            tracing::info!(
                "pvp defense: destroyed fighting {id} after {} ms",
                now.saturating_sub(self.since)
            );
            if s.enabled && s.anti_push {
                let deaths = self.deaths.entry(id).or_default();
                *deaths += 1;
                if *deaths >= s.anti_push_deaths.max(1) {
                    tracing::warn!(
                        "pvp defense: anti-push: ignoring {id} for {} s",
                        s.anti_push_ignore_s
                    );
                    self.ignored.insert(id, now + secs(s.anti_push_ignore_s));
                    self.deaths.remove(&id);
                }
            }
        }
    }

    /// Back to idle.
    fn stand_down(&mut self, why: &str) {
        if let Some(id) = self.attacker.take() {
            tracing::info!("pvp defense: standing down from {id}: {why}");
        }
        (self.fled_at, self.gear, self.rocket, self.point) = (None, None, None, None);
        self.counter = 0;
        if let Some(killer) = &mut self.killer {
            killer.aim(None);
        }
    }

    /// Fighting `id` from now: a random orbit angle and zig-zag side.
    fn activate(&mut self, id: i32, now: Ms) {
        if self.rng.unseeded() {
            self.rng = Rng::new(now.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        }
        (self.attacker, self.since, self.activated_at) = (Some(id), now, Some(now));
        (self.counter, self.next_count) = (0, now);
        (self.fled_at, self.rocket, self.point, self.moved_at) = (None, None, None, None);
        self.angle = self.rng.unit() * std::f64::consts::TAU;
        self.zig_left = self.rng.unit() < 0.5;
    }

    /// `true` while it has the ship (in the module slot).
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        let s = &profile.behaviours.pvp_defense;
        let Some(hero) = world
            .hero
            .as_ref()
            .filter(|_| s.enabled && world.death.is_none())
        else {
            self.stand_down("off or destroyed");
            return false;
        };
        if s.skip_gg_maps && world.in_galaxy_gate() {
            self.stand_down("standing down on a galaxy-gate map because SKIP_GG_MAPS is on");
            return false;
        }
        self.hp.note(hero.hitpoints, now);
        self.shield.note(hero.shield.into(), now);
        self.ignored.retain(|_, until| now < *until);
        if self.attacker.is_none() {
            let cooldown = secs(s.activation_cooldown_s);
            let Some(id) = attacker(world, hero, &self.ignored, now)
                .filter(|_| due(self.activated_at, cooldown, now))
            else {
                return false;
            };
            let name = world.ships.get(&id).map_or("", |s| s.name.as_str());
            tracing::info!(
                "pvp defense: fighting {name} ({id}), taking over the module slot to fight back"
            );
            self.activate(id, now);
        }
        if let Some(ship) = self.attacker.and_then(|id| world.ships.get(&id)) {
            if self.foe.0 != ship.user_id {
                self.foe = (ship.user_id, Trend::default());
            }
            if let Some((hull, _)) = ship.hull {
                self.foe.1.note(hull, now);
            }
        }
        let here = hero.motion.at(now);
        let hp = hero.hull_share() * 100.0;
        if hp <= f64::from(s.flee_hp_percent) {
            return self.flee(world, s, hero, now, orders);
        }
        if self.stand_down_due(world, hero, s, now) {
            self.stand_down("no attacks");
            return false;
        }
        // The attacker kept while in sight; a new one shooting us instead when it's gone.
        let id = match (self.attacker.filter(|id| world.ships.contains_key(id)))
            .or_else(|| attacker(world, hero, &self.ignored, now))
        {
            Some(id) => id,
            None if now < self.since + GRACE => return true,
            None => {
                self.stand_down("the attacker is gone");
                return false;
            }
        };
        self.attacker = Some(id);
        let there = world.ships[&id].motion.at(now);
        if now >= self.since + SETTLE
            && distance(here, there) > f64::from(s.max_engage_range)
            && !targeted(world, hero)
        {
            self.stand_down("beyond the maximum engage range");
            return false;
        }
        self.fight(world, profile, id, now, orders);
        true
    }

    /// Time to stand down: counted once a second from 5 s on, back to 0 while anyone
    /// targets the hero or our damage lands on the attacker within range.
    fn stand_down_due(
        &mut self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        now: Ms,
    ) -> bool {
        if now < self.next_count || now < self.since + SETTLE {
            return false;
        }
        self.next_count = now + COUNT_GAP;
        let here = hero.motion.at(now);
        let landing = (self.attacker.and_then(|id| world.ships.get(&id))).is_some_and(|ship| {
            self.foe.0 == ship.user_id
                && self.foe.1.fell(now, LANDING)
                && world.attacking == Some(ship.user_id)
                && distance(here, ship.motion.at(now)) < f64::from(s.max_engage_range)
        });
        if landing || targeted(world, hero) {
            self.counter = 0;
            return false;
        }
        self.counter += 1;
        self.counter >= s.stand_down_s
    }

    /// The formation, from both ships' shield and HP.
    fn formation(
        &self,
        hero: &Hero,
        s: &PvpDefenseSettings,
        foe: Option<&Ship>,
        now: Ms,
    ) -> Formation {
        let hp = hero.hull_share();
        let own = ratio(hero.shield.into(), hero.shield_max.into());
        let strong = hero.shield > STRONG;
        if hp <= f64::from(s.flee_hp_percent) / 100.0 {
            return Formation::Heart;
        }
        if hp <= f64::from(s.flee_mode_hp_percent) / 100.0 {
            return if own < 0.2 || hero.shield < STRONG {
                Formation::Heart
            } else {
                Formation::Diamond
            };
        }
        let Some(foe) = foe else {
            return Formation::Pincer;
        };
        let foe_shield = foe
            .shield
            .map_or(0.0, |(s, max)| ratio(s.into(), max.into()));
        let foe_hp = foe
            .hull
            .map_or(1.0, |(h, max)| if max > 0 { ratio(h, max) } else { 1.0 });
        if self.shield.fell(now, SHIELD_FALLING) && own > 0.3 {
            return if strong {
                Formation::Crab
            } else {
                Formation::Drill
            };
        }
        if foe_shield > 0.5 {
            Formation::Moth
        } else if foe_shield < 0.15 && foe_hp < 0.8 {
            Formation::Drill
        } else if own < 0.35 {
            if hp > foe_hp || !strong {
                Formation::Drill
            } else {
                Formation::Diamond
            }
        } else if own > 0.6 && strong && hp > 0.7 {
            Formation::Crab
        } else {
            Formation::Pincer
        }
    }

    /// Fights `id`: config, ammo, items, P.E.T., movement, attack.
    fn fight(&mut self, world: &World, profile: &Profile, id: i32, now: Ms, orders: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        let s = &profile.behaviours.pvp_defense;
        let (here, there) = (hero.motion.at(now), world.ships[&id].motion.at(now));
        let hp = hero.hull_share() * 100.0;
        let ship = &world.ships[&id];
        let formation = self.formation(hero, s, Some(ship), now);
        // The config, with Switch ship config only; the formation its own, not the mode's.
        if s.switch_config {
            let mode = if hp <= f64::from(s.flee_mode_hp_percent) {
                s.flee_mode
            } else {
                s.fight_mode
            };
            orders.mode = Some(ShipMode {
                config: mode.config,
                formation: Some(formation),
            });
        }
        // Ammo: DCR-250 first, then DCR-250 and PLT-3030 in turn every 5 s.
        let rocket = s.use_dcr.then(|| {
            let dcr = match self.rocket {
                Some((dcr, at)) if now <= at + ROCKET_SWAP => dcr,
                Some((dcr, _)) => !dcr,
                None => true,
            };
            if self.rocket.is_none_or(|(was, _)| was != dcr) {
                self.rocket = Some((dcr, now));
            }
            (if dcr { DCR } else { PLT }).to_owned()
        });
        let fought = NpcRow {
            kill: true,
            radius: s.orbit_radius,
            laser: Some(laser(world, s).to_owned()),
            rocket,
            flags: vec![NpcFlag::NoSab],
            ..NpcRow::default()
        };
        let away = distance(here, there);
        self.items(world, hero, s, id, hp, away, now, orders);
        self.pet(s, hp, now);
        // Movement every 500 ms, the last point kept meanwhile.
        if due(self.moved_at, MOVE_GAP, now) {
            self.moved_at = Some(now);
            let style = s.movement_style;
            let zig = style == MovementStyle::ZigZag
                || (style == MovementStyle::FleeFight && hp <= f64::from(s.flee_mode_hp_percent));
            self.point = Some(if formation == Formation::Diamond {
                let rsb = world
                    .menu
                    .get(RSB)
                    .is_some_and(|i| i.count >= 1 && i.activatable);
                along(there, here, if rsb { KITE_RSB } else { KITE })
            } else if zig {
                self.zig_zag(s, here, there, now)
            } else {
                self.orbit(s, there)
            });
        }
        orders.move_to = self.point;
        let killer = self
            .killer
            .get_or_insert_with(|| NpcKiller::new(u64::from(id.unsigned_abs())));
        killer.host = Host {
            row: Some(row_for(npc_key(&ship.name), fought)),
            rsb: Some(false),
            ..Host::default()
        };
        killer.aim(Some(id));
        orders.stop_firing = false;
        let areas = obstacles(world, profile);
        killer.fight(world, profile, &areas, now, Fight::Still, orders);
    }

    /// The items: after 600 ms, the first of ISH, Orcus, Energy Leech, the Spectrum's
    /// ability, EMP that should go; else SMB within its distance; then PLD-8 while attacking.
    #[allow(clippy::too_many_arguments)]
    fn items(
        &mut self,
        world: &World,
        hero: &Hero,
        s: &PvpDefenseSettings,
        id: i32,
        hp: f64,
        away: f64,
        now: Ms,
        orders: &mut Orders,
    ) {
        if !due(self.item_at, ITEM_GAP, now) {
            return;
        }
        let at = |threshold: u32| hp <= f64::from(threshold);
        let attacking = world.attacking == Some(id);
        let hurt = self.hp.fell(now, HURT);
        let ish_on = world
            .menu
            .get(ISH)
            .is_some_and(|i| i.available && i.selected);
        let emp = s.use_emp
            && !ish_on
            && self.emp_at.is_none_or(|t| now > t + EMP_GAP)
            && away < EMP_RANGE
            && targeted(world, hero)
            && hurt;
        let first = [
            (
                ISH,
                s.use_ish && at(s.ish_hp_percent) && away < ISH_RANGE && hurt,
            ),
            (ORCUS, s.use_orcus && at(s.orcus_hp_percent) && attacking),
            (
                LEECH,
                s.use_energy_leech && at(s.energy_leech_hp_percent) && attacking,
            ),
            (
                SPECTRUM,
                s.use_ship_ability && at(s.ship_ability_hp_percent),
            ),
            (EMP, emp),
        ]
        .into_iter()
        .find(|&(item, want)| want && world.ready(item));
        if let Some((item, _)) = first {
            orders.use_items.push(item.to_owned());
            self.item_at = Some(now);
            if item == EMP {
                self.emp_at = Some(now);
            }
            return;
        }
        if s.use_smb && away <= f64::from(s.smb_max_distance) && world.ready(SMB) {
            orders.use_items.push(SMB.to_owned());
            self.item_at = Some(now);
        }
        if attacking && world.ready(PLD8) && due(self.pld_at, PLD_GAP, now) {
            orders.use_items.push(PLD8.to_owned());
            self.pld_at = Some(now);
        }
    }

    /// The P.E.T., every 5 s: HP-Link at its HP, else Guard.
    fn pet(&mut self, s: &PvpDefenseSettings, hp: f64, now: Ms) {
        if !due(self.pet_at, PET_GAP, now) {
            return;
        }
        let gear = if s.pet_hp_link && hp <= f64::from(s.pet_hp_link_hp_percent) {
            Some(gear::HP_LINK)
        } else {
            s.pet_guard_on_attack.then_some(gear::GUARD)
        };
        if gear.is_some() {
            (self.gear, self.pet_at) = (gear, Some(now));
        }
    }

    /// The zig-zag's point: 450 off the attacker toward the hero, swung to one side or the
    /// other by the amplitude (and up to 50 either way), the side flipping on the moves that fall
    /// in an even turn window.
    fn zig_zag(
        &mut self,
        s: &PvpDefenseSettings,
        here: (i32, i32),
        there: (i32, i32),
        now: Ms,
    ) -> (i32, i32) {
        if (now / Ms::from(s.zig_zag_turn_ms.max(1))).is_multiple_of(2) {
            self.zig_left = !self.zig_left;
        }
        let amplitude = f64::from(s.zig_zag_width);
        let offset =
            if self.zig_left { amplitude } else { -amplitude } + self.rng.unit() * 100.0 - 50.0;
        let (dx, dy) = (f64::from(here.0 - there.0), f64::from(here.1 - there.1));
        let d = dx.hypot(dy);
        let (ux, uy) = if d < 1.0 {
            (1.0, 0.0)
        } else {
            (dx / d, dy / d)
        };
        (
            there.0 + (ux * ZIG_ZAG - uy * offset) as i32,
            there.1 + (uy * ZIG_ZAG + ux * offset) as i32,
        )
    }

    /// The orbit's next point: 0.3 rad on (give or take 0.1) at the orbit radius.
    fn orbit(&mut self, s: &PvpDefenseSettings, there: (i32, i32)) -> (i32, i32) {
        self.angle += 0.3 + self.rng.unit() * 0.2 - 0.1;
        if self.angle > std::f64::consts::TAU {
            self.angle -= std::f64::consts::TAU;
        }
        let r = f64::from(s.orbit_radius);
        (
            there.0 + (self.angle.cos() * r) as i32,
            there.1 + (self.angle.sin() * r) as i32,
        )
    }

    /// At Flee below HP: an EMP and a cloak once, a mine every 4 s, 1000 straight away from
    /// the attacker every 500 ms in the flee config (WHEEL within 800, else HEART). Done, back to
    /// idle, once nobody targets the hero, it is 1500 away or after 15 s.
    fn flee(
        &mut self,
        world: &World,
        s: &PvpDefenseSettings,
        hero: &Hero,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        let fled_at = *self.fled_at.get_or_insert_with(|| {
            tracing::info!("pvp defense: fleeing below {}% hp", s.flee_hp_percent);
            if s.emp_before_cloak && world.ready(EMP) {
                orders.use_items.push(EMP.to_owned());
            }
            if s.cloak_on_flee
                && let Some(cloak) = CLOAKS.into_iter().find(|c| world.ready(c))
            {
                orders.use_items.push(cloak.to_owned());
            }
            now
        });
        if self.mine_at.is_none_or(|at| now > at + MINE_GAP) {
            if let Some(mine) = [SLM, DDM].into_iter().find(|m| world.ready(m)) {
                orders.use_items.push(mine.to_owned());
            }
            self.mine_at = Some(now);
        }
        let here = hero.motion.at(now);
        let there = (self.attacker.and_then(|id| world.ships.get(&id))).map(|s| s.motion.at(now));
        if let Some(there) = there
            && self.moved_at.is_none_or(|at| now > at + MOVE_GAP)
        {
            self.point = Some(along(here, there, -FLEE_STEP));
            self.moved_at = Some(now);
        }
        orders.move_to = self.point;
        let away = there.map_or(9999.0, |there| distance(here, there));
        orders.mode = Some(ShipMode {
            config: s.flee_mode.config,
            formation: Some(if away < WHEEL_RANGE {
                Formation::Wheel
            } else {
                Formation::Heart
            }),
        });
        let why = if !targeted(world, hero) {
            "enemy disengaged"
        } else if away > SAFE {
            "safe distance"
        } else if now > fled_at + FLEE_TIMEOUT {
            "timeout"
        } else {
            return true;
        };
        self.stand_down(&format!("flee over: {why}, {} away", away as i32));
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::world_with;
    use crate::game::world::MenuItem;

    fn on() -> Profile {
        let mut profile = Profile::default();
        profile.behaviours.pvp_defense.enabled = true;
        profile
    }

    fn give(world: &mut World, item: &str, count: i64) {
        world.menu.insert(
            item.into(),
            MenuItem {
                available: true,
                activatable: true,
                count,
                ..MenuItem::default()
            },
        );
    }

    #[test]
    fn fights_back_an_enemy_that_shoots_and_stands_down_once_quiet() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2), (3, 1400, "ship_goliath", 1)]);
        let profile = on();
        let mut d = PvpDefense::default();
        // Nobody shoots: nothing.
        assert!(!d.tick(&world, &profile, 0, &mut Orders::default()));
        // Our own company shooting: not ours to fight back.
        world.ships.get_mut(&3).unwrap().laser_target = Some(1);
        assert!(!d.tick(&world, &profile, 100, &mut Orders::default()));
        world.ships.get_mut(&3).unwrap().laser_target = None;
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 200, &mut orders));
        // The fight config, in a formation of its own: a weak shield, nothing known of theirs.
        let mode = orders.mode.unwrap();
        assert_eq!(
            mode.config,
            profile.behaviours.pvp_defense.fight_mode.config
        );
        assert_eq!(mode.formation, Some(Formation::Pincer));
        assert!(orders.move_to.is_some());
        assert_eq!(d.pet_gear(), Some(gear::GUARD));
        assert!(d.pet_out());
        // Quiet: counted once a second from 5 s after the activation, 8 counts.
        world.ships.get_mut(&2).unwrap().laser_target = None;
        let mut now = 300;
        while d.tick(&world, &profile, now, &mut Orders::default()) {
            now += 100;
        }
        assert_eq!(now, 200 + 5000 + 7 * 1000);
        assert!(!d.active());
    }

    #[test]
    fn keeps_fighting_while_its_damage_lands() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        let profile = on();
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        world.ships.get_mut(&2).unwrap().laser_target = None;
        world.attacking = Some(2);
        let mut hull = 100_000;
        for now in (100..20_000).step_by(100) {
            hull -= 10;
            world.ships.get_mut(&2).unwrap().hull = Some((hull, 100_000));
            assert!(d.tick(&world, &profile, now, &mut Orders::default()));
        }
    }

    #[test]
    fn no_mode_without_switch_config() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        let mut profile = on();
        profile.behaviours.pvp_defense.switch_config = false;
        let mut orders = Orders::default();
        assert!(PvpDefense::default().tick(&world, &profile, 0, &mut orders));
        assert_eq!(orders.mode, None);
    }

    #[test]
    fn picks_the_formation_from_both_ships() {
        let s = PvpDefenseSettings::default();
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        let d = PvpDefense::default();
        let set = |world: &mut World, hp: i64, shield: i32, max: i32| {
            let hero = world.hero.as_mut().unwrap();
            (hero.hitpoints, hero.hitpoints_max) = (hp, 100);
            (hero.shield, hero.shield_max) = (shield, max);
        };
        let pick = |world: &World, d: &PvpDefense| {
            d.formation(world.hero.as_ref().unwrap(), &s, world.ships.get(&2), 0)
        };
        // At Flee below HP: HEART; at Use flee config below HP, DIAMOND with a strong shield.
        set(&mut world, 15, 90_000, 100_000);
        assert_eq!(pick(&world, &d), Formation::Heart);
        set(&mut world, 30, 90_000, 100_000);
        assert_eq!(pick(&world, &d), Formation::Diamond);
        set(&mut world, 30, 10_000, 100_000);
        assert_eq!(pick(&world, &d), Formation::Heart);
        // Healthy: MOTH against a strong enemy shield, CRAB with ours strong, else PINCER.
        set(&mut world, 90, 90_000, 100_000);
        world.ships.get_mut(&2).unwrap().shield = Some((80, 100));
        assert_eq!(pick(&world, &d), Formation::Moth);
        world.ships.get_mut(&2).unwrap().shield = Some((30, 100));
        assert_eq!(pick(&world, &d), Formation::Crab);
        set(&mut world, 90, 40_000, 100_000);
        assert_eq!(pick(&world, &d), Formation::Pincer);
        // Enemy shield down and hurt: DRILL.
        world.ships.get_mut(&2).unwrap().shield = Some((10, 100));
        world.ships.get_mut(&2).unwrap().hull = Some((50, 100));
        assert_eq!(pick(&world, &d), Formation::Drill);
        // No attacker: PINCER.
        assert_eq!(
            d.formation(world.hero.as_ref().unwrap(), &s, None, 0),
            Formation::Pincer
        );
    }

    #[test]
    fn items_one_every_600_ms_and_the_emp_only_close_and_hurt() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        world.attacking = Some(2);
        for item in [ISH, EMP, LEECH, ORCUS, PLD8] {
            give(&mut world, item, 100);
        }
        let mut profile = on();
        profile.behaviours.pvp_defense.use_smb = false;
        let mut d = PvpDefense::default();
        let used = |world: &World, d: &mut PvpDefense, now| {
            let mut orders = Orders::default();
            d.tick(world, &profile, now, &mut orders);
            orders.use_items
        };
        // Healthy: PLD-8 only, while attacking.
        assert_eq!(used(&world, &mut d, 0), [PLD8]);
        // At 35 %, losing HP, 500 away: ISH (800) first, then Orcus, Leech; then the EMP.
        world.hero.as_mut().unwrap().hitpoints = 350;
        assert_eq!(used(&world, &mut d, 100), [ISH]);
        world.menu.remove(ISH);
        assert!(used(&world, &mut d, 600).is_empty());
        assert_eq!(used(&world, &mut d, 800)[0], ORCUS);
        world.menu.remove(ORCUS);
        assert_eq!(used(&world, &mut d, 1400)[0], LEECH);
        world.menu.remove(LEECH);
        // The HP no longer falling: no EMP.
        assert_eq!(used(&world, &mut d, 4000), [PLD8]);
        world.hero.as_mut().unwrap().hitpoints = 340;
        assert_eq!(used(&world, &mut d, 4100)[0], EMP);
        world.hero.as_mut().unwrap().hitpoints = 330;
        assert_eq!(used(&world, &mut d, 5000), [PLD8]);
    }

    #[test]
    fn flees_straight_away_and_hands_back_when_safe() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        give(&mut world, DDM, 10);
        let profile = on();
        let mut d = PvpDefense::default();
        world.hero.as_mut().unwrap().hitpoints = 100;
        let mut orders = Orders::default();
        assert!(d.tick(&world, &profile, 0, &mut orders));
        assert_eq!(orders.move_to, Some((0, 1000)));
        assert_eq!(orders.use_items, [DDM]);
        let mode = orders.mode.unwrap();
        assert_eq!(mode.config, profile.behaviours.pvp_defense.flee_mode.config);
        assert_eq!(mode.formation, Some(Formation::Wheel));
        assert!(!d.pet_out());
        // Still targeted, still close: on for 15 s, then back.
        assert!(d.tick(&world, &profile, 15_000, &mut Orders::default()));
        assert!(!d.tick(&world, &profile, 15_100, &mut Orders::default()));
        assert!(!d.active());
        // Back in after the cooldown; nobody targeting it any more: back at once.
        assert!(d.tick(&world, &profile, 18_100, &mut Orders::default()));
        world.ships.get_mut(&2).unwrap().laser_target = None;
        assert!(!d.tick(&world, &profile, 18_200, &mut Orders::default()));
    }

    #[test]
    fn ignores_a_repeat_killer() {
        let mut world = world_with(&[(2, 1500, "ship_goliath", 2)]);
        world.ships.get_mut(&2).unwrap().laser_target = Some(1);
        let mut profile = on();
        profile.behaviours.pvp_defense.anti_push_deaths = 1;
        let mut d = PvpDefense::default();
        assert!(d.tick(&world, &profile, 0, &mut Orders::default()));
        world.death = Some(crate::game::world::Death {
            at: 10,
            killer: "p2".into(),
            cause: "PLAYER".into(),
            options: Vec::new(),
            told: false,
        });
        d.note_death(&world, &profile, 10);
        world.death = None;
        assert!(!d.tick(&world, &profile, 5000, &mut Orders::default()));
        assert!(d.tick(&world, &profile, 200_000, &mut Orders::default()));
    }

    #[test]
    fn zig_zags_450_off_side_to_side() {
        let s = PvpDefenseSettings::default();
        let mut d = PvpDefense {
            rng: Rng::new(1),
            ..PvpDefense::default()
        };
        // Even window: the side flips each move; odd: it stays.
        let a = d.zig_zag(&s, (1000, 1000), (1500, 1000), 0);
        let b = d.zig_zag(&s, (1000, 1000), (1500, 1000), 500);
        let c = d.zig_zag(&s, (1000, 1000), (1500, 1000), 1300);
        assert_eq!((a.0, b.0), (1050, 1050));
        assert!((a.1 - b.1).abs() >= 500);
        assert!((b.1 - c.1).abs() <= 100);
    }
}
