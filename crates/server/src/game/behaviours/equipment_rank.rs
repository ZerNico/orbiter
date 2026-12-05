//! Equipment rank, for Auto Loadout: what an owned item is worth in a context.
//! - **Rolls** (an item's modifiers, `DAMAGE` 20…): a roll counts where it applies (NPC damage
//!   but in PvP, PvP and faction damage only there); a negative one that applies (damage, speed)
//!   makes the item harmful, never fitted.
//! - **Lasers**: their damage a shot per context (`laser_effects.json`: Prometheus against
//!   Blacklight aliens, Asmodeus's fervor…), a set's bonus only on the ship, by how many of it
//!   the ship's row holds.
//! - **Modules**: one per colour, by the module families (`moduleFamilies`): each ranks
//!   the modules of its colour on its rolls (`first`: the first of its codes some module carries,
//!   `sum`: the damage codes added), with the rolls a preset values besides
//!   (`moduleSecondaryPresets`); `ANY(honour)`/`ANY(xp)` pool every colour on honour or
//!   experience, `ANY(dmg)`/`ANY(pen)` weigh the set as a whole (the most damage; shield
//!   penetration up to the hull's goal first, its module multiplier counted).
//!
//! A module whose rolls aren't known (the hangar's list hasn't said them) ranks by its colour
//! alone, behind every module whose rolls are.

use std::collections::BTreeMap;
use std::sync::LazyLock;

use serde::Deserialize;

use crate::api::LoadoutContext;

/// The rolls of an item, as `(code, value)`; None: not known.
pub type Rolls<'a> = Option<&'a [(String, i32)]>;

/// Where a roll counts: NPC damage but in PvP, PvP and
/// faction damage only in PvP, any other everywhere.
pub fn applies(code: &str, ctx: LoadoutContext) -> bool {
    let pvp = ctx == LoadoutContext::Pvp;
    match code {
        "DMG_NPC" | "DAMAGE_NPC" => !pvp,
        "DMG_PVP" | "DAMAGE_PVP" | "DAMAGE_FACTIONS" => pvp,
        _ => true,
    }
}

/// The codes harmful when negative, where they apply.
const HARMFUL: [&str; 9] = [
    "SPEED",
    "DAMAGE",
    "DMG_LASER",
    "DMG_ROCKETS",
    "DMG_NPC",
    "DAMAGE_NPC",
    "DMG_PVP",
    "DAMAGE_PVP",
    "DAMAGE_FACTIONS",
];

/// The item's harmful rolls here: negative damage or speed that
/// applies.
fn harmful(rolls: Rolls<'_>, ctx: LoadoutContext) -> Vec<&str> {
    (rolls.unwrap_or_default().iter())
        .filter(|(code, v)| *v < 0 && HARMFUL.contains(&code.as_str()) && applies(code, ctx))
        .map(|(code, _)| code.as_str())
        .collect()
}

/// The same code, either spelling.
fn same(a: &str, b: &str) -> bool {
    let canonical = |c| match c {
        "DAMAGE_NPC" => "DMG_NPC",
        "DAMAGE_PVP" => "DMG_PVP",
        "XP" => "EXPERIENCE",
        c => c,
    };
    canonical(a) == canonical(b)
}

/// An item's roll on `code` (0: none).
pub fn roll(rolls: Rolls, code: &str) -> i32 {
    (rolls.unwrap_or_default().iter())
        .filter(|(c, _)| same(c, code))
        .map(|(_, v)| v)
        .sum()
}

/// A wanted roll (`A|B`: either) as worth here: the best of its codes that apply.
pub fn wanted(rolls: Rolls, alternatives: &str, ctx: LoadoutContext) -> i32 {
    (alternatives.split('|'))
        .filter(|c| applies(c, ctx))
        .map(|c| roll(rolls, c))
        .max()
        .unwrap_or(0)
}

/// A context by its name in the catalogues (`NPC_OPEN`…).
pub fn context_named(name: &str) -> Option<LoadoutContext> {
    use LoadoutContext::*;
    [NpcOpen, NpcBlacklight, Gate, Boss, Pvp, Mimesis]
        .into_iter()
        .find(|&c| ctx_name(c) == name)
}

