//! The Eternal Blacklight module on the gate engine (see [`super::gate`]): outside, the ship goes
//! to its company's BL map (the "BL ring"), uses an Eternal Blacklight CPU there to spawn the
//! gate's portal ("spawning EBG portal"; "no CPU" without one) and jumps it; inside, wave after
//! wave is fought by the engine with DarkBot-style combat (cornered NPCs left for last with "Leave
//! cornered NPCs for last"), coming back on the spot when destroyed. From "Suicide at wave" on it
//! flies to the middle in its "Suicide config", not firing, the P.E.T. away, until the NPCs end the
//! run. On top: the boosters the gate offers picked by "Booster priority" ("Buy boosters
//! automatically"), Energy Leech fired once on each of the "Energy Leech waves", the "Strokelight
//! config" on while a Strokelight Barrage is below "Strokelight config below HP" (and 2.5 s after
//! it's gone), a Strokelight Barrage or Barrage Seeker Rocket locked on as it spawns ("Double lock
//! Strokelight on spawn"), Orcus Assimilate on a target the NPC table flags for it within 700, and,
//! with "Split Uber Kristallons into different corners", an Uber Kristallon between 35 % and 25 %
//! of its hull, another already gone to a corner, led across to the other corner unfired at. Out of
//! a run: "Pause after a run", and once more landing on an X-1 or X-8 ("waiting at base"). Out of
//! CPUs (at most "Minimum CPUs to enter" for "Confirm out-of-CPUs after") with no portal up, "When
//! CPUs run low" decides (see [`super::low_cpu`]). "Cloak outside the gate" cloaks on the BL ring
//! and the X-1/X-8 with a CL04K, buying a CL04K-XS from the shop when there's none. "Play safe" on,
//! the safety runs off the BL ring and the bases. It has no day and no Auto Rotation rule.
//!
//! The gate's maps are the client's "Eternal Blacklight" (460 to 465); the BL ring the company's
//! x-BL (306, 307, 308); guesses: the spawned portal is one the atlas knows leads into the gate,
//! else one of design 54 ("GG Eternal" is entered by it from the BL maps); the cloak bought is the
//! CL04K-XS; the NPCs are the NPC table's as they are (Orcus by its flag); a booster picked isn't
//! picked again for 5 s unless the server offers others.

use super::gate::{Entry, FightSetup, Floor, Gate, GateKind, GateRun, Outside, up_left, wave_no};
use super::low_cpu::LowCpuFallback;
use super::npc_key;
use super::npc_killer::FightTuning;
use crate::api::{EbgBoosterPriority, NpcFlag, Profile};
use crate::game::bot::Orders;
use crate::game::company::{bl_map, is_base};
use crate::game::geometry::distance;
use crate::game::items::{CLOAK, LEECH, ORCUS};
use crate::game::requests;
use crate::game::said::Shown;
use crate::game::world::{Ms, Portal, Ship, World, due, map_name, secs};
use orbiter_protocol::EternalBlacklightBoosterCommandBoosterType as Booster;
use std::collections::{BTreeMap, BTreeSet};

/// The Eternal Blacklight module.
pub type EternalBlacklight = GateRun<Ebg>;

impl EternalBlacklight {
    pub fn new(seed: u64) -> Self {
        GateRun::with(Ebg::new(seed), seed)
    }
}

/// Its key: the "Switch module" fallback runs while it's marked out.
const KEY: &str = "eternal_blacklight";

/// The gate: the client's "Eternal Blacklight" maps; its portal is spawned by the CPU.
pub(super) static EBG: Gate = Gate {
    key: KEY,
    maps: &[460, 461, 462, 463, 464, 465],
    entry: Entry::Picked,
};

/// The CPU that spawns the portal, used at most this often.
pub(super) const CPU: &str = "ammunition_ggportal_eternal-blacklight-cpu";
pub(super) const CPU_GAP: Ms = 8000;
/// A CPU used, the portal awaited this long; the CPUs counted fewer then and no portal seen, it
/// spawned one not recognised: no other used until off the ring or into the gate.
const CPU_SPAWN_WAIT: Ms = 30_000;
/// The spawned portal's design, a guess ("GG Eternal" from the BL maps).
pub(super) const PORTAL_DESIGN: i32 = 54;
/// The cloak CPUs (`CL04K`), used at most this often; the one bought (a guess), at most this often.
const CLOAK_BUY: &str = "equipment_extra_cpu_cl04k-xs";
const CLOAK_USE_GAP: Ms = 10_000;
const CLOAK_BUY_GAP: Ms = 15_000;
/// Energy Leech; Orcus Assimilate, on a target this near, at most this often.
const ORCUS_REACH: f64 = 700.0;
const ORCUS_GAP: Ms = 1000;
/// The Strokelight and the Seeker Rocket, by name.
pub(super) const STROKELIGHT: &str = "Strokelight Barrage";
pub(super) const SEEKER: &str = "Barrage Seeker Rocket";
/// The Strokelight config stays this long after the Strokelight's gone.
const STROKELIGHT_AFTER: Ms = 2500;
/// Off the gate this long: out of the run (a map change in between isn't).
const OFF_GATE: Ms = 1500;
/// Inside, the wave awaited this long after landing.
pub(super) const SPAWN_GRACE: Ms = 3000;
/// A booster priority this high or more: never picked.
const NEVER: u32 = 99;
/// A booster picked isn't picked again this soon against the same offer (a guess).
const BOOSTER_RESEND: Ms = 5000;
/// Suiciding: to the middle, unless this near.
const MIDDLE_REACH: f64 = 200.0;
/// Uber Kristallons split: the name, the hulls (shares), how far past the middle line it's on the
/// other side, how far ahead of it the hero leads, kept this far off the edges.
pub(super) const UBER: &str = "UberKristallon";
const UBER_LEAD_FROM: f64 = 0.35;
const UBER_CORNERED: f64 = 0.25;
const UBER_SIDE: f64 = 500.0;
const UBER_LEAD: f64 = 750.0;
const UBER_EDGE: f64 = 300.0;

/// The run's phase, as its status says it.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Phase {
    Traveling,
    WaitingPortal,
    Jumping,
    Inside,
    Paused,
}

impl Phase {
    fn name(self) -> &'static str {
        match self {
            Self::Traveling => "traveling",
            Self::WaitingPortal => "waiting portal",
            Self::Jumping => "jumping",
            Self::Inside => "inside",
            Self::Paused => "paused",
        }
    }
}

