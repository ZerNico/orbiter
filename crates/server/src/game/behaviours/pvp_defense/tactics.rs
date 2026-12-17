//! PvP Defense's decisions, pure: whose attacks to answer, when to flee, when to finish off
//! instead, when a post-fight hold hands back, which portal to flee through, whom to shoot, which
//! config to switch into.

use std::collections::BTreeMap;

use crate::api::{AttackerGroup, DefenseStyle, PvpDefenseSettings, fraction};
use crate::game::world::{Hero, Ms, Ship};

/// A player of our company or a friend that hit us this recently may be shot back (destroying
/// one that stopped fighting costs honor).
pub const HONOR_SAFE: Ms = 8000;

/// The damage race counts only after this much fighting…
pub const RACE_SETTLE_S: f64 = 5.0;
/// …measured over at least this long.
const RACE_MIN_S: f64 = 3.0;
/// Losing the race below this (time to die over time to kill): flee.
pub const FLEE_TTK_RATIO: f64 = 0.45;
/// Winning it by this: the attacker count doesn't make it flee.
pub const FIGHT_ON_TTK_RATIO: f64 = 2.0;
/// Finish off: at most this many attackers, all at or below this HP and shield, ours above
/// this.
const FINISH_MAX_ATTACKERS: usize = 1;
const FINISH_ENEMY: f64 = 0.35;
const FINISH_OWN: f64 = 0.4;
/// A hold hands back with HP (and shield, with any) at this share.
const HOLD_MIN_HP_SHIELD: f64 = 0.5;
/// The base is fled to on our own X-1 and X-8 when it is this near, or nearer than the portal.
const BASE_RANGE: f64 = 6000.0;

/// A player's group: a friend (our clan, or a clan allied with ours or in a pact), another
/// company or a clan at war with ours, our company.
pub fn group(ship: &Ship, hero: &Hero) -> AttackerGroup {
    let same_clan = hero.clan_id != 0 && ship.clan_id == hero.clan_id;
    match ship.clan_friend {
        _ if same_clan => AttackerGroup::Friendly,
        Some(true) => AttackerGroup::Friendly,
        Some(false) => AttackerGroup::EnemyCompany,
        None if hero.faction != 0 && ship.faction == hero.faction => AttackerGroup::SameCompany,
        None => AttackerGroup::EnemyCompany,
    }
}

/// A player PvP Defense takes on: of another company with that group ticked, or one that hit us
/// within the last 8 s (`hit_ago`, none: never), whatever its group.
pub fn hostile(group: AttackerGroup, s: &PvpDefenseSettings, hit_ago: Option<Ms>) -> bool {
    let enemy = group == AttackerGroup::EnemyCompany && s.respond_to.contains(&group);
    enemy || hit_ago.is_some_and(|ago| ago < HONOR_SAFE)
}

/// A player PvP Defense may shoot: its group ticked, and (our company or a friend) while it
/// keeps hitting us.
pub fn may_shoot(group: AttackerGroup, s: &PvpDefenseSettings, hit_ago: Option<Ms>) -> bool {
    s.respond_to.contains(&group)
        && (group == AttackerGroup::EnemyCompany || hit_ago.is_some_and(|ago| ago < HONOR_SAFE))
}

/// Time to die over time to kill, from the damage taken and dealt over `secs` of fighting
/// (at least 3): infinite while nothing hits us.
pub fn ttk_ratio(own: f64, taken: f64, enemy: f64, dealt: f64, secs: f64) -> f64 {
    let secs = secs.max(RACE_MIN_S);
    let (taken, dealt) = (taken / secs, dealt / secs);
    if taken <= 0.0 {
        return f64::INFINITY;
    }
    let die = own / taken;
    let kill = if dealt > 0.0 {
        enemy / dealt
    } else {
        f64::INFINITY
    };
    die / kill
}

/// Why to flee now, if at all: Flee always; Fight never; Mixed at Flee below HP, at Flee at this
/// many attackers (unless clearly winning the race), or losing the race. `ratio` is NaN while
/// not yet known.
pub fn flee_reason(
    hp: f64,
    attackers: usize,
    ratio: f64,
    s: &PvpDefenseSettings,
) -> Option<String> {
    match s.style {
        DefenseStyle::Flee => return Some("flee style".into()),
        DefenseStyle::Fight => return None,
        DefenseStyle::Mixed => {}
    }
    if hp <= fraction(s.flee_hp_percent) {
        return Some(format!("hp below {}%", s.flee_hp_percent));
    }
    let known = !ratio.is_nan();
    let many = s.flee_at_attackers > 0 && attackers >= s.flee_at_attackers as usize;
    if many && !(known && ratio >= FIGHT_ON_TTK_RATIO) {
        return Some(format!("{attackers} attackers"));
    }
    (known && ratio < FLEE_TTK_RATIO).then(|| format!("losing the damage race ({ratio:.2})"))
}