/// A context's name in the catalogues.
fn ctx_name(ctx: LoadoutContext) -> &'static str {
    match ctx {
        LoadoutContext::NpcOpen => "NPC_OPEN",
        LoadoutContext::NpcBlacklight => "NPC_BLACKLIGHT",
        LoadoutContext::Gate => "GATE",
        LoadoutContext::Boss => "BOSS",
        LoadoutContext::Pvp => "PVP",
        LoadoutContext::Mimesis => "MIMESIS",
    }
}

// ---- Lasers ---------------------------------------------------------------------------------

#[derive(Deserialize)]
struct LaserDoc {
    lasers: BTreeMap<String, Laser>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum Extra {
    All(f64),
    By(BTreeMap<String, f64>),
}

/// A laser's damage: typed per context, else its base with its set's
/// top rung and its extra percent; the set's ladder `(count, bonus %)`.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Laser {
    base: Option<f64>,
    #[serde(default)]
    per_shot: BTreeMap<String, f64>,
    #[serde(default)]
    set: Vec<(u32, f64)>,
    set_in: Option<Vec<String>>,
    extra_pct: Option<Extra>,
}

impl Laser {
    /// Its damage a shot here with its set full; None: the catalogue's base. Mimesis reads
    /// as gates where a row doesn't say it.
    fn column(&self, ctx: LoadoutContext) -> Option<f64> {
        let name = ctx_name(ctx);
        let reads = if ctx == LoadoutContext::Mimesis {
            "GATE"
        } else {
            name
        };
        if let Some(v) = self.per_shot.get(name).or_else(|| self.per_shot.get(reads)) {
            return Some(*v);
        }
        let base = self.base?;
        let top = match &self.set_in {
            Some(set_in) if !set_in.iter().any(|c| c == name || c == reads) => 0.0,
            _ => self.set.last().map_or(0.0, |(_, pct)| *pct),
        };
        let extra = match &self.extra_pct {
            None => 0.0,
            Some(Extra::All(pct)) => *pct,
            Some(Extra::By(by)) => by
                .get(name)
                .or_else(|| by.get(reads))
                .copied()
                .unwrap_or(0.0),
        };
        Some(base * (1.0 + (top + extra) / 100.0))
    }

    /// The share of the set's bonus `n` on the ship give.
    fn fraction(&self, n: u32) -> f64 {
        let top = self.set.last().map_or(0.0, |(_, pct)| *pct);
        let at = (self.set.iter().rev())
            .find(|(count, _)| *count <= n)
            .map_or(0.0, |(_, pct)| *pct);
        if top > 0.0 { at / top } else { 0.0 }
    }
}

static LASERS: LazyLock<BTreeMap<String, Laser>> = LazyLock::new(|| {
    let doc: LaserDoc = serde_json::from_str(include_str!("../data/laser_effects.json"))
        .expect("the bundled laser effects");
    doc.lasers
});

/// A laser's damage a shot, its catalogue `base` if nothing better is
/// known: off the ship a laser of a set deals its base; on it, with `n` of it in the row, its
/// base plus the share of the set's bonus they give.
pub fn per_shot(loot: &str, base: f64, ctx: LoadoutContext, on_ship: bool, n: u32) -> f64 {
    let Some(laser) = LASERS.get(loot) else {
        return base;
    };
    let Some(full) = laser.column(ctx) else {
        return base;
    };
    let Some((starts, _)) = laser.set.first() else {
        return full;
    };
    if !on_ship || n < *starts {
        return base;
    }
    base + (full - base) * laser.fraction(n)
}

/// Whether a laser's set adds to its damage here (one held for the ship).
pub fn set_counts(loot: &str, base: f64, ctx: LoadoutContext) -> bool {
    (LASERS.get(loot)).is_some_and(|l| !l.set.is_empty() && l.column(ctx).is_some_and(|f| f > base))
}

// ---- Modules --------------------------------------------------------------------------------

/// A module family (`moduleFamilies`): its colour (`ANY`: all), how its codes rank.
#[derive(Deserialize)]
struct Family {
    family: String,
    #[serde(default)]
    mode: Mode,
    primary: Vec<String>,
    /// Ranked as this family when no module of it carries its codes.
    fallback: Option<String>,
    /// `ANY(pen)`: shield penetration up to the hull's goal first.
    target: Option<String>,
}