/// A booster's priority by its kind.
fn priority(p: &EbgBoosterPriority, kind: Booster) -> u32 {
    match kind {
        Booster::ABILITY_COOLDOWN_TIME => p.ability_cooldown_time,
        Booster::DAMAGE => p.damage,
        Booster::DMG_LASER => p.damage_laser,
        Booster::DMG_ROCKET => p.damage_rockets,
        Booster::HITCHANCE_LASER => p.hitchance_laser,
        Booster::HITPOINTS => p.hitpoints,
        Booster::SHIELD => p.shield,
        Booster::SPEED => p.speed,
    }
}

/// The option (1 to 3) to pick of those offered: the lowest priority under 99, the higher
/// percentage between equals.
pub(super) fn pick(p: &EbgBoosterPriority, options: &[(Booster, i32)]) -> Option<i32> {
    let mut best: Option<(usize, u32, i32)> = None;
    for (i, &(kind, percent)) in options.iter().enumerate() {
        let prio = priority(p, kind);
        if prio >= NEVER {
            continue;
        }
        if best.is_none_or(|(_, b, bp)| prio < b || (prio == b && percent > bp)) {
            best = Some((i, prio, percent));
        }
    }
    best.map(|(i, ..)| i as i32 + 1)
}

/// The booster offered picked by `priority`, unless one was picked within 5 s against the same
/// offer (`sent`: when, and the offer's time); the option picked.
pub(super) fn booster(
    sent: &mut Option<(Ms, Ms)>,
    world: &World,
    priority: &EbgBoosterPriority,
    now: Ms,
    orders: &mut Orders,
) -> Option<i32> {
    let e = &world.ebg;
    if sent.is_some_and(|(at, offer)| offer == e.options_at && now < at + BOOSTER_RESEND) {
        return None;
    }
    let option = pick(priority, &e.options)?;
    orders.request(requests::ebg_option(option));
    *sent = Some((now, e.options_at));
    Some(option)
}

/// The waves of "Energy Leech waves" (`[,;\s]+`-separated).
fn leech_waves(list: &str) -> impl Iterator<Item = i32> + '_ {
    (list.split(|c: char| c == ',' || c == ';' || c.is_whitespace()))
        .filter_map(|w| w.trim().parse().ok())
}

/// How far `at` is past the map's middle line towards its bottom-right corner (negative: towards
/// the top-left), along the diagonal.
fn side(at: (f64, f64), w: f64, h: f64) -> f64 {
    ((at.0 - w / 2.0) * w + (at.1 - h / 2.0) * h) / w.hypot(h)
}

/// An Uber Kristallon: its id, where it is, its hull's share.
#[derive(Clone, Copy, Debug)]
struct Uber {
    id: i32,
    at: (f64, f64),
    hp: f64,
}

/// Where to lead `me`: between 35 % and 25 % of its hull, with another gone to a corner (25 % or
/// less) and `me` not well over on the other side yet, 750 ahead towards the other corner, kept 300
/// off the edges.
fn drag_point(me: Uber, ubers: &[Uber], w: f64, h: f64) -> Option<(i32, i32)> {
    if me.hp > UBER_LEAD_FROM || me.hp <= UBER_CORNERED {
        return None;
    }
    let gone = (ubers.iter()).find(|u| u.id != me.id && u.hp <= UBER_CORNERED)?;
    let gone_top_left = side(gone.at, w, h) < 0.0;
    let s = side(me.at, w, h);
    let across = if gone_top_left {
        s >= UBER_SIDE
    } else {
        s <= -UBER_SIDE
    };
    if across {
        return None;
    }
    let corner = if gone_top_left { (w, h) } else { (0.0, 0.0) };
    let (dx, dy) = (corner.0 - me.at.0, corner.1 - me.at.1);
    let d = dx.hypot(dy);
    if d < 1.0 {
        return None;
    }
    let x = (me.at.0 + dx / d * UBER_LEAD).clamp(UBER_EDGE, (w - UBER_EDGE).max(UBER_EDGE));
    let y = (me.at.1 + dy / d * UBER_LEAD).clamp(UBER_EDGE, (h - UBER_EDGE).max(UBER_EDGE));
    Some((x as i32, y as i32))
}

/// The spawned portal on the BL ring: one the atlas knows leads into the gate (`leads`, by portal
/// id), else one of its design (a guess).
pub(super) fn portal<'w>(world: &'w World, leads: &BTreeMap<i32, u32>) -> Option<&'w Portal> {
    let into = |to: &u32| EBG.maps.contains(to);
    (world.portals.iter())
        .find(|(id, _)| leads.get(id).is_some_and(into))
        .or_else(|| (world.portals.iter()).find(|(_, p)| p.design == PORTAL_DESIGN))
        .map(|(_, p)| p)
}

/// A CL04K used outside the gate, else (with `buy`) a CL04K-XS bought.
#[derive(Default)]
pub(super) struct Cloak {
    used_at: Option<Ms>,
    bought_at: Option<Ms>,
}

impl Cloak {
    /// Uncloaked: a CL04K used, else one bought.
    pub(super) fn tick(&mut self, world: &World, buy: bool, who: &str, now: Ms, o: &mut Orders) {
        let Some(hero) = &world.hero else { return };
        if hero.cloaked {
            return;
        }
        let cloaks = || (world.menu.iter()).filter(|(id, i)| id.starts_with(CLOAK) && i.count > 0);
        let item = cloaks().find(|(_, i)| i.available && !i.selected);
        if let Some((id, _)) = item {
            if due(self.used_at, CLOAK_USE_GAP, now) {
                self.used_at = Some(now);
                o.use_items.push(id.clone());
                let map = world.map_id.map_or_else(String::new, map_name);
                tracing::info!("{who}: Cloaked on {map}");
            }
            return;
        }
        // One held (if not usable here) or bought and not used since (forgotten on a use): none
        // bought.
        let unused = (world.shop.bought_at(CLOAK_BUY))
            .is_some_and(|at| self.used_at.is_none_or(|used| used < at));
        if buy && cloaks().next().is_none() && !unused && due(self.bought_at, CLOAK_BUY_GAP, now) {
            self.bought_at = Some(now);
            o.buy = Some(CLOAK_BUY.into());
            tracing::info!("{who}: Buying cloak, activating once it lands");
        }
    }
}