/// Fight on instead of fleeing: Finish off instead of fleeing on, one attacker near at most
/// 35% HP and shield, ours above 40%.
pub fn finish_off(attackers: usize, enemy: f64, own: f64, s: &PvpDefenseSettings) -> bool {
    s.finish_off
        && (1..=FINISH_MAX_ATTACKERS).contains(&attackers)
        && enemy <= FINISH_ENEMY
        && own >= FINISH_OWN
}

/// A post-fight hold's next step.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HoldStep {
    Wait,
    Resume,
    Release,
}

/// Back to the fight when a hostile came back; handed back once quiet for Hold after a fight for
/// with no hostile near and HP (and the shield, with any) at half; else waiting.
pub fn hold_step(
    reengage: bool,
    quiet_s: f64,
    hp: f64,
    shield: Option<f64>,
    hostile_near: bool,
    s: &PvpDefenseSettings,
) -> HoldStep {
    if reengage {
        HoldStep::Resume
    } else if quiet_s < f64::from(s.post_fight_hold_s) || hostile_near {
        HoldStep::Wait
    } else if hp >= HOLD_MIN_HP_SHIELD && shield.is_none_or(|s| s >= HOLD_MIN_HP_SHIELD) {
        HoldStep::Release
    } else {
        HoldStep::Wait
    }
}

/// A portal to flee through.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Gate {
    pub at: (i32, i32),
    /// It leads nearer our company's home map.
    pub toward_home: bool,
    /// It leads back where attackers were left; where we came from.
    pub hostile: bool,
    pub came_from: bool,
}

/// The portal to flee through, never back where attackers were left while another will do: the
/// nearest toward home, not where we came from; else the one nearest us for its distance from
/// the chaser, not where we came from; else the first not hostile; else the nearest.
pub fn pick_gate(gates: &[Gate], here: (i32, i32), chaser: Option<(i32, i32)>) -> Option<Gate> {
    let d = |a: (i32, i32), b: (i32, i32)| f64::from(a.0 - b.0).hypot(f64::from(a.1 - b.1));
    let by = |f: &dyn Fn(&Gate) -> f64, g: &mut dyn Iterator<Item = Gate>| {
        g.min_by(|a, b| f(a).total_cmp(&f(b)))
    };
    let fresh = || gates.iter().copied().filter(|g| !g.hostile && !g.came_from);
    let near = |g: &Gate| d(g.at, here);
    by(&near, &mut fresh().filter(|g| g.toward_home))
        .or_else(|| {
            let lead = |g: &Gate| d(g.at, here) - chaser.map_or(0.0, |c| d(g.at, c));
            by(&lead, &mut fresh())
        })
        .or_else(|| gates.iter().copied().find(|g| !g.hostile))
        .or_else(|| by(&near, &mut gates.iter().copied()))
}

/// Fleeing to the base on our own X-1 or X-8: it is within 6000, or nearer than the portal.
pub fn prefer_base(base: f64, portal: f64) -> bool {
    base <= BASE_RANGE.max(portal)
}

/// Damage that kills `hp` behind `shield`: the shield takes 80% of each hit, the hull 20%.
pub fn damage_to_kill(hp: f64, shield: f64) -> f64 {
    const HULL: f64 = 0.2;
    let strip = shield / (1.0 - HULL);
    if hp <= HULL * strip {
        hp / HULL
    } else {
        strip + hp - HULL * strip
    }
}

/// A player's threat: the damage it did us, decaying by e every 5 s. `(value, at)`.
pub type Threat = (f64, Ms);
const THREAT_DECAY_MS: f64 = 5000.0;

/// A threat's value at `now`.
pub fn threat(t: Threat, now: Ms) -> f64 {
    t.0 * (-(now.saturating_sub(t.1) as f64) / THREAT_DECAY_MS).exp()
}