#[derive(Deserialize, Default, PartialEq, Clone, Copy)]
#[serde(rename_all = "lowercase")]
enum Mode {
    /// The first of its codes some module carries.
    #[default]
    First,
    /// Its codes that apply added (the damage families).
    Sum,
    /// Every colour, on its codes in order.
    Pool,
    /// The set as a whole.
    Combination,
}

/// What a preset values beside each family's own roll (`moduleSecondaryPresets`).
#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase", default)]
struct Secondary {
    secondary: Vec<String>,
    tie_break: Vec<String>,
    /// `valuedFirst`: these rolls before the family's own.
    order: Option<String>,
    /// Codes compared before everything.
    decide: Vec<String>,
    /// Behemoth's: honour counts with experience only when both carry this much of it.
    decide_floor: Option<i32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Penetration {
    min: f64,
    max: f64,
    at_multiplier: f64,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct ModuleDoc {
    module_families: BTreeMap<String, Family>,
    module_secondary_presets: BTreeMap<String, Secondary>,
    module_multiplier: BTreeMap<String, f64>,
    penetration_target: Penetration,
}

static MODULES: LazyLock<ModuleDoc> = LazyLock::new(|| {
    serde_json::from_str(include_str!("../data/stock_loadouts.json"))
        .expect("the bundled module families")
});

/// The module families and secondary presets, by name.
pub fn families() -> Vec<String> {
    MODULES.module_families.keys().cloned().collect()
}

pub fn secondaries() -> Vec<String> {
    MODULES.module_secondary_presets.keys().cloned().collect()
}

/// A module's colour by its loot id (`equipment_shipupgrade_dmg-…`): DMG, HP, SHD or SPC.
pub fn colour(loot: &str) -> Option<&'static str> {
    let kind = loot
        .strip_prefix("equipment_shipupgrade_")?
        .split('-')
        .next()?;
    match kind {
        "dmg" => Some("DMG"),
        "hp" => Some("HP"),
        "shd" => Some("SHD"),
        "spc" => Some("SPC"),
        _ => None,
    }
}

/// The colours, in the order a set leaves free slots to (hitpoints before shield).
const COLOURS: [&str; 4] = ["DMG", "HP", "SHD", "SPC"];

/// A module that can be fitted: its id, colour and rolls, the preferred first (in the row,
/// free, elsewhere on this ship).
#[derive(Clone, Copy)]
pub struct Module<'a> {
    pub id: i64,
    pub colour: &'static str,
    pub rolls: Rolls<'a>,
}

impl Module<'_> {
    /// Its rolls aren't known: none said, or an empty list (the hangar's for a module not
    /// rolled yet).
    fn unknown(&self) -> bool {
        self.rolls.is_none_or(<[_]>::is_empty)
    }
}

/// A colour's own roll: its plain family's codes that apply, added.
fn own(m: &Module, ctx: LoadoutContext) -> i32 {
    let family = match m.colour {
        "DMG" => "DMG",
        "HP" => "HP",
        "SHD" => "SHD",
        _ => "SPC(pen|evasion|hitchance)",
    };
    (MODULES.module_families.get(family).into_iter())
        .flat_map(|f| &f.primary)
        .filter(|c| applies(c, ctx))
        .map(|c| roll(m.rolls, c))
        .sum()
}

/// Rolls on `codes` that apply, added, but those in `but`.
fn sum(m: &Module, codes: &[String], but: &[&str], ctx: LoadoutContext) -> i32 {
    (codes.iter())
        .filter(|c| applies(c, ctx) && !but.iter().any(|b| same(b, c)))
        .map(|c| roll(m.rolls, c))
        .sum()
}

/// The preset's deciding keys: each code's roll in order; with a
/// floor, the second added to the first only when the first reaches it.
fn decide(m: &Module, s: &Secondary) -> Vec<i32> {
    let mut keys: Vec<i32> = s.decide.iter().map(|c| roll(m.rolls, c)).collect();
    if let (Some(floor), [first, second, ..]) = (s.decide_floor, keys.as_mut_slice())
        && *first >= floor
    {
        *first += *second;
    }
    keys
}