/// The Eternal Blacklight kind: the run's phase and its specials.
pub struct Ebg {
    phase: Phase,
    /// What it's at, and what was last logged.
    extra: Shown,
    paused_until: Option<Ms>,
    /// Paused on landing on a base already.
    paused_on_base: bool,
    /// In the gate, since when; off it since when.
    inside_since: Option<Ms>,
    off_since: Option<Ms>,
    low: LowCpuFallback,
    cpu_at: Option<Ms>,
    /// The CPU last used, when, and the CPUs there were then; one spent with no portal seen.
    cpu_used: Option<(Ms, i64)>,
    cpu_lost: bool,
    cloak: Cloak,
    /// The booster option picked, when, and the offer it was picked from.
    booster_sent: Option<(Ms, Ms)>,
    /// Energy Leech: the wave it last fired on, one due.
    leech_wave: i32,
    leech_pending: bool,
    /// The Strokelight config on, and since when the Strokelight's gone.
    strokelight: bool,
    strokelight_gone: Option<Ms>,
    /// The NPCs seen in the gate, and the spawn locked on, ticks left.
    seen: BTreeSet<i32>,
    lock: Option<(i32, u8)>,
    orcus_at: Option<Ms>,
    /// Suiciding now; the safety allowed outside.
    suiciding: bool,
    safe: bool,
}

impl Ebg {
    fn new(seed: u64) -> Self {
        Self {
            phase: Phase::Traveling,
            extra: Shown::default(),
            paused_until: None,
            paused_on_base: false,
            inside_since: None,
            off_since: None,
            low: LowCpuFallback::new(seed),
            cpu_at: None,
            cpu_used: None,
            cpu_lost: false,
            cloak: Cloak::default(),
            booster_sent: None,
            leech_wave: -1,
            leech_pending: false,
            strokelight: false,
            strokelight_gone: None,
            seen: BTreeSet::new(),
            lock: None,
            orcus_at: None,
            suiciding: false,
            safe: true,
        }
    }

    /// What it's at, logged when it changes.
    fn show(&mut self, what: String) {
        self.extra.show(Self::NAME, what);
    }

    /// Paused this long, saying why.
    fn pause(&mut self, for_ms: Ms, why: &str, now: Ms) {
        self.phase = Phase::Paused;
        self.paused_until = Some(now + for_ms);
        self.show(why.to_owned());
    }

    /// The CPUs there are: the item bar's or the gate's, the more.
    fn cpus(world: &World) -> i64 {
        let items = world.menu.get(CPU).map_or(0, |i| i.count);
        items.max(world.ebg.cpus.map_or(0, i64::from))
    }

    /// The suicide's due: "Suicide at wave" reached.
    fn suicide_due(world: &World, profile: &Profile) -> bool {
        let at = profile.eternal_blacklight.suicide_at_wave;
        at > 0 && world.ebg.wave >= at as i32
    }

    /// On its company's BL map.
    fn on_ring(world: &World) -> bool {
        let ring = bl_map(world.faction());
        ring.is_some_and(|ring| world.map_id == Some(ring))
    }

    fn on_base(world: &World) -> bool {
        world.map_id.is_some_and(is_base)
    }

    /// "Cloak outside the gate": on the BL ring or a base.
    fn cloak(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        if profile.eternal_blacklight.cloak_outside_gate
            && self.inside(world).is_none()
            && (Self::on_ring(world) || Self::on_base(world))
        {
            self.cloak.tick(world, true, Self::NAME, now, orders);
        }
    }

    /// The booster offered, picked by priority.
    fn booster(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let (s, e) = (&profile.eternal_blacklight, &world.ebg);
        if !s.auto_booster || e.points <= 0 || e.options.is_empty() {
            return;
        }
        let sent = &mut self.booster_sent;
        if let Some(option) = booster(sent, world, &s.booster_priority, now, orders) {
            let (kind, percent) = e.options[option as usize - 1];
            tracing::info!("{}: booster {kind:?} +{percent}% picked", Self::NAME);
        }
    }

    /// Energy Leech once on each listed wave, attacking.
    fn leech(&mut self, world: &World, profile: &Profile, orders: &mut Orders) {
        let list = &profile.eternal_blacklight.energy_leech_waves;
        let wave = world.ebg.wave;
        if list.trim().is_empty() || wave <= 0 {
            return;
        }
        if wave < self.leech_wave {
            // A new run.
            (self.leech_wave, self.leech_pending) = (-1, false);
        }
        if wave != self.leech_wave && !self.leech_pending {
            self.leech_pending = leech_waves(list).any(|w| w == wave);
        }
        let npcs = world.ships.values().any(|n| n.npc);
        let ready = world.usable(LEECH);
        if self.leech_pending && npcs && world.attacking.is_some() && ready {
            orders.use_items.push(LEECH.into());
            (self.leech_wave, self.leech_pending) = (wave, false);
            tracing::info!("{}: Energy Leech fired on wave {wave}", Self::NAME);
        }
    }

    /// The Strokelight config: on once a Strokelight is below the trigger, off 2.5 s after none is
    /// left.
    fn strokelight(&mut self, world: &World, profile: &Profile, now: Ms) {
        let s = &profile.eternal_blacklight;
        if !s.use_strokelight_mode {
            (self.strokelight, self.strokelight_gone) = (false, None);
            return;
        }
        let mut strokelights =
            (world.ships.values()).filter(|n| n.npc && n.name.contains(STROKELIGHT));
        if !self.strokelight {
            if strokelights.any(|n| n.hull_share() < s.strokelight_hp_share) {
                (self.strokelight, self.strokelight_gone) = (true, None);
            }
            return;
        }
        if strokelights.next().is_some() {
            self.strokelight_gone = None;
        } else if now >= *self.strokelight_gone.get_or_insert(now) + STROKELIGHT_AFTER {
            (self.strokelight, self.strokelight_gone) = (false, None);
        }
    }

    /// A Strokelight or Seeker Rocket just spawned, locked on ("Double lock Strokelight on spawn"):
    /// the target two ticks running.
    fn spawned(&mut self, world: &World, profile: &Profile) {
        let fresh: Vec<&Ship> = (world.ships.values())
            .filter(|n| n.npc && self.seen.insert(n.user_id))
            .collect();
        if !profile.eternal_blacklight.double_lock_on_spawn {
            return;
        }
        let barrage =
            (fresh.iter()).find(|n| n.name.contains(SEEKER) || n.name.contains(STROKELIGHT));
        if let Some(n) = barrage {
            let what = if n.name.contains(SEEKER) {
                SEEKER
            } else {
                STROKELIGHT
            };
            tracing::info!("{}: {what} spawned - lock + attack sent twice", Self::NAME);
            self.lock = Some((n.user_id, 2));
        }
    }