/// A threat after a hit of `damage`.
pub fn add_threat(was: Option<Threat>, damage: f64, now: Ms) -> Threat {
    (was.map_or(0.0, |w| threat(w, now)) + damage, now)
}

/// Scored targeting's weights: time to kill 1, threat 0.5, distance 0.5; finish off below 20%
/// HP; ISH or Fortify 0.5 worse; switch only when 0.3 better; a target running away given up
/// after 5 s.
const W_TTK: f64 = 1.0;
const W_THREAT: f64 = 0.5;
const W_DIST: f64 = 0.5;
const FINISH_HP: f64 = 0.2;
const TANK_PENALTY: f64 = 0.5;
const SWITCH_MARGIN: f64 = 0.3;
const CHASE_LIMIT_S: f64 = 5.0;
/// Beyond the lasers' range a target counts as farther, and as running when it gets farther
/// and is faster than us.
const IN_RANGE: f64 = 600.0;

/// A target for the scorer.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Cand {
    pub id: i32,
    pub hp: f64,
    pub shield: f64,
    /// Its hull share.
    pub hp_share: f64,
    pub dist: f64,
    pub threat: f64,
    /// Faster than us.
    pub faster: bool,
    /// Under an Insta-shield or Fortify.
    pub tank: bool,
}

/// Scored targeting, lowest wins: the time to kill (over the quickest's), less the threat (over
/// the greatest), the distance past the lasers' range (in thousands, one more while it runs),
/// ISH or Fortify, a finish-off bonus. The current target stays unless another beats it by the
/// margin (three times it while the current is nearly dead); one running away longer than the
/// chase limit is given up.
#[derive(Debug, Default)]
pub struct Scorer {
    last_dist: BTreeMap<i32, f64>,
    chase_s: f64,
    last_eval: Option<Ms>,
}

impl Scorer {
    pub fn pick(&mut self, cands: &[Cand], current: Option<i32>, now: Ms) -> Option<i32> {
        if cands.is_empty() {
            return None;
        }
        let ttk: Vec<f64> = (cands.iter())
            .map(|c| damage_to_kill(c.hp, c.shield))
            .collect();
        let min_ttk = ttk.iter().copied().fold(f64::MAX, f64::min).max(1.0);
        let max_threat = cands.iter().map(|c| c.threat).fold(1.0, f64::max);
        let dt = (self.last_eval).map_or(0.0, |at| now.saturating_sub(at) as f64 / 1000.0);
        self.last_eval = Some(now);
        let finishing = |c: &Cand| c.hp_share < FINISH_HP;
        let mut cur = None;
        let mut scores = Vec::with_capacity(cands.len());
        for (i, c) in cands.iter().enumerate() {
            let running = c.dist > IN_RANGE
                && (self.last_dist.get(&c.id)).is_some_and(|&was| c.dist > was + 1.0)
                && c.faster;
            let away = (c.dist - IN_RANGE).max(0.0) / 1000.0 + f64::from(u8::from(running));
            let mut score = W_TTK * ttk[i] / min_ttk - W_THREAT * c.threat / max_threat
                + W_DIST * away
                + if c.tank { TANK_PENALTY } else { 0.0 }
                - if finishing(c) { 3.0 } else { 0.0 };
            if Some(c.id) == current {
                cur = Some(i);
                self.chase_s = if running { self.chase_s + dt } else { 0.0 };
                if self.chase_s > CHASE_LIMIT_S {
                    score += 100.0;
                }
            }
            scores.push(score);
        }
        for c in cands {
            self.last_dist.insert(c.id, c.dist);
        }
        let best = (0..scores.len())
            .reduce(|b, i| if scores[i] < scores[b] { i } else { b })
            .unwrap_or(0);
        if let Some(cur) = cur {
            let margin = SWITCH_MARGIN * if finishing(&cands[cur]) { 3.0 } else { 1.0 };
            if scores[best] > scores[cur] - margin {
                return Some(cands[cur].id);
            }
        }
        if Some(best) != cur {
            self.chase_s = 0.0;
        }
        Some(cands[best].id)
    }
}

/// SAB below half our shield, while the target's is at a tenth or more.
const SAB_OWN_SHIELD: f64 = 0.5;
const SAB_MIN_ENEMY_SHIELD: f64 = 0.1;

/// Use SAB now: Use SAB-50 on, our shield below half, the target's at a tenth or more.
pub fn want_sab(own_shield: f64, enemy_shield: f64, s: &PvpDefenseSettings) -> bool {
    s.use_sab && own_shield < SAB_OWN_SHIELD && enemy_shield >= SAB_MIN_ENEMY_SHIELD
}