/// The best (the first on a tie: the preferred copy) by `key`.
fn best<'a, K: Ord>(
    list: impl Iterator<Item = &'a Module<'a>>,
    key: impl Fn(&Module) -> K,
) -> Option<&'a Module<'a>> {
    let mut out: Option<(&Module, K)> = None;
    for m in list {
        let k = key(m);
        if out.as_ref().is_none_or(|(_, b)| k > *b) {
            out = Some((m, k));
        }
    }
    out.map(|(m, _)| m)
}

/// The modules to fit, at most `slots`, one per colour, the colours in `taken` excluded:
/// `families` (by name) in order, each the best of its colour on its rolls by the
/// `secondary` preset in `ctx`; `hull` for the penetration goal. Unknown families are skipped.
pub fn pick(
    modules: &[Module],
    families: &[String],
    secondary: Option<&str>,
    ctx: LoadoutContext,
    hull: &str,
    slots: usize,
    taken: &[&'static str],
) -> Vec<i64> {
    let none = Secondary::default();
    let s = secondary
        .and_then(|name| MODULES.module_secondary_presets.get(name))
        .unwrap_or(&none);
    let mut taken: Vec<&'static str> = taken.to_vec();
    let mut out: Vec<i64> = Vec::new();
    let usable = |m: &Module, taken: &[&str], out: &[i64]| {
        !taken.contains(&m.colour) && !out.contains(&m.id) && harmful(m.rolls, ctx).is_empty()
    };
    for name in families {
        if out.len() >= slots {
            break;
        }
        let Some(f) = MODULES.module_families.get(name) else {
            continue;
        };
        let known: Vec<Module> = (modules.iter())
            .filter(|m| !m.unknown() && usable(m, &taken, &out))
            .copied()
            .collect();
        let picked: Vec<&Module> = match f.mode {
            Mode::Pool => pool(f, s, ctx, &known, slots - out.len()),
            Mode::Combination => {
                let left = slots - out.len();
                let mut set = combination(f, ctx, hull, &known, modules, &taken, left);
                fill(&mut set, &known, ctx, left);
                set
            }
            Mode::First | Mode::Sum => {
                let one = (f.family != "ANY")
                    .then(|| family(f, s, ctx, &known))
                    .flatten()
                    .or_else(|| {
                        let fb = MODULES.module_families.get(f.fallback.as_ref()?)?;
                        family(fb, s, ctx, &known)
                    })
                    // Its colour's first whose rolls aren't known.
                    .or_else(|| {
                        (modules.iter()).find(|m| {
                            m.unknown() && m.colour == f.family && usable(m, &taken, &out)
                        })
                    });
                one.into_iter().collect()
            }
        };
        for m in picked {
            taken.push(m.colour);
            out.push(m.id);
        }
    }
    // A set's slots left for modules whose rolls aren't known: by colour alone.
    let colours: Vec<&str> = (families.iter())
        .filter_map(|n| MODULES.module_families.get(n))
        .flat_map(|f| match f.mode {
            Mode::Combination if f.target.is_some() => vec!["DMG", "SPC", "HP", "SHD"],
            Mode::Combination => vec!["DMG", "HP", "SHD", "SPC"],
            _ => vec![],
        })
        .collect();
    for c in colours {
        if out.len() >= slots {
            break;
        }
        if taken.contains(&c) {
            continue;
        }
        if let Some(m) =
            (modules.iter()).find(|m| m.unknown() && m.colour == c && !out.contains(&m.id))
        {
            taken.push(c);
            out.push(m.id);
        }
    }
    out
}

/// A family's best module of its colour (`first` or `sum`); None: none carries its codes.
fn family<'a>(
    f: &Family,
    s: &Secondary,
    ctx: LoadoutContext,
    known: &'a [Module<'a>],
) -> Option<&'a Module<'a>> {
    let mine = || known.iter().filter(|m| m.colour == f.family);
    let valued_first = s.order.as_deref() == Some("valuedFirst");
    if f.mode == Mode::Sum {
        let codes: Vec<&String> = f.primary.iter().filter(|c| applies(c, ctx)).collect();
        let carries = |m: &Module| codes.iter().any(|c| roll(m.rolls, c) > 0);
        let but: Vec<&str> = f.primary.iter().map(String::as_str).collect();
        // A secondary never counts a primary code twice; valuedFirst doesn't reach the sums.
        return best(mine().filter(|m| carries(m)), |m| {
            let primary = sum(m, &f.primary, &[], ctx);
            let mut key = decide(m, s);
            key.extend([
                primary + sum(m, &s.secondary, &but, ctx),
                roll(m.rolls, "DAMAGE"),
            ]);
            key
        });
    }
    // The first code some module carries.
    let code = (f.primary.iter())
        .filter(|c| applies(c, ctx))
        .find(|c| mine().any(|m| roll(m.rolls, c) > 0))?;
    let but = [code.as_str()];
    best(mine().filter(|m| roll(m.rolls, code) > 0), |m| {
        let primary = roll(m.rolls, code);
        let valued = sum(m, &s.secondary, &but, ctx);
        let tie = sum(m, &s.tie_break, &but, ctx);
        let mut key = decide(m, s);
        if valued_first {
            key.extend([valued, primary, tie]);
        } else {
            key.extend([primary + valued, tie]);
        }
        key
    })
}