    /// Orcus Assimilate on the target the NPC table flags for it, attacking it near.
    fn orcus(
        &mut self,
        world: &World,
        profile: &Profile,
        repairing: bool,
        now: Ms,
        o: &mut Orders,
    ) {
        let (Some(hero), Some(id)) = (&world.hero, world.attacking) else {
            return;
        };
        let Some(target) = world.ships.get(&id).filter(|n| n.npc) else {
            return;
        };
        let flagged = (profile.npc_killer.npcs.get(&npc_key(&target.name)))
            .is_some_and(|r| r.flags.contains(&NpcFlag::UseOrcus));
        let d = distance(hero.motion.at(now), target.motion.at(now));
        let ready = (world.menu.get(ORCUS)).is_some_and(|i| i.usable() && !i.selected);
        if flagged && !repairing && d < ORCUS_REACH && ready && due(self.orcus_at, ORCUS_GAP, now) {
            self.orcus_at = Some(now);
            o.use_items.push(ORCUS.into());
            tracing::info!(
                "{}: Orcus Assimilate on {} at {}u",
                Self::NAME,
                target.name,
                d as i32
            );
        }
    }

    /// Where to lead an Uber Kristallon with "Split Uber Kristallons into different corners"
    ///, none if it's not to be led.
    fn uber_drag(&self, world: &World, profile: &Profile, id: i32, now: Ms) -> Option<(i32, i32)> {
        if !profile.eternal_blacklight.split_uber_kristallons {
            return None;
        }
        let uber = |n: &Ship| {
            let (x, y) = n.motion.at(now);
            Uber {
                id: n.user_id,
                at: (f64::from(x), f64::from(y)),
                hp: n.hull_share(),
            }
        };
        let me = world
            .ships
            .get(&id)
            .filter(|n| n.npc && n.name.contains(UBER))?;
        let ubers: Vec<Uber> = (world.ships.values())
            .filter(|n| n.npc && n.name.contains(UBER))
            .map(uber)
            .collect();
        let (w, h) = world.size();
        drag_point(uber(me), &ubers, f64::from(w), f64::from(h))
    }

    /// Suiciding: the Suicide config, no target, to the middle.
    fn suicide(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        orders.mode = Some(profile.eternal_blacklight.suicide_mode);
        orders.hold_fire();
        let middle = world.middle();
        if (world.hero.as_ref())
            .is_some_and(|hero| distance(hero.motion.at(now), middle) > MIDDLE_REACH)
        {
            orders.move_to = Some(middle);
        }
        self.show("suiciding (center)".into());
    }
}

impl GateKind for Ebg {
    const NAME: &'static str = "eternal blacklight";
    const REVIVE_IN_GATE: bool = true;