/// Switch to the other config below this share of the current one's shield…
pub const SWITCH_CONFIG_SHIELD: f64 = 0.17;

/// …when the other holds 25 points more (one not seen this fight counts as full).
pub fn switch_for_shield(current: f64, other: f64, below: f64) -> bool {
    if below <= 0.0 || current >= below {
        return false;
    }
    let other = if other.is_nan() { 1.0 } else { other };
    other > current + 0.25
}

/// Why a config switch is refused.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Refusal {
    UnknownShield,
    NoShield,
    NotHarder,
    LowHp,
    OutOfRange,
    ShieldLeft,
    UnknownVolley,
    Crowded,
    UnknownRace,
    RaceLost,
}

/// Why a switch into the `target` config is refused (`None`: allowed), from both configs'
/// shields at most (NaN: not seen), whether the target has a shield generator (`None`: not
/// known), and both configs' speeds. One with (almost) no shield (a tenth of ours or less) is
/// refused, but for fleeing into a no-shield flee config 10% faster; one whose shield isn't
/// known is too while ours has one.
pub fn config_guard(
    target_shield: f64,
    has_shield: Option<bool>,
    current_shield: f64,
    speeds: (f64, f64),
    flee: bool,
) -> Option<Refusal> {
    if target_shield.is_nan() && has_shield != Some(true) && current_shield > 0.0 {
        return Some(Refusal::UnknownShield);
    }
    let no_shield = !target_shield.is_nan()
        && !current_shield.is_nan()
        && current_shield > 0.0
        && target_shield <= current_shield * 0.1;
    (no_shield && !(flee && speeds.0 >= speeds.1 * 1.1)).then_some(Refusal::NoShield)
}

/// The no-shield config's burst: it hits 15% harder a volley (when both are known), HP at half,
/// the attacker in laser range, our shield spent to `spent`.
pub fn damage_switch_refusal(
    volleys: (f64, f64),
    hp: f64,
    in_range: bool,
    shield: f64,
    spent: f64,
) -> Option<Refusal> {
    let (target, current) = volleys;
    let unknown = target.is_nan() || current.is_nan();
    if !unknown && target < current * 1.15 {
        Some(Refusal::NotHarder)
    } else if hp < 0.5 {
        Some(Refusal::LowHp)
    } else if !in_range {
        Some(Refusal::OutOfRange)
    } else if shield > spent {
        Some(if unknown {
            Refusal::UnknownVolley
        } else {
            Refusal::ShieldLeft
        })
    } else {
        None
    }
}

/// The burst's race: the time to strip the attacker with the target config's damage, and the
/// time the damage on us needs to kill our hull. `dps`: taken, dealt by lasers, dealt otherwise;
/// `volleys`: the target config's, the current one's; `multiplier`: the laser ammo's.
pub fn damage_race(
    enemy: f64,
    own_hp: f64,
    dps: (f64, f64, f64),
    volleys: (f64, f64),
    multiplier: u32,
) -> (f64, f64) {
    let (taken, laser, other) = dps;
    let (target, current) = volleys;
    let ratio = if target > 0.0 && current > 0.0 {
        target / current
    } else {
        f64::NAN
    };
    let dealt = if laser > 0.0 && !ratio.is_nan() {
        laser * ratio + other
    } else if target > 0.0 {
        target * f64::from(multiplier) + other
    } else {
        f64::NAN
    };
    let kill = if dealt > 0.0 { enemy / dealt } else { f64::NAN };
    let die = if taken > 0.0 {
        own_hp / taken
    } else {
        f64::INFINITY
    };
    (kill, die)
}

/// The burst only against one attacker within 1500, the race known and won by `margin`.
pub fn race_refusal(kill: f64, die: f64, margin: f64, attackers: usize) -> Option<Refusal> {
    if attackers > 1 {
        Some(Refusal::Crowded)
    } else if kill.is_nan() {
        Some(Refusal::UnknownRace)
    } else if kill <= die * margin {
        None
    } else {
        Some(Refusal::RaceLost)
    }
}