/// A pool (`ANY(honour)`): every colour's modules carrying its codes, on those codes in order,
/// then the preset's other valued rolls, then their own; the best, one per colour.
fn pool<'a>(
    f: &Family,
    s: &Secondary,
    ctx: LoadoutContext,
    known: &'a [Module<'a>],
    slots: usize,
) -> Vec<&'a Module<'a>> {
    let but: Vec<&str> = f.primary.iter().map(String::as_str).collect();
    let mut out: Vec<&Module> = Vec::new();
    while out.len() < slots {
        let next = best(
            known.iter().filter(|m| {
                !out.iter().any(|o| o.colour == m.colour)
                    && f.primary
                        .iter()
                        .any(|c| applies(c, ctx) && roll(m.rolls, c) > 0)
            }),
            |m| {
                let mut key = decide(m, s);
                key.extend(f.primary.iter().map(|c| roll(m.rolls, c)));
                key.extend([sum(m, &s.secondary, &but, ctx), own(m, ctx)]);
                key
            },
        );
        match next {
            Some(m) => out.push(m),
            None => break,
        }
    }
    out
}

/// A set weighed as a whole (`ANY(dmg)`, `ANY(pen)`): at most `slots`, one per colour, the
/// most damage that applies (its first code breaking a tie); with a penetration target, the
/// set's shield penetration first, up to the hull's goal (a damage module's own counting only at
/// 3 to 5 with 15 damage or more), the penetration module fitted despite a negative damage roll
/// when no other carries penetration.
fn combination<'a>(
    f: &Family,
    ctx: LoadoutContext,
    hull: &str,
    known: &'a [Module<'a>],
    all: &'a [Module<'a>],
    taken: &[&str],
    slots: usize,
) -> Vec<&'a Module<'a>> {
    let damage = |m: &Module| sum(m, &f.primary, &[], ctx);
    let first = |m: &Module| f.primary.first().map_or(0, |c| roll(m.rolls, c));
    let Some(target) = &f.target else {
        // Damage only: each colour's best adds alone.
        let mut per: Vec<&Module> = COLOURS
            .iter()
            .filter_map(|c| {
                best(known.iter().filter(|m| m.colour == *c), |m| {
                    (damage(m), first(m), own(m, ctx))
                })
            })
            .filter(|m| damage(m) > 0)
            .collect();
        per.sort_by_key(|m| std::cmp::Reverse((damage(m), first(m))));
        per.truncate(slots);
        return per;
    };
    let pen = |m: &Module| {
        let p = roll(m.rolls, target);
        if m.colour == "DMG" && !((3..=5).contains(&p) && damage(m) >= 15) {
            0
        } else {
            p
        }
    };
    // The goal: what the modules must show on this hull, its multiplier counted.
    let goal = &MODULES.penetration_target;
    let mult = MODULES.module_multiplier.get(hull).copied().unwrap_or(1.0);
    let mid = goal.min.max(goal.min * goal.at_multiplier / mult);
    let hi = goal.max * goal.at_multiplier / mult;
    // The yellow penetration module despite a negative damage roll, when no other carries any.
    let others_pen = known.iter().any(|m| m.colour != "SPC" && pen(m) > 0);
    let mut cands: Vec<&Module> = known.iter().collect();
    if !others_pen {
        cands.extend(all.iter().filter(|m| {
            let bad = harmful(m.rolls, ctx);
            m.colour == "SPC"
                && !taken.contains(&m.colour)
                && !bad.is_empty()
                && !bad.contains(&"SPEED")
                && roll(m.rolls, target) > 0
        }));
    }
    // Per colour: none, or one of the few best by penetration and damage.
    let options: Vec<Vec<Option<&Module>>> = COLOURS
        .iter()
        .map(|c| {
            let mut list: Vec<&Module> = cands.iter().filter(|m| m.colour == *c).copied().collect();
            list.sort_by_key(|m| std::cmp::Reverse((pen(m), damage(m))));
            let mut keep: Vec<&Module> = Vec::new();
            for m in list {
                // Kept unless one kept beats it on both.
                if !keep
                    .iter()
                    .any(|k| pen(k) >= pen(m) && damage(k) >= damage(m))
                {
                    keep.push(m);
                }
            }
            keep.truncate(6);
            std::iter::once(None)
                .chain(keep.into_iter().map(Some))
                .collect()
        })
        .collect();
    let score = |set: &[&Module]| {
        let p: f64 = set.iter().map(|m| f64::from(pen(m))).sum();
        let d: i32 = set.iter().map(|m| damage(m)).sum();
        let scaled = |v: f64| (v * 100.0) as i64;
        (
            scaled(p.min(mid)),
            d,
            scaled(p.min(hi)),
            set.iter().map(|m| first(m)).sum::<i32>(),
        )
    };
    let mut best_set: Vec<&Module> = Vec::new();
    let mut best_key = score(&[]);
    let mut at = [0usize; 4];
    loop {
        let set: Vec<&Module> = (0..4).filter_map(|i| options[i][at[i]]).collect();
        if set.len() <= slots {
            let key = score(&set);
            if key > best_key {
                best_key = key;
                best_set = set;
            }
        }
        // The next combination.
        let mut i = 0;
        while i < 4 {
            at[i] += 1;
            if at[i] < options[i].len() {
                break;
            }
            at[i] = 0;
            i += 1;
        }
        if i == 4 {
            break;
        }
    }
    best_set
}