    fn inside(&self, world: &World) -> Option<&'static Gate> {
        world.map_id.filter(|m| EBG.maps.contains(m)).map(|_| &EBG)
    }

    fn idle_point(&self, world: &World) -> (i32, i32) {
        up_left(world)
    }

    fn pre_tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) -> bool {
        self.suiciding = false;
        self.safe = true;
        if self.inside(world).is_some() {
            (self.cpu_used, self.cpu_lost) = (None, false);
            self.inside_since.get_or_insert(now);
            self.off_since = None;
        }
        self.booster(world, profile, now, orders);
        false
    }

    /// The cloak; paused; just out of a run; out of CPUs; landed on a base; the safety; then to the
    /// ring.
    fn outside(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        floor: &Floor,
        orders: &mut Orders,
    ) -> Outside {
        let s = &profile.eternal_blacklight;
        self.cloak(world, profile, now, orders);
        if let Some(until) = self.paused_until {
            if now < until {
                self.phase = Phase::Paused;
                self.extra.now = Some(format!("paused {}s", (until - now) / 1000));
                return Outside::Took;
            }
            (self.paused_until, self.phase, self.extra.now) = (None, Phase::Traveling, None);
        }
        if let Some(since) = self.inside_since {
            let off = *self.off_since.get_or_insert(now);
            if now < off + OFF_GATE {
                return Outside::Took;
            }
            (self.inside_since, self.off_since) = (None, None);
            // A later run's NPCs may reuse these ids.
            (self.seen, self.lock) = (BTreeSet::new(), None);
            let map = world.map_id.map_or_else(String::new, map_name);
            tracing::info!(
                "{}: Left the instance - on {map} for {}ms (wave W{})",
                Self::NAME,
                off.saturating_sub(since),
                world.ebg.wave
            );
            if s.post_run_pause_s > 0 {
                self.pause(secs(s.post_run_pause_s), "post-run cooldown", now);
                self.paused_on_base = Self::on_base(world);
                return Outside::Took;
            }
        }
        (self.strokelight, self.strokelight_gone) = (false, None);
        if portal(world, &floor.leads).is_none()
            && self.low.low(world, Self::cpus(world), &s.low_cpu, now)
        {
            let config = (&s.low_cpu, s.post_run_pause_s, KEY);
            if let Some(step) = self.low.act(world, profile, config, now, floor, orders) {
                match step.pause {
                    Some(pause) => self.pause(pause, &step.status, now),
                    None => self.show(step.status),
                }
            }
            return Outside::Took;
        }
        if Self::on_base(world) {
            if !self.paused_on_base {
                self.paused_on_base = true;
                if s.post_run_pause_s > 0 {
                    self.pause(secs(s.post_run_pause_s), "waiting at base", now);
                    return Outside::Took;
                }
            }
        } else {
            self.paused_on_base = false;
        }
        self.safe = s.play_safe && !Self::on_ring(world) && !Self::on_base(world);
        let Some(ring) = bl_map(world.faction()) else {
            return Outside::Wait("waiting for the hero's faction".into());
        };
        if !Self::on_ring(world) {
            (self.cpu_used, self.cpu_lost) = (None, false);
            self.phase = Phase::Traveling;
            self.show(format!("traveling to BL ring ({ring})"));
        }
        Outside::Go(&EBG)
    }

    /// "Play safe" on: off the BL ring and the bases.
    fn safety(&self, _world: &World) -> bool {
        self.safe
    }

    /// The company's BL map; the working map while farming; nowhere paused.
    fn entry_map(&self, world: &World, profile: &Profile) -> Option<u32> {
        if self.paused_until.is_some() {
            return None;
        }
        if self.low.farming {
            return profile.working_map;
        }
        bl_map(world.faction())
    }

    /// On the BL ring: its portal up, the engine jumps; else the CPU spawns it.
    fn enter(
        &mut self,
        world: &World,
        _profile: &Profile,
        _gate: &'static Gate,
        floor: &Floor,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if portal(world, &floor.leads).is_some() {
            (self.cpu_used, self.cpu_lost) = (None, false);
            self.phase = Phase::Jumping;
            self.show("jumping to EBG".into());
            return false;
        }
        self.phase = Phase::WaitingPortal;
        let cpus = Self::cpus(world);
        if let Some((at, before)) = self.cpu_used
            && now >= at + CPU_SPAWN_WAIT
        {
            self.cpu_used = None;
            if cpus < before {
                tracing::warn!(
                    "{}: a CPU was used but no EBG portal is recognised - not using another",
                    Self::NAME
                );
                self.cpu_lost = true;
            }
        }
        if self.cpu_lost {
            self.show("CPU used, EBG portal not recognised".into());
            return true;
        }
        let what = if cpus <= 0 {
            "no CPU"
        } else {
            "spawning EBG portal"
        };
        self.show(what.into());
        let ready = (world.menu.get(CPU)).is_some_and(|i| i.available && !i.selected);
        if ready && self.cpu_used.is_none() && due(self.cpu_at, CPU_GAP, now) {
            (self.cpu_at, self.cpu_used) = (Some(now), Some((now, cpus)));
            orders.use_items.push(CPU.into());
        }
        true
    }

    fn entry_portal<'w>(
        &mut self,
        world: &'w World,
        _gate: &Gate,
        floor: &Floor,
    ) -> Option<&'w Portal> {
        portal(world, &floor.leads)
    }

    /// The suicide's due.
    fn exit(&self, world: &World, profile: &Profile, _gate: &Gate) -> bool {
        Self::suicide_due(world, profile)
    }

    fn wave(&self, world: &World, _gate: &Gate) -> Option<i16> {
        wave_no(world.ebg.wave)
    }

    const SPAWN_GRACE: Ms = SPAWN_GRACE;

    /// DarkBot-style, always; cornered NPCs left for last with the setting, then cleaned up from
    /// "Corner attack radius" away.
    fn fight_setup(&self, profile: &Profile) -> FightSetup {
        let s = &profile.eternal_blacklight;
        FightSetup {
            tuning: FightTuning {
                corner_radius: Some(s.corner_attack_radius),
                ..FightTuning::default()
            },
            ..FightSetup::darkbot(s.corner_rule)
        }
    }

    /// Suiciding: away.
    fn pet_away(&self, world: &World) -> bool {
        self.suiciding && self.inside(world).is_some()
    }

    /// The spawn locked on, two ticks running.
    fn target(&mut self, world: &World, _profile: &Profile, _gate: &Gate, _now: Ms) -> Option<i32> {
        let (id, left) = self.lock?;
        if left == 0 || !world.ships.contains_key(&id) {
            self.lock = None;
            return None;
        }
        self.lock = Some((id, left - 1));
        Some(id)
    }

    /// The phase, the Strokelight config let go once portals are up, the suicide (the engine left
    /// out then), Energy Leech, the Strokelight config, a spawn locked on.
    fn before_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        now: Ms,
        orders: &mut Orders,
    ) -> bool {
        if self.phase != Phase::Inside {
            (self.phase, self.extra.now) = (Phase::Inside, None);
        }
        if !world.portals.is_empty() {
            (self.strokelight, self.strokelight_gone) = (false, None);
        }
        if Self::suicide_due(world, profile) {
            self.suiciding = true;
            self.suicide(world, profile, now, orders);
            return true;
        }
        self.spawned(world, profile);
        self.leech(world, profile, orders);
        self.strokelight(world, profile, now);
        false
    }

    /// Orcus, an Uber Kristallon led across unfired at, the Strokelight config, what it's at.
    fn after_inside(
        &mut self,
        world: &World,
        profile: &Profile,
        _gate: &Gate,
        repairing: bool,
        now: Ms,
        orders: &mut Orders,
    ) {
        self.orcus(world, profile, repairing, now, orders);
        let target = world.selected.or(world.attacking);
        let drag = (!repairing)
            .then(|| target.and_then(|id| self.uber_drag(world, profile, id, now)))
            .flatten();
        if let Some(at) = drag {
            orders.hold_fire();
            orders.move_to = Some(at);
        }
        if self.strokelight && !repairing {
            orders.mode = Some(profile.eternal_blacklight.strokelight_mode);
        }
        let npcs = world.ships.values().filter(|n| n.npc).count();
        let what = if repairing {
            "repairing".to_owned()
        } else if npcs == 0 {
            if world.portals.is_empty() {
                "waiting for wave spawn".to_owned()
            } else {
                "next wave".to_owned()
            }
        } else if let (Some(hero), Some(t)) =
            (&world.hero, target.and_then(|id| world.ships.get(&id)))
        {
            let d = distance(hero.motion.at(now), t.motion.at(now)) as i32;
            let how = if drag.is_some() {
                "leading"
            } else if d > 600 {
                "approaching"
            } else {
                "orbiting"
            };
            format!("{how} d:{d} | {npcs} left")
        } else {
            "waiting (no valid target)".to_owned()
        };
        self.extra.now = Some(what);
    }

    /// `[EBG] <phase>: <what it's at>`, and the wave inside.
    fn status(&self) -> Option<String> {
        let mut status = format!("[EBG] {}", self.phase.name());
        if let Some(extra) = &self.extra.now {
            status = format!("{status}: {extra}");
        }
        Some(status)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::{ModuleKind, NoAttemptsAction, NpcRow};
    use crate::game::behaviours::rotation::Setup;
    use crate::game::bot::{FleetAsk, Module};
    use crate::game::testing::{gate_tick, hero, spawn, with_hero};
    use crate::game::world::{MenuItem, Motion};
    use orbiter_protocol::{
        EternalBlacklightBoosterCommand, EternalBlacklightBoosterInfoCommand,
        EternalBlacklightInfoCommand, EternalBlacklightSkillPointInfoCommand,
        EternalBlacklightWaveInfoCommand, Message, ShipCreateCommand, ShipInitializationCommand,
    };

    /// The hero (id 1, company `faction`) on `map` at (1000, 1000).
    fn world(map: i32, faction: i32) -> World {
        with_hero(ShipInitializationCommand {
            factionId: faction,
            ..hero(map)
        })
    }

    fn item(world: &mut World, id: &str, count: i64) {
        let item = MenuItem {
            available: true,
            activatable: true,
            count,
            ..Default::default()
        };
        world.menu.insert(id.into(), item);
    }

    fn npc(world: &mut World, id: i32, name: &str, x: i32, hp: i32) {
        spawn(
            world,
            ShipCreateCommand {
                userId: id,
                userName: format!("-=[ {name} ]=-"),
                npc: true,
                x,
                y: 1000,
                ..Default::default()
            },
        );
        world.ships.get_mut(&id).unwrap().hull = Some((i64::from(hp), 100));
    }

    fn wave(world: &mut World, wave: i32) {
        let waves = EternalBlacklightWaveInfoCommand {
            currentWave: wave,
            furthestWave: wave,
        };
        world.apply(&Message::EternalBlacklightWaveInfoCommand(waves), 0);
    }

    fn profile() -> Profile {
        Profile {
            module: ModuleKind::EternalBlacklight,
            ..Profile::default()
        }
    }

    fn tick(ebg: &mut EternalBlacklight, world: &World, profile: &Profile, now: Ms) -> Orders {
        gate_tick(ebg, world, profile, &Setup::default(), now)
    }

    fn status(ebg: &EternalBlacklight) -> String {
        ebg.status(&profile()).unwrap_or_default()
    }

    #[test]
    fn cornered_npcs_are_cleaned_up_from_the_corner_attack_radius() {
        let mut profile = profile();
        let ebg = EternalBlacklight::new(1);
        let tuning = |p: &Profile| ebg.kind().fight_setup(p).tuning.corner_radius;
        assert_eq!(tuning(&profile), Some(599));
        profile.eternal_blacklight.corner_attack_radius = 800;
        assert_eq!(tuning(&profile), Some(800));
    }

    #[test]
    fn it_goes_to_the_bl_ring_spawns_the_portal_with_a_cpu_and_jumps_it() {
        let profile = profile();
        let atlas = Default::default();
        let mut ebg = EternalBlacklight::new(1);
        // Elsewhere: to the company's BL map.
        let away = world(2, 2);
        tick(&mut ebg, &away, &profile, 0);
        assert_eq!(ebg.travel(&away, &profile, &atlas, 0), Some(307));
        assert_eq!(status(&ebg), "[EBG] traveling: traveling to BL ring (307)");
        // On it: the CPU, not again while the portal's awaited; the CPUs as many after (the use
        // didn't take): again.
        let mut bl = world(307, 2);
        item(&mut bl, CPU, 3);
        let orders = tick(&mut ebg, &bl, &profile, 1000);
        assert_eq!(orders.use_items, [CPU]);
        assert_eq!(status(&ebg), "[EBG] waiting portal: spawning EBG portal");
        assert!(tick(&mut ebg, &bl, &profile, 9000).use_items.is_empty());
        assert_eq!(tick(&mut ebg, &bl, &profile, 31_000).use_items, [CPU]);
        // A regular portal isn't it; the CPU spent with none seen: no other used.
        let portal = |design| Portal {
            x: 1300,
            y: 1000,
            design,
        };
        bl.portals.insert(1, portal(1));
        item(&mut bl, CPU, 2);
        assert!(tick(&mut ebg, &bl, &profile, 61_000).use_items.is_empty());
        assert!(tick(&mut ebg, &bl, &profile, 200_000).use_items.is_empty());
        assert_eq!(
            status(&ebg),
            "[EBG] waiting portal: CPU used, EBG portal not recognised"
        );
        // The spawned one: to it, then through.
        bl.portals.insert(2, portal(PORTAL_DESIGN));
        let orders = tick(&mut ebg, &bl, &profile, 201_000);
        assert!(orders.use_items.is_empty());
        assert_eq!(orders.move_to, Some((1300, 1000)));
        assert_eq!(status(&ebg), "[EBG] jumping: jumping to EBG");
        bl.hero.as_mut().unwrap().motion = Motion::still(1300, 1000);
        assert!(tick(&mut ebg, &bl, &profile, 202_000).jump);
        // Inside it comes back on the spot.
        assert!(ebg.revive_in_gate(&world(460, 2)));
    }

    #[test]
    fn with_the_company_not_known_yet_it_waits_rather_than_going_to_mmos_ring() {
        let profile = profile();
        let atlas = Default::default();
        let mut ebg = EternalBlacklight::new(1);
        let unknown = world(306, 0);
        assert!(!Ebg::on_ring(&unknown));
        assert_eq!(ebg.travel(&unknown, &profile, &atlas, 0), None);
    }

    #[test]
    fn out_of_cpus_with_no_portal_its_action_is_taken() {
        let mut profile = profile();
        profile.eternal_blacklight.low_cpu.fallback.action = NoAttemptsAction::StopBot;
        let mut ebg = EternalBlacklight::new(1);
        let mut bl = world(306, 1);
        item(&mut bl, CPU, 0);
        tick(&mut ebg, &bl, &profile, 0);
        assert_eq!(status(&ebg), "[EBG] waiting portal: no CPU");
        let orders = tick(&mut ebg, &bl, &profile, 30_000);
        assert!(matches!(&orders.ask[..], [FleetAsk::Pause(s)] if s == "out of CPUs, stopped"));
        // The gate's own count says there are some.
        bl.apply(
            &Message::EternalBlacklightInfoCommand(EternalBlacklightInfoCommand {
                cpuInfoCommand: Some(Box::new(
                    orbiter_protocol::EternalBlacklightCpuInfoCommand { cpuCount: 2 },
                )),
                ..Default::default()
            }),
            31_000,
        );
        assert_eq!(bl.ebg.cpus, Some(2));
        tick(&mut ebg, &bl, &profile, 31_000);
        assert_eq!(status(&ebg), "[EBG] waiting portal: spawning EBG portal");
    }

    #[test]
    fn boosters_are_picked_by_priority_never_at_99_the_higher_percentage_between_equals() {
        use Booster::*;
        let mut p = EbgBoosterPriority::default();
        assert_eq!(
            pick(&p, &[(SHIELD, 5), (DMG_LASER, 3), (DAMAGE, 4)]),
            Some(3)
        );
        assert_eq!(
            pick(&p, &[(SHIELD, 5), (DMG_LASER, 5), (DAMAGE, 4)]),
            Some(2)
        );
        p.shield = 99;
        assert_eq!(pick(&p, &[(SHIELD, 5)]), None);
        // From the server's offer, with points to spend; not again at once.
        let profile = profile();
        let mut ebg = EternalBlacklight::new(1);
        let mut w = world(460, 1);
        let offer = |kind, value| {
            Some(Box::new(EternalBlacklightBoosterCommand {
                boosterType: kind,
                value,
            }))
        };
        let info = EternalBlacklightBoosterInfoCommand {
            option1: offer(SPEED, 10),
            option2: offer(HITPOINTS, 10),
            option3: offer(SHIELD, 10),
            skillPointInfo: Some(Box::new(EternalBlacklightSkillPointInfoCommand {
                skillPoint: 1,
            })),
            ..Default::default()
        };
        w.apply(
            &Message::EternalBlacklightBoosterInfoCommand(info.clone()),
            0,
        );
        assert_eq!(
            tick(&mut ebg, &w, &profile, 0).requests,
            [requests::ebg_option(2)]
        );
        assert!(tick(&mut ebg, &w, &profile, 1000).requests.is_empty());
        assert_eq!(
            tick(&mut ebg, &w, &profile, 6000).requests,
            [requests::ebg_option(2)]
        );
        // No points: nothing.
        w.ebg.points = 0;
        assert!(tick(&mut ebg, &w, &profile, 20_000).requests.is_empty());
    }

    #[test]
    fn energy_leech_fires_once_on_each_listed_wave_while_attacking() {
        let mut profile = profile();
        profile.eternal_blacklight.energy_leech_waves = "3, 5;7".into();
        assert_eq!(leech_waves("3, 5;7 x").collect::<Vec<_>>(), [3, 5, 7]);
        let mut ebg = EternalBlacklight::new(1);
        let mut w = world(460, 1);
        item(&mut w, LEECH, 1);
        npc(&mut w, 10, "Kristallin", 2000, 100);
        w.attacking = Some(10);
        wave(&mut w, 2);
        assert!(tick(&mut ebg, &w, &profile, 0).use_items.is_empty());
        wave(&mut w, 3);
        assert_eq!(tick(&mut ebg, &w, &profile, 1000).use_items, [LEECH]);
        assert!(tick(&mut ebg, &w, &profile, 2000).use_items.is_empty());
        // Not attacking: held until it is.
        wave(&mut w, 5);
        w.attacking = None;
        assert!(tick(&mut ebg, &w, &profile, 3000).use_items.is_empty());
        w.attacking = Some(10);
        assert_eq!(tick(&mut ebg, &w, &profile, 4000).use_items, [LEECH]);
    }

    #[test]
    fn at_the_suicide_wave_it_flies_to_the_middle_unfiring_in_its_config() {
        let profile = profile();
        let mut ebg = EternalBlacklight::new(1);
        let mut w = world(460, 1);
        npc(&mut w, 10, "Kristallin", 2000, 100);
        wave(&mut w, 102);
        let orders = tick(&mut ebg, &w, &profile, 0);
        assert_ne!(orders.mode, Some(profile.eternal_blacklight.suicide_mode));
        assert!(!ebg.pet_away(&w));
        wave(&mut w, 103);
        let orders = tick(&mut ebg, &w, &profile, 1000);
        assert_eq!(orders.mode, Some(profile.eternal_blacklight.suicide_mode));
        assert!(orders.stop_firing || w.attacking.is_none());
        assert_eq!(orders.fire, None);
        assert_eq!(orders.move_to, Some((10_500, 6550)));
        assert!(ebg.pet_away(&w));
        assert_eq!(status(&ebg), "[EBG] inside: suiciding (center)");
    }

    #[test]
    fn the_strokelight_config_is_on_below_its_hp_until_25_s_after_it_is_gone() {
        let profile = profile();
        let strokelight = profile.eternal_blacklight.strokelight_mode;
        let mut ebg = EternalBlacklight::new(1);
        let mut w = world(460, 1);
        npc(&mut w, 10, STROKELIGHT, 2000, 50);
        assert_ne!(tick(&mut ebg, &w, &profile, 0).mode, Some(strokelight));
        w.ships.get_mut(&10).unwrap().hull = Some((10, 100));
        assert_eq!(tick(&mut ebg, &w, &profile, 1000).mode, Some(strokelight));
        w.ships.remove(&10);
        npc(&mut w, 11, "Kristallin", 2000, 100);
        assert_eq!(tick(&mut ebg, &w, &profile, 2000).mode, Some(strokelight));
        assert_eq!(tick(&mut ebg, &w, &profile, 4000).mode, Some(strokelight));
        assert_ne!(tick(&mut ebg, &w, &profile, 4500).mode, Some(strokelight));
    }

    #[test]
    fn a_strokelight_spawning_is_locked_on_with_the_setting() {
        let mut profile = profile();
        profile.eternal_blacklight.double_lock_on_spawn = true;
        let mut ebg = EternalBlacklight::new(1);
        let mut w = world(460, 1);
        npc(&mut w, 10, "Kristallin", 1500, 100);
        tick(&mut ebg, &w, &profile, 0);
        npc(&mut w, 11, SEEKER, 1800, 100);
        let orders = tick(&mut ebg, &w, &profile, 5000);
        assert_eq!(orders.select.map(|s| s.target), Some(11));
    }

    #[test]
    fn a_spawn_in_a_later_run_is_locked_on_though_its_id_came_before() {
        let mut profile = profile();
        profile.eternal_blacklight.double_lock_on_spawn = true;
        let mut ebg = EternalBlacklight::new(1);
        let run = |ebg: &mut EternalBlacklight, at: Ms| {
            let mut w = world(460, 1);
            npc(&mut w, 10, "Kristallin", 1500, 100);
            tick(ebg, &w, &profile, at);
            npc(&mut w, 11, SEEKER, 1800, 100);
            tick(ebg, &w, &profile, at + 5000).select.map(|s| s.target)
        };
        assert_eq!(run(&mut ebg, 0), Some(11));
        // Out of the gate long enough for the run to end.
        let out = world(1, 1);
        for at in [10_000, 12_000, 14_000] {
            tick(&mut ebg, &out, &profile, at);
        }
        assert_eq!(run(&mut ebg, 20_000), Some(11));
    }

    #[test]
    fn orcus_on_a_flagged_target_attacked_near() {
        let mut profile = profile();
        let row = NpcRow {
            kill: true,
            flags: vec![NpcFlag::UseOrcus],
            ..NpcRow::default()
        };
        profile
            .npc_killer
            .npcs
            .insert(npc_key("-=[ Kristallon ]=-"), row);
        let mut ebg = EternalBlacklight::new(1);
        let mut w = world(460, 1);
        item(&mut w, ORCUS, 1);
        npc(&mut w, 10, "Kristallon", 1500, 100);
        assert!(tick(&mut ebg, &w, &profile, 0).use_items.is_empty());
        w.attacking = Some(10);
        assert_eq!(tick(&mut ebg, &w, &profile, 1000).use_items, [ORCUS]);
        // Too far.
        w.ships.get_mut(&10).unwrap().motion = Motion::still(5000, 1000);
        assert!(tick(&mut ebg, &w, &profile, 3000).use_items.is_empty());
    }

    #[test]
    fn after_a_run_it_pauses_then_once_more_landing_on_a_base() {
        let profile = profile();
        let mut ebg = EternalBlacklight::new(1);
        let mut inside = world(460, 1);
        item(&mut inside, CPU, 3);
        tick(&mut ebg, &inside, &profile, 0);
        // Out: a map change in between isn't the end; 1.5 s off is.
        let mut ring = world(306, 1);
        item(&mut ring, CPU, 3);
        tick(&mut ebg, &ring, &profile, 1000);
        assert_eq!(
            ebg.travel(&ring, &profile, &Default::default(), 1000),
            Some(306)
        );
        tick(&mut ebg, &ring, &profile, 2600);
        assert_eq!(status(&ebg), "[EBG] paused: post-run cooldown");
        assert_eq!(ebg.travel(&ring, &profile, &Default::default(), 2600), None);
        tick(&mut ebg, &ring, &profile, 12_600);
        assert_eq!(status(&ebg), "[EBG] paused: paused 20s");
        tick(&mut ebg, &ring, &profile, 33_000);
        assert_eq!(status(&ebg), "[EBG] waiting portal: spawning EBG portal");
        // Landing on 1-1: once more.
        let mut home = world(1, 1);
        item(&mut home, CPU, 3);
        tick(&mut ebg, &home, &profile, 40_000);
        assert_eq!(status(&ebg), "[EBG] paused: waiting at base");
        tick(&mut ebg, &home, &profile, 71_000);
        assert_eq!(
            ebg.travel(&home, &profile, &Default::default(), 71_000),
            Some(306)
        );
    }

    #[test]
    fn play_safe_the_safety_runs_off_the_ring_and_the_bases() {
        let mut profile = profile();
        let mut ebg = EternalBlacklight::new(1);
        let mut away = world(2, 1);
        item(&mut away, CPU, 3);
        tick(&mut ebg, &away, &profile, 0);
        assert!(ebg.safety(&away));
        let mut ring = world(306, 1);
        item(&mut ring, CPU, 3);
        tick(&mut ebg, &ring, &profile, 1000);
        assert!(!ebg.safety(&ring));
        profile.eternal_blacklight.play_safe = false;
        tick(&mut ebg, &away, &profile, 2000);
        assert!(!ebg.safety(&away));
    }

    #[test]
    fn the_cloak_is_used_on_the_ring_else_one_bought() {
        let mut profile = profile();
        profile.eternal_blacklight.cloak_outside_gate = true;
        let mut ebg = EternalBlacklight::new(1);
        let mut ring = world(306, 1);
        item(&mut ring, CPU, 3);
        let orders = tick(&mut ebg, &ring, &profile, 0);
        assert_eq!(orders.buy.as_deref(), Some(CLOAK_BUY));
        assert_eq!(tick(&mut ebg, &ring, &profile, 1000).buy, None);
        // Bought, not landed yet: none bought again.
        ring.shop.bought.insert(CLOAK_BUY.into(), 1500);
        assert_eq!(tick(&mut ebg, &ring, &profile, 20_000).buy, None);
        // One held but not usable here: none bought.
        item(&mut ring, CLOAK, 1);
        ring.menu.get_mut(CLOAK).unwrap().available = false;
        assert_eq!(tick(&mut ebg, &ring, &profile, 40_000).buy, None);
        ring.menu.remove(CLOAK);
        item(&mut ring, CLOAK_BUY, 1);
        let orders = tick(&mut ebg, &ring, &profile, 41_000);
        assert!(orders.use_items.contains(&CLOAK_BUY.to_owned()));
        // Used, none held: one bought again.
        ring.menu.remove(CLOAK_BUY);
        assert_eq!(
            tick(&mut ebg, &ring, &profile, 60_000).buy.as_deref(),
            Some(CLOAK_BUY)
        );
        // Cloaked: nothing more.
        ring.hero.as_mut().unwrap().cloaked = true;
        let orders = tick(&mut ebg, &ring, &profile, 80_000);
        assert!(!orders.use_items.contains(&CLOAK_BUY.to_owned()) && orders.buy.is_none());
    }

    #[test]
    fn an_uber_kristallon_is_led_to_the_other_corner_with_one_gone_to_a_corner() {
        let (w, h) = (21_000.0, 13_100.0);
        let gone = Uber {
            id: 1,
            at: (500.0, 500.0),
            hp: 0.2,
        };
        let me = Uber {
            id: 2,
            at: (8000.0, 5000.0),
            hp: 0.3,
        };
        let at = drag_point(me, &[gone, me], w, h).expect("led");
        // Towards the bottom right, 750 ahead.
        assert!(at.0 > 8000 && at.1 > 5000);
        assert!((distance(at, (8000, 5000)) - 750.0).abs() < 2.0);
        // Over on the other side already, above 35 %, at 25 % or less, or alone: not led.
        assert_eq!(
            drag_point(
                Uber {
                    at: (19_000.0, 12_000.0),
                    ..me
                },
                &[gone],
                w,
                h
            ),
            None
        );
        assert_eq!(drag_point(Uber { hp: 0.5, ..me }, &[gone], w, h), None);
        assert_eq!(drag_point(Uber { hp: 0.25, ..me }, &[gone], w, h), None);
        assert_eq!(drag_point(me, &[me], w, h), None);
    }

    #[test]
    fn the_gates_info_is_read() {
        let mut w = world(460, 1);
        wave(&mut w, 12);
        assert_eq!((w.ebg.wave, w.ebg.furthest_wave), (12, 12));
        let info = EternalBlacklightInfoCommand {
            waveInfo: Some(Box::new(EternalBlacklightWaveInfoCommand {
                currentWave: 1,
                furthestWave: 40,
            })),
            ..Default::default()
        };
        w.apply(&Message::EternalBlacklightInfoCommand(info), 0);
        assert_eq!((w.ebg.wave, w.ebg.furthest_wave), (1, 40));
    }
}