/// Both configs' volleys, one not learned yet from the other's by their laser counts (neither:
/// the counts themselves).
pub fn guard_volleys(learned: (f64, f64), lasers: Option<(u32, u32)>) -> (f64, f64) {
    let (v0, v1) = learned;
    let Some((n0, n1)) = lasers else {
        return learned;
    };
    let (n0, n1) = (f64::from(n0), f64::from(n1));
    let scaled = |v: f64, by: f64, of: f64| if of > 0.0 { v * by / of } else { f64::NAN };
    match (v0.is_nan(), v1.is_nan()) {
        (false, false) => learned,
        (true, true) => (n0, n1),
        (true, false) => (scaled(v1, n0, n1), v1),
        (false, true) => (v0, scaled(v0, n1, n0)),
    }
}

/// A rooting ability (Fortify) only with no enemy player within 700 and no enemy mine within
/// 400, and not while kiting.
const FORTIFY_SAFE: f64 = 700.0;
const FORTIFY_MINE: f64 = 400.0;

pub fn root_ok(s: &PvpDefenseSettings, hostile: f64, mine: f64, kiting: bool) -> bool {
    s.use_fortify && !kiting && hostile >= FORTIFY_SAFE && mine >= FORTIFY_MINE
}

/// The mines that do damage, by `AddMineCommand.typeId`.
pub fn damage_mine(kind: i32) -> bool {
    matches!(kind, 1 | 4 | 10 | 11 | 18)
}