/// A set's free slots: hitpoints before shield, then any colour, each on its own roll.
fn fill<'a>(
    set: &mut Vec<&'a Module<'a>>,
    known: &'a [Module<'a>],
    ctx: LoadoutContext,
    slots: usize,
) {
    for c in ["HP", "SHD", "DMG", "SPC"] {
        if set.len() >= slots {
            break;
        }
        if set.iter().any(|m| m.colour == c) {
            continue;
        }
        if let Some(m) = best(known.iter().filter(|m| m.colour == c), |m| own(m, ctx)) {
            set.push(m);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use LoadoutContext::*;

    fn rolls(text: &str) -> Vec<(String, i32)> {
        crate::game::world::rolls(text)
    }

    #[test]
    fn rolls_count_where_they_apply_and_harm_when_negative() {
        let r = rolls("DMG_NPC,13;HONOUR,9;SPEED,-2");
        assert_eq!(roll(Some(&r), "DMG_NPC"), 13);
        assert_eq!(harmful(Some(&r), NpcOpen), vec!["SPEED"]);
        let r = rolls("HITPOINTS,-1;DAMAGE_FACTIONS,-16");
        assert!(harmful(Some(&r), NpcOpen).is_empty());
        assert_eq!(harmful(Some(&r), Pvp), vec!["DAMAGE_FACTIONS"]);
        assert_eq!(
            wanted(
                Some(&rolls("DMG_NPC,7;DAMAGE,3")),
                "DAMAGE|DMG_NPC",
                NpcOpen
            ),
            7
        );
        assert_eq!(
            wanted(Some(&rolls("DMG_NPC,7;DAMAGE,3")), "DMG_PVP|DAMAGE", Pvp),
            3
        );
        // XP is experience.
        assert_eq!(roll(Some(&rolls("XP,4")), "EXPERIENCE"), 4);
    }

    #[test]
    fn a_lasers_damage_by_context_and_its_set_only_on_the_ship() {
        let am = "equipment_weapon_laser_am-l";
        // Asmodeus: 205, ×2.20 where kills keep coming, its set from 3 on the ship.
        assert!((per_shot(am, 205.0, NpcOpen, true, 3) - 451.0).abs() < 1e-9);
        assert!((per_shot(am, 205.0, Boss, true, 3) - 256.25).abs() < 1e-9);
        assert_eq!(per_shot(am, 205.0, NpcOpen, true, 2), 205.0);
        assert_eq!(per_shot(am, 205.0, NpcOpen, false, 15), 205.0);
        // Prometheus: no set, its figure anywhere; against Blacklight aliens ×3.5.
        let pr = "equipment_weapon_laser_pr-l";
        assert_eq!(per_shot(pr, 210.0, NpcBlacklight, false, 0), 775.0);
        // Odysseus: its ladder's share; LF-4: its base.
        let os = "equipment_weapon_laser_os-l";
        assert!((per_shot(os, 220.0, Gate, true, 7) - 220.0 * 1.30).abs() < 1e-9);
        assert_eq!(
            per_shot("equipment_weapon_laser_lf-4", 200.0, Pvp, true, 9),
            200.0
        );
        assert!(set_counts(am, 205.0, NpcOpen));
        assert!(!set_counts(pr, 210.0, NpcOpen));
        // LF-5 Aluminium's set is PvP's alone.
        assert!(!set_counts(
            "equipment_weapon_laser_lf-5-al",
            245.0,
            NpcOpen
        ));
    }

    /// Modules owned: id, colour, rolls.
    type Owned = Vec<(i64, &'static str, Vec<(String, i32)>)>;

    fn modules(list: &[(i64, &str, &str)]) -> Owned {
        list.iter()
            .map(|(id, c, r)| {
                (
                    *id,
                    colour(&format!("equipment_shipupgrade_{c}-x")).unwrap(),
                    rolls(r),
                )
            })
            .collect()
    }

    fn view(list: &Owned) -> Vec<Module<'_>> {
        list.iter()
            .map(|(id, colour, r)| Module {
                id: *id,
                colour,
                rolls: Some(r),
            })
            .collect()
    }

    fn names(list: &[&str]) -> Vec<String> {
        list.iter().map(|s| (*s).to_owned()).collect()
    }

    #[test]
    fn families_rank_their_colour_on_their_rolls_by_the_preset() {
        let list = modules(&[
            (1, "dmg", "DAMAGE,20"),
            (2, "dmg", "DMG_NPC,13;HONOUR,9"),
            (3, "dmg", "DMG_PVP,30"),
            (4, "hp", "HITPOINTS,17;SPEED,5"),
            (5, "hp", "HITPOINTS,13;DMG_NPC,2"),
            (6, "shd", "SHIELD,10;DAMAGE,-3"),
            (7, "shd", "SHIELD,6"),
            (8, "spc", "HITCHANCE_LASER,14"),
            (9, "spc", "SHIELD_PENETRATION,8"),
        ]);
        let m = view(&list);
        let fams = names(&["DMG(npc)", "SPC(pen)", "HP", "SHD"]);
        // PvE: NPC damage 13 + … ; the damage module 1 (20) wins on the sum: 20 against 13.
        // HP on valuedFirst: 13 + NPC damage 2 beats 17 + speed; the harmful shield skipped.
        assert_eq!(
            pick(&m, &fams, Some("pve"), NpcOpen, "ship_leonov", 3, &[]),
            vec![1, 9, 5]
        );
        assert_eq!(
            pick(&m, &fams, Some("pve"), NpcOpen, "ship_leonov", 4, &[]),
            vec![1, 9, 5, 7]
        );
        // PvP: PvP damage counts and NPC damage doesn't.
        assert_eq!(
            pick(
                &m,
                &names(&["DMG(pvp)"]),
                Some("pvp"),
                Pvp,
                "ship_leonov",
                3,
                &[]
            ),
            vec![3]
        );
        // No preset: each on its own roll; penetration first, else laser accuracy.
        assert_eq!(
            pick(
                &m,
                &names(&["SPC(pen|hitchance)"]),
                None,
                NpcOpen,
                "",
                3,
                &[]
            ),
            vec![9]
        );
        let no_pen: Vec<Module> = m.iter().filter(|m| m.id != 9).copied().collect();
        assert_eq!(
            pick(
                &no_pen,
                &names(&["HP", "SPC(pen|hitchance)"]),
                None,
                NpcOpen,
                "",
                3,
                &[]
            ),
            vec![4, 8]
        );
        // A colour taken before: not again.
        assert_eq!(
            pick(&m, &names(&["HP", "SHD"]), None, NpcOpen, "", 3, &["HP"]),
            vec![7]
        );
    }

    #[test]
    fn honour_pools_every_colour_and_the_families_after_fill() {
        let list = modules(&[
            (1, "dmg", "DAMAGE,20"),
            (2, "dmg", "DAMAGE,5;HONOUR,2"),
            (3, "hp", "HITPOINTS,10;HONOUR,6"),
            (4, "hp", "HITPOINTS,28;DMG_NPC,4"),
            (5, "spc", "SHIELD_PENETRATION,9"),
            (6, "shd", "SHIELD,8"),
        ]);
        let m = view(&list);
        let fams = names(&["ANY(honour)", "SPC(pen)", "DMG", "HP", "SHD"]);
        // Honour first, the hitpoints' 6 before the damage's 2; then the penetration module.
        assert_eq!(
            pick(&m, &fams, Some("honour"), Gate, "", 3, &[]),
            vec![3, 2, 5]
        );
        // Behemoth's: experience decides, honour added only from 10 experience on both.
        let list = modules(&[
            (1, "dmg", "EXPERIENCE,12"),
            (2, "hp", "EXPERIENCE,10;HONOUR,11"),
            (3, "shd", "EXPERIENCE,9;HONOUR,30"),
        ]);
        let m = view(&list);
        assert_eq!(
            pick(
                &m,
                &names(&["ANY(xp)"]),
                Some("behemothXp"),
                NpcBlacklight,
                "",
                1,
                &[]
            ),
            vec![2]
        );
    }

    #[test]
    fn sets_weigh_damage_and_penetration_up_to_the_hulls_goal() {
        let list = modules(&[
            (1, "dmg", "DAMAGE,20"),
            (2, "dmg", "DMG_NPC,15;SHIELD_PENETRATION,4"),
            (3, "hp", "HITPOINTS,20;DMG_NPC,3"),
            (4, "shd", "SHIELD,9"),
            (5, "spc", "SHIELD_PENETRATION,9;DAMAGE,2"),
            (6, "spc", "SHIELD_PENETRATION,12;DAMAGE,-2"),
            (7, "hp", "HITPOINTS,25"),
        ]);
        let m = view(&list);
        // The most damage: 20 + 3 + 2; a slot no damage module takes: shield.
        assert_eq!(
            pick(&m, &names(&["ANY(dmg)"]), None, NpcOpen, "", 4, &[]),
            vec![1, 3, 5, 4]
        );
        // Penetration first: the damage module's 4 counts (3 to 5, 15 damage); 4 + 9 = 13.
        assert_eq!(
            pick(&m, &names(&["ANY(pen)"]), None, Gate, "ship_orcus", 3, &[]),
            vec![2, 3, 5]
        );
    }

    #[test]
    fn modules_with_rolls_unknown_go_by_colour() {
        let m = [
            Module {
                id: 1,
                colour: "HP",
                rolls: None,
            },
            Module {
                id: 2,
                colour: "DMG",
                rolls: None,
            },
        ];
        assert_eq!(
            pick(&m, &names(&["ANY(dmg)"]), Some("pve"), NpcOpen, "", 3, &[]),
            vec![2, 1]
        );
        assert_eq!(
            pick(&m, &names(&["SHD", "HP"]), None, NpcOpen, "", 3, &[]),
            vec![1]
        );
        // An empty list (a module not rolled) is as unknown: fitted by its colour, not left out.
        let empty: [(String, i32); 0] = [];
        let m = [
            Module {
                id: 1,
                colour: "HP",
                rolls: Some(&empty),
            },
            Module {
                id: 2,
                colour: "DMG",
                rolls: Some(&empty),
            },
        ];
        assert_eq!(
            pick(&m, &names(&["ANY(dmg)"]), Some("pve"), NpcOpen, "", 3, &[]),
            vec![2, 1]
        );
        assert_eq!(
            pick(&m, &names(&["SHD", "HP"]), None, NpcOpen, "", 3, &[]),
            vec![1]
        );
    }
}