/// A mine first seen `seen` at `at` is ours when we laid one within 400 of it from 200 ms after
/// to 2.5 s before: `drops` are when and where.
pub fn own_mine(at: (i32, i32), seen: Ms, drops: &[(Ms, (i32, i32))]) -> bool {
    drops.iter().any(|&(when, from)| {
        seen.saturating_sub(when) <= 2500
            && seen + 200 >= when
            && f64::from(at.0 - from.0).hypot(f64::from(at.1 - from.1)) <= 400.0
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mixed() -> PvpDefenseSettings {
        PvpDefenseSettings::default()
    }

    #[test]
    fn answers_only_the_ticked_groups_and_friends_only_while_they_hit() {
        use AttackerGroup::*;
        let mut s = mixed();
        assert_eq!(s.respond_to, [EnemyCompany]);
        // An enemy: taken on and shot, hit or not.
        assert!(hostile(EnemyCompany, &s, None) && may_shoot(EnemyCompany, &s, None));
        // Our company hitting us: taken on (fled from), never shot while unticked.
        assert!(!hostile(SameCompany, &s, None));
        assert!(hostile(SameCompany, &s, Some(1000)));
        assert!(!may_shoot(SameCompany, &s, Some(1000)));
        // Ticked: shot only while it keeps hitting.
        s.respond_to = vec![EnemyCompany, SameCompany, Friendly];
        assert!(may_shoot(Friendly, &s, Some(7999)));
        assert!(!may_shoot(Friendly, &s, Some(8000)));
        assert!(!may_shoot(SameCompany, &s, None));
        // Enemies unticked: only one that hit us is taken on, and never shot.
        s.respond_to = vec![SameCompany];
        assert!(!hostile(EnemyCompany, &s, None));
        assert!(hostile(EnemyCompany, &s, Some(10)));
        assert!(!may_shoot(EnemyCompany, &s, Some(10)));
    }

    #[test]
    fn the_race_is_time_to_die_over_time_to_kill() {
        // 10,000 taken and 20,000 dealt over 10 s: we die in 100 s, they in 25 s.
        assert_eq!(
            ttk_ratio(100_000.0, 10_000.0, 50_000.0, 20_000.0, 10.0),
            4.0
        );
        // Nothing dealt: a race never won; nothing taken: never lost.
        assert_eq!(ttk_ratio(100_000.0, 10_000.0, 50_000.0, 0.0, 10.0), 0.0);
        assert_eq!(ttk_ratio(1.0, 0.0, 1.0, 1.0, 10.0), f64::INFINITY);
        // A short fight counts as 3 s.
        assert_eq!(
            ttk_ratio(30.0, 10.0, 30.0, 10.0, 1.0),
            ttk_ratio(30.0, 10.0, 30.0, 10.0, 3.0)
        );
    }

    #[test]
    fn mixed_flees_at_low_hp_two_attackers_or_a_lost_race() {
        let s = mixed();
        assert_eq!(flee_reason(0.5, 1, f64::NAN, &s), None);
        assert!(flee_reason(0.1, 1, f64::NAN, &s).is_some());
        assert!(flee_reason(0.5, 2, f64::NAN, &s).is_some());
        // Clearly winning: two attackers are fought.
        assert_eq!(flee_reason(0.5, 2, 2.5, &s), None);
        assert!(flee_reason(0.5, 2, 1.5, &s).is_some());
        // Losing the race alone.
        assert!(flee_reason(0.5, 1, 0.4, &s).is_some());
        assert_eq!(flee_reason(0.5, 1, 0.5, &s), None);
        // 0: never by the count.
        let s = PvpDefenseSettings {
            flee_at_attackers: 0,
            ..mixed()
        };
        assert_eq!(flee_reason(0.5, 5, f64::NAN, &s), None);
    }

    #[test]
    fn flee_flees_at_once_and_fight_never() {
        let flee = PvpDefenseSettings {
            style: DefenseStyle::Flee,
            ..mixed()
        };
        assert!(flee_reason(1.0, 1, 5.0, &flee).is_some());
        let fight = PvpDefenseSettings {
            style: DefenseStyle::Fight,
            ..mixed()
        };
        assert_eq!(flee_reason(0.01, 6, 0.01, &fight), None);
    }

    #[test]
    fn finishes_off_one_weak_attacker_while_healthy() {
        let s = mixed();
        assert!(finish_off(1, 0.3, 0.5, &s));
        assert!(!finish_off(0, 0.3, 0.5, &s));
        assert!(!finish_off(2, 0.3, 0.5, &s));
        assert!(!finish_off(1, 0.4, 0.5, &s));
        assert!(!finish_off(1, 0.3, 0.3, &s));
        let off = PvpDefenseSettings {
            finish_off: false,
            ..mixed()
        };
        assert!(!finish_off(1, 0.3, 0.5, &off));
    }

    #[test]
    fn a_hold_hands_back_once_quiet_and_half_repaired() {
        let s = mixed();
        assert_eq!(hold_step(true, 0.0, 0.1, None, true, &s), HoldStep::Resume);
        assert_eq!(hold_step(false, 19.0, 1.0, None, false, &s), HoldStep::Wait);
        assert_eq!(hold_step(false, 20.0, 1.0, None, true, &s), HoldStep::Wait);
        assert_eq!(
            hold_step(false, 20.0, 1.0, Some(0.4), false, &s),
            HoldStep::Wait
        );
        assert_eq!(
            hold_step(false, 20.0, 0.5, Some(0.5), false, &s),
            HoldStep::Release
        );
        assert_eq!(
            hold_step(false, 20.0, 0.6, None, false, &s),
            HoldStep::Release
        );
    }

    #[test]
    fn flees_toward_home_else_away_from_the_chaser() {
        let gate = |x, toward_home| Gate {
            at: (x, 0),
            toward_home,
            ..Gate::default()
        };
        let gates = [gate(-1000, false), gate(3000, true), gate(5000, true)];
        assert_eq!(pick_gate(&gates, (0, 0), Some((-500, 0))), Some(gates[1]));
        // None toward home: the one we lead the chaser to most.
        let gates = [gate(-1000, false), gate(1500, false)];
        assert_eq!(pick_gate(&gates, (0, 0), Some((-500, 0))), Some(gates[1]));
        assert_eq!(pick_gate(&gates, (0, 0), Some((1000, 0))), Some(gates[0]));
        assert_eq!(pick_gate(&[], (0, 0), None), None);
        assert!(prefer_base(5000.0, 1000.0));
        assert!(prefer_base(7000.0, 8000.0));
        assert!(!prefer_base(7000.0, 1000.0));
    }

    #[test]
    fn never_flees_back_where_attackers_were_left_nor_where_it_came_from() {
        let gate = |x, toward_home, hostile, came_from| Gate {
            at: (x, 0),
            toward_home,
            hostile,
            came_from,
        };
        // Toward home but where we came from: the other one.
        let gates = [
            gate(1000, true, false, true),
            gate(-3000, false, false, false),
        ];
        assert_eq!(pick_gate(&gates, (0, 0), None), Some(gates[1]));
        // Only the way back is clear of attackers: it.
        let gates = [
            gate(1000, true, true, false),
            gate(-3000, false, false, true),
        ];
        assert_eq!(pick_gate(&gates, (0, 0), None), Some(gates[1]));
        // Every one hostile: the nearest.
        let gates = [
            gate(1000, false, true, false),
            gate(-3000, true, true, false),
        ];
        assert_eq!(pick_gate(&gates, (0, 0), None), Some(gates[0]));
    }

    #[test]
    fn damage_to_kill_counts_the_shield_taking_80_percent() {
        // No shield: the hull.
        assert_eq!(damage_to_kill(1000.0, 0.0), 1000.0);
        // 800 shield takes 1000 damage, the hull 200 of it; then the rest.
        assert!((damage_to_kill(1000.0, 800.0) - 1800.0).abs() < 1e-9);
        // A hull gone before the shield: five times it.
        assert!((damage_to_kill(100.0, 8000.0) - 500.0).abs() < 1e-9);
    }

    #[test]
    fn a_threat_decays_by_e_every_5_s() {
        let t = add_threat(None, 1000.0, 0);
        assert_eq!(threat(t, 0), 1000.0);
        assert!((threat(t, 5000) - 1000.0 / std::f64::consts::E).abs() < 1e-6);
        let t = add_threat(Some(t), 500.0, 5000);
        assert!((t.0 - (1000.0 / std::f64::consts::E + 500.0)).abs() < 1e-6);
    }

    fn cand(id: i32, hp: f64, dist: f64) -> Cand {
        Cand {
            id,
            hp,
            hp_share: 0.5,
            dist,
            ..Cand::default()
        }
    }

    #[test]
    fn the_scorer_picks_the_quickest_kill_and_keeps_its_target_by_a_margin() {
        let mut s = Scorer::default();
        let (a, b) = (cand(1, 1000.0, 500.0), cand(2, 2000.0, 500.0));
        assert_eq!(s.pick(&[a, b], None, 0), Some(1));
        // On 2: 1 is better by 1.0 (time to kill 1 against 2): switched.
        assert_eq!(s.pick(&[a, b], Some(2), 1000), Some(1));
        // Better by only 0.2: kept.
        let b = cand(2, 1200.0, 500.0);
        assert_eq!(s.pick(&[a, b], Some(2), 2000), Some(2));
        // Threat counts against: the one hurting us most.
        let b = Cand {
            threat: 5000.0,
            ..cand(2, 1400.0, 500.0)
        };
        assert_eq!(Scorer::default().pick(&[a, b], None, 0), Some(2));
        // ISH or Fortify, or far: worse; nearly dead: finished.
        let a = Cand { tank: true, ..a };
        assert_eq!(
            Scorer::default().pick(&[a, cand(2, 1200.0, 500.0)], None, 0),
            Some(2)
        );
        let a = Cand {
            hp_share: 0.1,
            ..cand(1, 1500.0, 1500.0)
        };
        assert_eq!(
            Scorer::default().pick(&[a, cand(2, 1000.0, 500.0)], None, 0),
            Some(1)
        );
        assert_eq!(Scorer::default().pick(&[], None, 0), None);
    }

    #[test]
    fn the_scorer_gives_up_a_faster_target_running_away() {
        let mut s = Scorer::default();
        let other = cand(2, 3000.0, 500.0);
        let run = |dist| Cand {
            faster: true,
            ..cand(1, 1000.0, dist)
        };
        assert_eq!(s.pick(&[run(700.0), other], Some(1), 0), Some(1));
        let mut dist = 700.0;
        let mut now = 0;
        while now < 5000 {
            now += 1000;
            dist += 100.0;
            assert_eq!(s.pick(&[run(dist), other], Some(1), now), Some(1));
        }
        // Past 5 s of running: the other.
        assert_eq!(s.pick(&[run(dist + 100.0), other], Some(1), 6000), Some(2));
    }

    #[test]
    fn sab_only_on_with_our_shield_low_and_theirs_up() {
        let on = PvpDefenseSettings {
            use_sab: true,
            ..mixed()
        };
        assert!(want_sab(0.4, 0.5, &on));
        assert!(!want_sab(0.5, 0.5, &on));
        assert!(!want_sab(0.4, 0.05, &on));
        assert!(!want_sab(0.4, 0.5, &mixed()));
    }

    #[test]
    fn switches_config_for_a_fuller_shield_below_17_percent() {
        assert!(switch_for_shield(0.1, 0.5, SWITCH_CONFIG_SHIELD));
        assert!(switch_for_shield(0.1, f64::NAN, SWITCH_CONFIG_SHIELD));
        assert!(!switch_for_shield(0.2, 1.0, SWITCH_CONFIG_SHIELD));
        assert!(!switch_for_shield(0.1, 0.3, SWITCH_CONFIG_SHIELD));
        assert!(!switch_for_shield(0.1, 1.0, 0.0));
    }

    #[test]
    fn refuses_a_switch_into_a_no_shield_config() {
        let speeds = (300.0, 300.0);
        assert_eq!(config_guard(50_000.0, None, 60_000.0, speeds, false), None);
        assert_eq!(
            config_guard(1000.0, None, 60_000.0, speeds, false),
            Some(Refusal::NoShield)
        );
        // Fleeing into a faster no-shield config: allowed.
        assert_eq!(
            config_guard(0.0, None, 60_000.0, (400.0, 300.0), true),
            None
        );
        // Not seen: refused unless the hangar shows a shield generator.
        assert_eq!(
            config_guard(f64::NAN, None, 60_000.0, speeds, false),
            Some(Refusal::UnknownShield)
        );
        assert_eq!(
            config_guard(f64::NAN, Some(true), 60_000.0, speeds, false),
            None
        );
    }

    #[test]
    fn the_no_shield_burst_needs_damage_hp_range_a_spent_shield_and_the_race() {
        let ok = damage_switch_refusal((1200.0, 1000.0), 0.6, true, 0.1, 0.15);
        assert_eq!(ok, None);
        let r = |v, hp, range, sh| damage_switch_refusal(v, hp, range, sh, 0.15);
        assert_eq!(
            r((1100.0, 1000.0), 0.6, true, 0.1),
            Some(Refusal::NotHarder)
        );
        assert_eq!(r((1200.0, 1000.0), 0.4, true, 0.1), Some(Refusal::LowHp));
        assert_eq!(
            r((1200.0, 1000.0), 0.6, false, 0.1),
            Some(Refusal::OutOfRange)
        );
        assert_eq!(
            r((1200.0, 1000.0), 0.6, true, 0.3),
            Some(Refusal::ShieldLeft)
        );
        assert_eq!(
            r((f64::NAN, 1000.0), 0.6, true, 0.3),
            Some(Refusal::UnknownVolley)
        );
        // The race: 100k with 2000 laser dps doubled by the volley ratio: 25 s to kill; 50k hull
        // at 1000 dps taken: 50 s.
        let (kill, die) = damage_race(100_000.0, 50_000.0, (1000.0, 2000.0, 0.0), (2.0, 1.0), 4);
        assert_eq!((kill, die), (25.0, 50.0));
        assert_eq!(race_refusal(kill, die, 0.9, 1), None);
        assert_eq!(race_refusal(kill, 20.0, 0.9, 1), Some(Refusal::RaceLost));
        assert_eq!(race_refusal(kill, die, 0.9, 2), Some(Refusal::Crowded));
        assert_eq!(
            race_refusal(f64::NAN, die, 0.9, 1),
            Some(Refusal::UnknownRace)
        );
    }

    #[test]
    fn a_missing_volley_comes_from_the_laser_counts() {
        assert_eq!(
            guard_volleys((f64::NAN, 100.0), Some((15, 10))),
            (150.0, 100.0)
        );
        assert_eq!(
            guard_volleys((100.0, f64::NAN), Some((10, 5))),
            (100.0, 50.0)
        );
        assert_eq!(
            guard_volleys((f64::NAN, f64::NAN), Some((15, 10))),
            (15.0, 10.0)
        );
        let (a, b) = guard_volleys((f64::NAN, 1.0), None);
        assert!(a.is_nan() && b == 1.0);
    }

    #[test]
    fn roots_only_where_standing_still_is_safe() {
        let s = mixed();
        assert!(root_ok(&s, 800.0, f64::MAX, false));
        assert!(!root_ok(&s, 600.0, f64::MAX, false));
        assert!(!root_ok(&s, 800.0, 300.0, false));
        assert!(!root_ok(&s, 800.0, f64::MAX, true));
        let off = PvpDefenseSettings {
            use_fortify: false,
            ..mixed()
        };
        assert!(!root_ok(&off, 800.0, f64::MAX, false));
    }

    #[test]
    fn a_mine_laid_here_just_now_is_ours() {
        let drops = [(1000, (0, 0))];
        assert!(own_mine((100, 100), 1500, &drops));
        assert!(own_mine((100, 100), 900, &drops));
        assert!(!own_mine((100, 100), 4000, &drops));
        assert!(!own_mine((500, 0), 1500, &drops));
        assert!(damage_mine(4) && !damage_mine(2));
    }
}
