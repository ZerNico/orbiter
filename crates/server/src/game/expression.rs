//! "Condition as text": the condition language, nested
//! calls such as `all(if(hp-type(hp-percent, health(hero())) < percent(50)), has-effect(ish,
//! target()))`. A condition comes out allowed, denied or undecided;
//! only allowed counts as holding.
//!
//! Its own tree, not [`super::condition`]'s three clauses: the language nests, compares any two
//! numbers and keeps timers (`after`, `until`), which three flat clauses can't say.

use super::stats::Gain;
use super::world::{Hero, Ms, Ship, World, map_name, map_names};
use crate::api::{Formation, ShipEffect, ShipKind};

/// What a value is, as the errors name it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Type {
    Condition,
    Number,
    Ship,
    Health,
    Location,
    Map,
    String,
}

impl Type {
    fn label(self) -> &'static str {
        match self {
            Self::Condition => "condition",
            Self::Number => "number",
            Self::Ship => "ship",
            Self::Health => "health",
            Self::Location => "location",
            Self::Map => "map",
            Self::String => "string",
        }
    }
}

/// The functions, in the order the errors list them in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Func {
    All,
    Any,
    One,
    None,
    If,
    Equal,
    HasEffect,
    HasFormation,
    HasRelation,
    After,
    Until,
    HasQuest,
    Distance,
    ShipLoc,
    Name,
    HeroMap,
    StatType,
    HpType,
    Health,
    Hero,
    Target,
    Number,
    Percent,
    Boolean,
    Location,
    Map,
    String,
}

/// Each function: its name, what it gives, how it's written.
const FUNCS: [(Func, &str, Type, &str); 27] = [
    (Func::All, "all", Type::Condition, "all(a, b, ...)"),
    (Func::Any, "any", Type::Condition, "any(a, b, ...)"),
    (Func::One, "one", Type::Condition, "one(a, b, ...)"),
    (Func::None, "none", Type::Condition, "none(a, b, ...)"),
    (Func::If, "if", Type::Condition, "if(a > b)"),
    (Func::Equal, "equal", Type::Condition, "equal(a, b)"),
    (
        Func::HasEffect,
        "has-effect",
        Type::Condition,
        "has-effect(ish, target())",
    ),
    (
        Func::HasFormation,
        "has-formation",
        Type::Condition,
        "has-formation(diamond, hero())",
    ),
    (
        Func::HasRelation,
        "has-relation",
        Type::Condition,
        "has-relation(enemy, target())",
    ),
    (
        Func::After,
        "after",
        Type::Condition,
        "after(7.5, condition)",
    ),
    (Func::Until, "until", Type::Condition, "until(a, b)"),
    (Func::HasQuest, "has-quest", Type::Condition, "has-quest()"),
    (Func::Distance, "distance", Type::Number, "distance(a, b)"),
    (
        Func::ShipLoc,
        "ship-loc",
        Type::Location,
        "ship-loc(target())",
    ),
    (Func::Name, "name", Type::String, "name(target())"),
    (Func::HeroMap, "hero-map", Type::Map, "hero-map()"),
    (
        Func::StatType,
        "stat-type",
        Type::Number,
        "stat-type(general:uridium, earned)",
    ),
    (
        Func::HpType,
        "hp-type",
        Type::Number,
        "hp-type(hp-percent, health(hero()))",
    ),
    (Func::Health, "health", Type::Health, "health(hero())"),
    (Func::Hero, "hero", Type::Ship, "hero()"),
    (Func::Target, "target", Type::Ship, "target()"),
    (Func::Number, "number", Type::Number, "number(1.5)"),
    (Func::Percent, "percent", Type::Number, "percent(50)"),
    (Func::Boolean, "boolean", Type::Condition, "boolean(true)"),
    (
        Func::Location,
        "location",
        Type::Location,
        "location(1000, 4000)",
    ),
    (Func::Map, "map", Type::Map, "map(5-2)"),
    (Func::String, "string", Type::String, "string(hello)"),
];

impl Func {
    fn entry(self) -> &'static (Func, &'static str, Type, &'static str) {
        FUNCS
            .iter()
            .find(|f| f.0 == self)
            .expect("every function is listed")
    }

    fn name(self) -> &'static str {
        self.entry().1
    }

    fn returns(self) -> Type {
        self.entry().2
    }

    fn example(self) -> &'static str {
        self.entry().3
    }
}

/// The names of the functions that give `want` (all of them for any).
fn names_returning(want: Option<Type>) -> Vec<String> {
    (FUNCS.iter())
        .filter(|f| want.is_none_or(|t| f.2 == t))
        .map(|f| f.1.to_owned())
        .collect()
}

/// The ship effects by their name in the language, with Orbiter's [`ShipEffect`] where the
/// server shows it: one without is never on (no modifier sets it).
const EFFECTS: [(&str, Option<ShipEffect>); 64] = [
    (
        "citadel-plus-prismatic-endurance",
        Some(ShipEffect::PrismaticEndurance),
    ),
    ("citadel-fortify", Some(ShipEffect::CitadelFortify)),
    ("citadel-protection", None),
    ("citadel-protected", Some(ShipEffect::CitadelProtected)),
    ("draw-fire", None),
    ("citadel-draw-fire-victim", Some(ShipEffect::DrawFireVictim)),
    ("solace-nano-cluster", None),
    (
        "diminisher-weaken-shields",
        Some(ShipEffect::DiminisherWeakenShields),
    ),
    ("spectrum-prismatic-shield", None),
    ("sentinel-fortress", None),
    ("venom-singularity", None),
    ("lightning-ability", Some(ShipEffect::Lightning)),
    ("aegis-heal-ray", None),
    ("aegis-shield-ray", None),
    ("solaris-incinerate", Some(ShipEffect::SolarisIncinerate)),
    ("hecate-particle-beam", Some(ShipEffect::HecateParticleBeam)),
    ("mimesis-phase-out", Some(ShipEffect::MimesisPhaseOut)),
    (
        "prometheus-shot-loaded",
        Some(ShipEffect::PrometheusShotLoaded),
    ),
    ("tartarus-speed-boost", Some(ShipEffect::TartarusSpeedBoost)),
    ("tartarus-rapid-fire", Some(ShipEffect::TartarusRapidFire)),
    ("holo-reversal-self", Some(ShipEffect::HoloReversalSelf)),
    ("holo-enemy-reversal", Some(ShipEffect::HoloReversalEnemy)),
    ("assimilate", Some(ShipEffect::Assimilate)),
    (
        "berserker-shield-link",
        Some(ShipEffect::BerserkerShieldLink),
    ),
    ("berserker-berserk", Some(ShipEffect::BerserkerBerserk)),
    ("berserker-revenge", Some(ShipEffect::BerserkerRevenge)),
    ("disruptor-redirect", Some(ShipEffect::DisruptorRedirect)),
    (
        "disruptor-shield-disarray",
        Some(ShipEffect::DisruptorShieldDisarray),
    ),
    ("disruptor-ddol", Some(ShipEffect::DisruptorDdol)),
    ("ish", None),
    ("npc-ish", Some(ShipEffect::NpcIsh)),
    ("energy-leech", Some(ShipEffect::EnergyLeech)),
    ("shield-engineering-skill", None),
    ("repair-bot", None),
    ("repair-battle-bot", Some(ShipEffect::BattleRepairBot)),
    ("battle-repair-bot2", Some(ShipEffect::BattleRepairBot2)),
    ("hp-link", Some(ShipEffect::HpLink)),
    ("pvp-mode", None),
    ("pvp-protection", Some(ShipEffect::PvpProtection)),
    ("marked-target-red", Some(ShipEffect::MarkedTargetRed)),
    ("marked-target-blue", Some(ShipEffect::MarkedTargetBlue)),
    ("ship-slowdown", None),
    ("speed-burst-tech", Some(ShipEffect::SpeedBurstTech)),
    (
        "anti-mine-transmitter-tech",
        Some(ShipEffect::AntiMineTransmitterTech),
    ),
    ("sticky-bomb", Some(ShipEffect::StickyBomb)),
    ("sticky-bomb-flying", None),
    ("emperor-sticky-bomb", None),
    ("emperor-sticky-bomb-flying", None),
    (
        "emperor-lordakium-spawn-effect",
        Some(ShipEffect::EmperorLordakiumSpawn),
    ),
    ("infection", Some(ShipEffect::Infection)),
    ("infection-cure", None),
    ("icy-cube-effect", None),
    ("polarity-positive", Some(ShipEffect::PolarityPositive)),
    ("polarity-negative", Some(ShipEffect::PolarityNegative)),
    ("polarity", Some(ShipEffect::Polarity)),
    (
        "big-pumpkin-ability-1",
        Some(ShipEffect::BigPumpkinAbility1),
    ),
    ("big-pumpkin-ability-2", None),
    ("deflector-shield", Some(ShipEffect::DeflectorShield)),
    ("cooldown-timer", Some(ShipEffect::CooldownTimer)),
    ("leonov-home-bonus", Some(ShipEffect::LeonovHomeBonus)),
    ("warp-animation", Some(ShipEffect::WarpAnimation)),
    ("warp-powerup", Some(ShipEffect::WarpPowerup)),
    ("box-collecting", Some(ShipEffect::BoxCollecting)),
    ("booty-collecting", Some(ShipEffect::BootyCollecting)),
];

fn effect(name: &str) -> Option<usize> {
    let name = name.to_lowercase();
    EFFECTS.iter().position(|e| e.0 == name)
}

/// `DoubleArrow` → `double-arrow`.
fn hyphenated(camel: &str) -> String {
    let mut out = String::new();
    for (i, c) in camel.chars().enumerate() {
        if c.is_ascii_uppercase() && i > 0 {
            out.push('-');
        }
        out.push(c.to_ascii_lowercase());
    }
    out
}

fn formation_name(f: Formation) -> String {
    hyphenated(&format!("{f:?}"))
}

const HEALTH_PARTS: [&str; 5] = ["hp-percent", "shield-percent", "hp", "shield", "nano-hull"];
const STAT_PARTS: [&str; 5] = ["initial", "current", "earned", "spent", "difference"];
const RELATIONS: [&str; 5] = ["no-target", "npc", "enemy", "allied", "not-attack-pact"];
/// The session stats `stat-type` reads (`general:<name>`), as [`Context::gains`] has them.
pub const STATS: [&str; 4] = ["credits", "uridium", "experience", "honor"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Op {
    AtLeast,
    AtMost,
    Above,
    Below,
    Equal,
}

/// `>=` before `>`.
const OPS: [(Op, &str); 5] = [
    (Op::AtLeast, ">="),
    (Op::AtMost, "<="),
    (Op::Above, ">"),
    (Op::Below, "<"),
    (Op::Equal, "="),
];

impl Op {
    fn symbol(self) -> &'static str {
        OPS.iter()
            .find(|o| o.0 == self)
            .expect("every operator is listed")
            .1
    }

    fn test(self, a: f64, b: f64) -> bool {
        match self {
            Self::AtLeast => a >= b,
            Self::AtMost => a <= b,
            Self::Above => a > b,
            Self::Below => a < b,
            Self::Equal => a == b,
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
enum Node {
    /// `all`, `any`, `one`, `none`.
    Combine(Func, Vec<Node>),
    Compare(Box<Node>, Op, Box<Node>),
    Equal(Box<Node>, Box<Node>),
    HasEffect(usize, Box<Node>),
    HasFormation(Formation, Box<Node>),
    HasRelation(usize, Box<Node>),
    After {
        millis: Ms,
        condition: Box<Node>,
        slot: usize,
    },
    Until {
        from: Box<Node>,
        until: Box<Node>,
        slot: usize,
    },
    HasQuest,
    Distance(Box<Node>, Box<Node>),
    /// `health`, `ship-loc`, `name`.
    OfShip(Func, Box<Node>),
    /// `hero`, `target`, `hero-map`.
    Source(Func),
    Stat(usize, usize),
    HpType(usize, Box<Node>),
    Number(f64),
    Percent(f64),
    Boolean(Option<bool>),
    Location(f64, f64),
    Map(u32),
    String(String),
}

impl Node {
    fn kind(&self) -> Type {
        match self {
            Self::Combine(..)
            | Self::Compare(..)
            | Self::Equal(..)
            | Self::HasEffect(..)
            | Self::HasFormation(..)
            | Self::HasRelation(..)
            | Self::After { .. }
            | Self::Until { .. }
            | Self::HasQuest
            | Self::Boolean(_) => Type::Condition,
            Self::Distance(..)
            | Self::Stat(..)
            | Self::HpType(..)
            | Self::Number(_)
            | Self::Percent(_) => Type::Number,
            Self::OfShip(f, _) | Self::Source(f) => f.returns(),
            Self::Location(..) => Type::Location,
            Self::Map(_) => Type::Map,
            Self::String(_) => Type::String,
        }
    }

    /// The editor's "Parses as".
    fn print(&self) -> String {
        let call = |name: &str, args: &[String]| format!("{name}({})", args.join(", "));
        match self {
            Self::Combine(f, children) => call(
                f.name(),
                &children.iter().map(Node::print).collect::<Vec<_>>(),
            ),
            Self::Compare(a, op, b) => format!("if({} {} {})", a.print(), op.symbol(), b.print()),
            Self::Equal(a, b) => call("equal", &[a.print(), b.print()]),
            Self::HasEffect(e, ship) => call("has-effect", &[EFFECTS[*e].0.into(), ship.print()]),
            Self::HasFormation(f, ship) => {
                call("has-formation", &[formation_name(*f), ship.print()])
            }
            Self::HasRelation(r, ship) => {
                call("has-relation", &[RELATIONS[*r].into(), ship.print()])
            }
            Self::After {
                millis, condition, ..
            } => call(
                "after",
                &[format_number(*millis as f64 / 1000.0), condition.print()],
            ),
            Self::Until { from, until, .. } => call("until", &[from.print(), until.print()]),
            Self::HasQuest => call("has-quest", &[]),
            Self::Distance(a, b) => call("distance", &[a.print(), b.print()]),
            Self::OfShip(f, ship) => call(f.name(), &[ship.print()]),
            Self::Source(f) => call(f.name(), &[]),
            Self::Stat(key, part) => call(
                "stat-type",
                &[format!("general:{}", STATS[*key]), STAT_PARTS[*part].into()],
            ),
            Self::HpType(part, health) => {
                call("hp-type", &[HEALTH_PARTS[*part].into(), health.print()])
            }
            Self::Number(n) => call("number", &[format_number(*n)]),
            Self::Percent(n) => call("percent", &[format_number(*n)]),
            Self::Boolean(b) => {
                let b = b.map_or("null", |b| if b { "true" } else { "false" });
                call("boolean", &[b.into()])
            }
            Self::Location(x, y) => call("location", &[format_number(*x), format_number(*y)]),
            Self::Map(id) => call("map", &[map_name(*id)]),
            Self::String(s) => call("string", &[s.replace(')', "\\)")]),
        }
    }
}

/// A number printed as `#,##0.######` with `_` grouping: `1_500`, `7.5`.
fn format_number(n: f64) -> String {
    let fixed = format!("{:.6}", n.abs());
    let (whole, fraction) = fixed.split_once('.').unwrap_or((&fixed, ""));
    let fraction = fraction.trim_end_matches('0');
    let mut out = String::new();
    if n < 0.0 && (whole != "0" || !fraction.is_empty()) {
        out.push('-');
    }
    for (i, c) in whole.chars().enumerate() {
        if i > 0 && (whole.len() - i) % 3 == 0 {
            out.push('_');
        }
        out.push(c);
    }
    if !fraction.is_empty() {
        out.push('.');
        out.push_str(fraction);
    }
    out
}

/// Why a text doesn't parse: where (from 0) and what would do there.
#[derive(Clone, Debug, PartialEq)]
pub struct SyntaxError {
    pub message: String,
    pub position: usize,
    pub expected: Vec<String>,
}

impl SyntaxError {
    /// As the log and table say it.
    pub fn describe(&self) -> String {
        format!("{} (at character {})", self.message, self.position + 1)
    }
}

fn error(message: impl Into<String>, position: usize, expected: Vec<String>) -> SyntaxError {
    SyntaxError {
        message: message.into(),
        position,
        expected,
    }
}

/// A condition written as text, parsed.
#[derive(Clone, Debug, PartialEq)]
pub struct Expression {
    root: Node,
    slots: usize,
    text: String,
}

impl Expression {
    /// Printed back from what it parsed as.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// Allowed (`Some(true)`), denied, or undecided (`None`); `state` keeps the timers of
    /// `after` and `until` from one call to the next.
    pub fn evaluate(&self, ctx: &Context, state: &mut State) -> Option<bool> {
        if state.text != self.text {
            *state = State::new(self);
        }
        let result = result(&self.root, ctx, &mut state.slots);
        state.evaluated_at = Some(ctx.now);
        result
    }
}

pub fn parse(src: &str) -> Result<Expression, SyntaxError> {
    let mut parser = Parser {
        src: src.chars().collect(),
        pos: 0,
        slots: 0,
    };
    let root = parser.value(Some(Type::Condition))?;
    parser.skip();
    if parser.pos < parser.src.len() {
        return Err(error("Unused characters after the end", parser.pos, vec![]));
    }
    let text = root.print();
    Ok(Expression {
        root,
        slots: parser.slots,
        text,
    })
}

struct Parser {
    src: Vec<char>,
    pos: usize,
    slots: usize,
}

impl Parser {
    fn skip(&mut self) {
        while self.pos < self.src.len() && self.src[self.pos].is_whitespace() {
            self.pos += 1;
        }
    }

    /// Where the next thing starts.
    fn at(&mut self) -> usize {
        self.skip();
        self.pos
    }

    fn peek(&mut self, c: char) -> bool {
        self.skip();
        self.src.get(self.pos) == Some(&c)
    }

    fn expect(&mut self, c: char, func: Func) -> Result<(), SyntaxError> {
        if self.peek(c) {
            self.pos += 1;
            return Ok(());
        }
        let found =
            (self.src.get(self.pos)).map_or_else(|| "the end".to_owned(), |f| format!("'{f}'"));
        let message = format!(
            "Expected '{c}' in '{}', found {found}, written as {}",
            func.name(),
            func.example()
        );
        Err(error(message, self.pos, vec![c.to_string()]))
    }

    /// An argument written plainly, up to the next `,` or `)`.
    fn word(&mut self) -> String {
        self.skip();
        let start = self.pos;
        while self.pos < self.src.len() && !matches!(self.src[self.pos], ',' | ')') {
            self.pos += 1;
        }
        self.src[start..self.pos]
            .iter()
            .collect::<String>()
            .trim()
            .to_owned()
    }

    fn number(&mut self) -> Result<f64, SyntaxError> {
        let at = self.at();
        let text = self.word();
        if text.is_empty() {
            return Err(error("Expected a number", at, vec![]));
        }
        let plain = text.replace('_', "");
        if !is_number(&plain) {
            return Err(error(format!("'{text}' is not a number"), at, vec![]));
        }
        plain
            .parse()
            .map_err(|_| error(format!("'{text}' is not a number"), at, vec![]))
    }

    /// One of `names`, which are of `what`.
    fn constant(&mut self, names: &[&str], what: &str) -> Result<usize, SyntaxError> {
        let at = self.at();
        let text = self.word();
        let lower = text.to_lowercase();
        names.iter().position(|n| *n == lower).ok_or_else(|| {
            let names = names.iter().map(|n| (*n).to_owned()).collect();
            error(format!("Unknown {what} '{text}'"), at, names)
        })
    }

    fn slot(&mut self) -> usize {
        self.slots += 1;
        self.slots - 1
    }

    /// A call that gives `want` (any type for none).
    fn value(&mut self, want: Option<Type>) -> Result<Node, SyntaxError> {
        let start = self.at();
        while self.pos < self.src.len()
            && (self.src[self.pos].is_ascii_alphabetic() || self.src[self.pos] == '-')
        {
            self.pos += 1;
        }
        let name = self.src[start..self.pos]
            .iter()
            .collect::<String>()
            .to_lowercase();
        let names = names_returning(want);
        if name.is_empty() {
            let message = want.map_or("Expected a value".to_owned(), |t| {
                format!("Expected a {}", t.label())
            });
            return Err(error(message, start, names));
        }
        let Some(&(func, ..)) = FUNCS.iter().find(|f| f.1 == name) else {
            return Err(error(format!("Unknown value type '{name}'"), start, names));
        };
        if let Some(want) = want
            && func.returns() != want
        {
            let message = format!(
                "'{name}' gives a {}, a {} is needed here",
                func.returns().label(),
                want.label()
            );
            return Err(error(message, start, names));
        }
        self.expect('(', func)?;
        let node = self.arguments(func)?;
        self.expect(')', func)?;
        Ok(node)
    }

    fn arguments(&mut self, func: Func) -> Result<Node, SyntaxError> {
        let condition = Some(Type::Condition);
        Ok(match func {
            Func::All | Func::Any | Func::One | Func::None => {
                let mut children = vec![self.value(condition)?];
                while self.peek(',') {
                    self.pos += 1;
                    children.push(self.value(condition)?);
                }
                Node::Combine(func, children)
            }
            Func::If => {
                let a = self.value(Some(Type::Number))?;
                let op = self.operator()?;
                let b = self.value(Some(Type::Number))?;
                Node::Compare(Box::new(a), op, Box::new(b))
            }
            Func::Equal => {
                let a = self.value(None)?;
                self.expect(',', func)?;
                let b = self.value(Some(a.kind()))?;
                Node::Equal(Box::new(a), Box::new(b))
            }
            Func::HasEffect => {
                let at = self.at();
                let text = self.word();
                let Some(e) = effect(&text) else {
                    let names = EFFECTS.iter().map(|e| e.0.to_owned()).collect();
                    return Err(error(format!("Unknown effect '{text}'"), at, names));
                };
                self.expect(',', func)?;
                Node::HasEffect(e, Box::new(self.value(Some(Type::Ship))?))
            }
            Func::HasFormation => {
                let at = self.at();
                let text = self.word();
                let lower = text.to_lowercase();
                let Some(&f) = Formation::ALL.iter().find(|f| formation_name(**f) == lower) else {
                    let names = Formation::ALL.iter().map(|f| formation_name(*f)).collect();
                    return Err(error(format!("Unknown formation '{text}'"), at, names));
                };
                self.expect(',', func)?;
                Node::HasFormation(f, Box::new(self.value(Some(Type::Ship))?))
            }
            Func::HasRelation => {
                let relation = self.constant(&RELATIONS, "relation")?;
                self.expect(',', func)?;
                Node::HasRelation(relation, Box::new(self.value(Some(Type::Ship))?))
            }
            Func::After => {
                let at = self.at();
                let seconds = self.number()?;
                if seconds < 0.0 {
                    return Err(error("The time cannot be negative", at, vec![]));
                }
                self.expect(',', func)?;
                let condition = Box::new(self.value(condition)?);
                Node::After {
                    millis: (seconds * 1000.0).round() as Ms,
                    condition,
                    slot: self.slot(),
                }
            }
            Func::Until => {
                let from = Box::new(self.value(condition)?);
                self.expect(',', func)?;
                let until = Box::new(self.value(condition)?);
                Node::Until {
                    from,
                    until,
                    slot: self.slot(),
                }
            }
            Func::HasQuest => Node::HasQuest,
            Func::Hero | Func::Target | Func::HeroMap => Node::Source(func),
            Func::Health | Func::ShipLoc | Func::Name => {
                Node::OfShip(func, Box::new(self.value(Some(Type::Ship))?))
            }
            Func::Distance => {
                let a = self.value(Some(Type::Location))?;
                self.expect(',', func)?;
                let b = self.value(Some(Type::Location))?;
                Node::Distance(Box::new(a), Box::new(b))
            }
            Func::StatType => {
                let at = self.at();
                let text = self.word();
                let Some(key) = stat(&text) else {
                    let names = STATS.iter().map(|s| format!("general:{s}")).collect();
                    return Err(error(format!("Unknown stat-type '{text}'"), at, names));
                };
                self.expect(',', func)?;
                Node::Stat(key, self.constant(&STAT_PARTS, "data-type")?)
            }
            Func::HpType => {
                let part = self.constant(&HEALTH_PARTS, "hp-type")?;
                self.expect(',', func)?;
                Node::HpType(part, Box::new(self.value(Some(Type::Health))?))
            }
            Func::Number => Node::Number(self.number()?),
            Func::Percent => Node::Percent(self.number()?),
            Func::Boolean => {
                let at = self.at();
                match self.word().to_lowercase().as_str() {
                    "true" => Node::Boolean(Some(true)),
                    "false" => Node::Boolean(Some(false)),
                    "null" => Node::Boolean(None),
                    other => {
                        let names = vec!["true".into(), "false".into(), "null".into()];
                        let message = format!("Expected true, false or null, not '{other}'");
                        return Err(error(message, at, names));
                    }
                }
            }
            Func::Location => {
                let x = self.number()?;
                self.expect(',', func)?;
                Node::Location(x, self.number()?)
            }
            Func::Map => {
                let at = self.at();
                let text = self.word();
                let mut maps: Vec<_> = map_names().filter(|(id, _)| *id > 0).collect();
                maps.sort();
                let Some(&(id, _)) = maps.iter().find(|(_, n)| n.eq_ignore_ascii_case(&text))
                else {
                    let lower = text.to_lowercase();
                    let mut like: Vec<String> = Vec::new();
                    for (_, n) in &maps {
                        if n.to_lowercase().contains(&lower) && !like.iter().any(|l| l == n) {
                            like.push((*n).to_owned());
                        }
                    }
                    return Err(error(format!("Unknown map '{text}'"), at, like));
                };
                Node::Map(id)
            }
            Func::String => {
                let mut s = String::new();
                while self.pos < self.src.len() && self.src[self.pos] != ')' {
                    if self.src[self.pos] == '\\' && self.src.get(self.pos + 1) == Some(&')') {
                        s.push(')');
                        self.pos += 2;
                    } else {
                        s.push(self.src[self.pos]);
                        self.pos += 1;
                    }
                }
                Node::String(s)
            }
        })
    }

    fn operator(&mut self) -> Result<Op, SyntaxError> {
        self.skip();
        for (op, symbol) in OPS {
            if self.src[self.pos..].starts_with(&symbol.chars().collect::<Vec<_>>()) {
                self.pos += symbol.len();
                return Ok(op);
            }
        }
        let expected = OPS.iter().map(|o| o.1.to_owned()).collect();
        Err(error(
            "Expected a comparison: >, >=, =, <= or <",
            self.pos,
            expected,
        ))
    }
}

/// `-?(\d+(\.\d*)?|\.\d+)`.
fn is_number(s: &str) -> bool {
    let s = s.strip_prefix('-').unwrap_or(s);
    let (whole, fraction) = s.split_once('.').map_or((s, None), |(w, f)| (w, Some(f)));
    let digits = |p: &str| p.chars().all(|c| c.is_ascii_digit());
    match fraction {
        None => !whole.is_empty() && digits(whole),
        Some(f) => digits(whole) && digits(f) && !(whole.is_empty() && f.is_empty()),
    }
}

/// A stat's key: `general:uridium`, or the name alone.
fn stat(text: &str) -> Option<usize> {
    let lower = text.to_lowercase();
    let parts: Vec<&str> = lower.split(':').collect();
    let (["general", name] | [name]) = parts.as_slice() else {
        return None;
    };
    STATS.iter().position(|s| s == name)
}

/// What a text condition reads.
pub struct Context<'a> {
    pub world: &'a World,
    /// The ship the hero fires at, or has selected.
    pub target: Option<&'a Ship>,
    /// The session's [`STATS`].
    pub gains: &'a [Gain; 4],
    pub now: Ms,
}

/// The timers of a text's `after`s and `until`s: an `after`'s deadline, an
/// `until` on (`Some`) or off.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct State {
    text: String,
    slots: Vec<Option<Ms>>,
    pub evaluated_at: Option<Ms>,
}

impl State {
    fn new(expression: &Expression) -> Self {
        Self {
            text: expression.text.clone(),
            slots: vec![None; expression.slots],
            evaluated_at: None,
        }
    }

    /// After a gap (paused, dead): every timer starts over.
    pub fn reset(&mut self) {
        self.slots.fill(None);
    }
}

#[derive(Clone, Copy)]
enum ShipRef<'a> {
    Hero(&'a Hero),
    Other(&'a Ship),
}

impl ShipRef<'_> {
    fn id(self) -> i32 {
        match self {
            Self::Hero(h) => h.user_id,
            Self::Other(s) => s.user_id,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct Health {
    hp: f64,
    hp_max: f64,
    shield: f64,
    shield_max: f64,
    hull: f64,
}

#[derive(Clone)]
enum Value<'a> {
    Result(Option<bool>),
    Number(f64),
    Ship(ShipRef<'a>),
    Health(Health),
    Location(f64, f64),
    Map(u32),
    String(String),
}

/// A condition's verdict; anything else (or nothing) is undecided.
fn result(node: &Node, ctx: &Context, slots: &mut [Option<Ms>]) -> Option<bool> {
    match eval(node, ctx, slots) {
        Some(Value::Result(r)) => r,
        _ => None,
    }
}

fn number(node: &Node, ctx: &Context, slots: &mut [Option<Ms>]) -> Option<f64> {
    match eval(node, ctx, slots)? {
        Value::Number(n) => Some(n),
        _ => None,
    }
}

fn ship<'a>(node: &Node, ctx: &Context<'a>, slots: &mut [Option<Ms>]) -> Option<ShipRef<'a>> {
    match eval(node, ctx, slots)? {
        Value::Ship(s) => Some(s),
        _ => None,
    }
}

fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(a), Value::Number(b)) => a == b,
        (Value::Map(a), Value::Map(b)) => a == b,
        (Value::Ship(a), Value::Ship(b)) => a.id() == b.id(),
        (Value::Health(a), Value::Health(b)) => {
            a.hp == b.hp
                && a.shield == b.shield
                && a.hull == b.hull
                && a.hp_max == b.hp_max
                && a.shield_max == b.shield_max
        }
        (Value::Location(ax, ay), Value::Location(bx, by)) => ax == bx && ay == by,
        (Value::String(a), Value::String(b)) => a == b,
        (Value::Result(a), Value::Result(b)) => a == b,
        _ => false,
    }
}

fn eval<'a>(node: &Node, ctx: &Context<'a>, slots: &mut [Option<Ms>]) -> Option<Value<'a>> {
    let world = ctx.world;
    let verdict = |b: bool| Some(Value::Result(Some(b)));
    match node {
        Node::Combine(func, children) => {
            let (mut allowed, mut denied) = (0, 0);
            for child in children {
                match result(child, ctx, slots) {
                    Some(true) => allowed += 1,
                    Some(false) => denied += 1,
                    None => {}
                }
            }
            let n = children.len();
            let (least, most) = match func {
                Func::All => (n, n),
                Func::Any => (1, n),
                Func::One => (1, 1),
                _ => (0, 0),
            };
            Some(Value::Result(if allowed > most {
                Some(false)
            } else if allowed >= least {
                Some(true)
            } else if allowed + denied > 0 {
                Some(false)
            } else {
                None
            }))
        }
        Node::Compare(a, op, b) => {
            let a = number(a, ctx, slots);
            let b = number(b, ctx, slots);
            match (a, b) {
                (Some(a), Some(b)) => verdict(op.test(a, b)),
                _ => Some(Value::Result(None)),
            }
        }
        Node::Equal(a, b) => {
            let a = eval(a, ctx, slots);
            let b = eval(b, ctx, slots);
            match (a, b) {
                (Some(a), Some(b)) => verdict(same(&a, &b)),
                _ => Some(Value::Result(None)),
            }
        }
        Node::HasEffect(e, s) => {
            let Some(s) = ship(s, ctx, slots) else {
                return Some(Value::Result(None));
            };
            let on = EFFECTS[*e]
                .1
                .is_some_and(|effect| world.has_effect(s.id(), effect));
            verdict(on)
        }
        Node::HasFormation(f, s) => {
            let Some(s) = ship(s, ctx, slots) else {
                return Some(Value::Result(None));
            };
            let flies = match s {
                ShipRef::Hero(_) => {
                    let item = world.formation.as_deref();
                    let now = Formation::ALL.iter().find(|f| Some(f.item()) == item);
                    *now.unwrap_or(&Formation::Standard) == *f
                }
                ShipRef::Other(s) if !s.npc => {
                    let index = Formation::ALL.iter().position(|x| x == f);
                    index.is_some_and(|i| s.formation.unwrap_or(0) == i as i32)
                }
                ShipRef::Other(_) => *f == Formation::Standard,
            };
            verdict(flies)
        }
        Node::HasRelation(r, s) => {
            let s = ship(s, ctx, slots);
            let other = match s {
                Some(ShipRef::Other(o)) => Some(o),
                _ => None,
            };
            let faction = world.faction();
            let holds = match RELATIONS[*r] {
                "no-target" => s.is_none(),
                "npc" => other.is_some_and(|o| o.npc),
                // An NPC is of no faction: an enemy.
                "enemy" => other.is_some_and(|o| o.kind(faction) != ShipKind::Ally),
                "allied" => other.is_some_and(|o| !o.npc && o.clan_friend == Some(true) && !o.pact),
                _ => other.is_some_and(|o| !o.npc && o.pact),
            };
            verdict(holds)
        }
        Node::After {
            millis,
            condition,
            slot,
        } => {
            if result(condition, ctx, slots) == Some(true) {
                slots[*slot].get_or_insert(ctx.now + millis);
            } else {
                slots[*slot] = None;
            }
            verdict(slots[*slot].is_some_and(|at| ctx.now >= at))
        }
        Node::Until { from, until, slot } => {
            let on = slots[*slot].is_some();
            let on = if on {
                result(until, ctx, slots) != Some(true)
            } else {
                result(from, ctx, slots) == Some(true)
            };
            slots[*slot] = on.then_some(0);
            verdict(on)
        }
        Node::HasQuest => verdict(!world.quests.is_empty()),
        Node::Distance(a, b) => {
            let (Some(Value::Location(ax, ay)), Some(Value::Location(bx, by))) =
                (eval(a, ctx, slots), eval(b, ctx, slots))
            else {
                return None;
            };
            Some(Value::Number((ax - bx).hypot(ay - by)))
        }
        Node::OfShip(func, s) => {
            let s = ship(s, ctx, slots)?;
            match func {
                Func::Health => Some(Value::Health(match s {
                    ShipRef::Hero(h) => Health {
                        hp: h.hitpoints as f64,
                        hp_max: h.hitpoints_max as f64,
                        shield: f64::from(h.shield),
                        shield_max: f64::from(h.shield_max),
                        hull: f64::from(h.nano_hull),
                    },
                    ShipRef::Other(o) => {
                        let (hp, hp_max) = o.hull?;
                        let (shield, shield_max) = o.shield.unwrap_or((0, 0));
                        Health {
                            hp: hp as f64,
                            hp_max: hp_max as f64,
                            shield: f64::from(shield),
                            shield_max: f64::from(shield_max),
                            hull: 0.0,
                        }
                    }
                })),
                Func::ShipLoc => {
                    let (x, y) = match s {
                        ShipRef::Hero(h) => h.motion.at(ctx.now),
                        ShipRef::Other(o) => o.motion.at(ctx.now),
                    };
                    Some(Value::Location(f64::from(x), f64::from(y)))
                }
                _ => Some(Value::String(match s {
                    ShipRef::Hero(h) => h.name.clone(),
                    ShipRef::Other(o) => o.name.clone(),
                })),
            }
        }
        Node::Source(Func::Hero) => world.hero.as_ref().map(|h| Value::Ship(ShipRef::Hero(h))),
        Node::Source(Func::Target) => ctx.target.map(|t| Value::Ship(ShipRef::Other(t))),
        Node::Source(_) => world.map_id.map(Value::Map),
        Node::Stat(key, part) => {
            let gain = ctx.gains[*key];
            let current = gain.total? as f64;
            let (earned, spent) = (gain.earned as f64, gain.spent as f64);
            Some(Value::Number(match *part {
                0 => current - earned + spent,
                1 => current,
                2 => earned,
                3 => spent,
                _ => earned - spent,
            }))
        }
        Node::HpType(part, health) => {
            let Value::Health(h) = eval(health, ctx, slots)? else {
                return None;
            };
            let share = |now: f64, max: f64| if max > 0.0 { now / max } else { 1.0 };
            Some(Value::Number(match *part {
                0 => share(h.hp, h.hp_max),
                1 => share(h.shield, h.shield_max),
                2 => h.hp,
                3 => h.shield,
                _ => h.hull,
            }))
        }
        Node::Number(n) => Some(Value::Number(*n)),
        Node::Percent(n) => Some(Value::Number(n / 100.0)),
        Node::Boolean(b) => Some(Value::Result(*b)),
        Node::Location(x, y) => Some(Value::Location(*x, *y)),
        Node::Map(id) => Some(Value::Map(*id)),
        Node::String(s) => Some(Value::String(s.clone())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::{spawn, with_hero};
    use orbiter_protocol::{
        Message, ShipCreateCommand, ShipInitializationCommand, VisualModifier,
        VisualModifierCommand,
    };

    /// The hero (7) at 0,0 with 400 of 1000 hull, a full shield and 250 nano hull, on 1-1; an NPC (9) at
    /// 300,400 with half its hull.
    fn world() -> World {
        let mut world = with_hero(ShipInitializationCommand {
            userId: 7,
            userName: "Bob)".into(),
            factionId: 1,
            hitPoints: 400,
            hitMax: 1000,
            shield: 100,
            shieldMax: 100,
            nanoHull: 250,
            maxNanoHull: 500,
            ..Default::default()
        });
        spawn(
            &mut world,
            ShipCreateCommand {
                userId: 9,
                userName: "-=[ Streuner ]=-".into(),
                npc: true,
                x: 300,
                y: 400,
                ..Default::default()
            },
        );
        world.ships.get_mut(&9).unwrap().hull = Some((500, 1000));
        world.map_id = Some(1);
        world
    }

    /// `src`'s verdict against `world`, the NPC targeted or not, at `now`, with `state`.
    fn check(src: &str, world: &World, target: bool, now: Ms, state: &mut State) -> Option<bool> {
        let gains = [
            Gain::default(),
            Gain {
                earned: 300,
                spent: 100,
                total: Some(5000),
            },
            Gain::default(),
            Gain::default(),
        ];
        let ctx = Context {
            world,
            target: target.then(|| &world.ships[&9]),
            gains: &gains,
            now,
        };
        parse(src).unwrap().evaluate(&ctx, state)
    }

    fn holds(src: &str, world: &World, target: bool) -> Option<bool> {
        check(src, world, target, 0, &mut State::default())
    }

    fn fails(src: &str) -> SyntaxError {
        parse(src).expect_err(src)
    }

    #[test]
    fn prints_back_what_it_parsed() {
        let example = "all(if(hp-type(hp-percent, health(hero())) < percent(50)), \
                       has-effect(ish, target()))";
        assert_eq!(parse(example).unwrap().text(), example);
        let loose = "  ALL ( IF( number( 1_500.50 )>=Distance(ship-loc(target()),location(1, 2.25)) \
                     ), after( 7.5 ,boolean( NULL )) ,has-formation(Double-Arrow,hero()) ) ";
        assert_eq!(
            parse(loose).unwrap().text(),
            "all(if(number(1_500.5) >= distance(ship-loc(target()), location(1, 2.25))), \
             after(7.5, boolean(null)), has-formation(double-arrow, hero()))"
        );
        for (src, text) in [
            (
                "if(stat-type(URIDIUM, Earned) > number(-0.5))",
                "if(stat-type(general:uridium, earned) > number(-0.5))",
            ),
            ("equal(hero-map(), map(1-1))", "equal(hero-map(), map(1-1))"),
            (
                "equal(name(hero()), string(Bob\\)))",
                "equal(name(hero()), string(Bob\\)))",
            ),
            (
                "until(has-quest(), has-relation(Not-Attack-Pact, target()))",
                "until(has-quest(), has-relation(not-attack-pact, target()))",
            ),
            (
                "if(number(1234567) = number(.5))",
                "if(number(1_234_567) = number(0.5))",
            ),
        ] {
            assert_eq!(parse(src).unwrap().text(), text);
        }
    }

    #[test]
    fn says_why_a_text_does_not_parse_and_where() {
        let e = fails("");
        assert_eq!(e.describe(), "Expected a condition (at character 1)");
        assert_eq!(e.expected[..5], ["all", "any", "one", "none", "if"]);
        assert_eq!(e.expected.len(), 13);
        assert_eq!(
            fails("foo()").describe(),
            "Unknown value type 'foo' (at character 1)"
        );
        assert_eq!(
            fails("hero()").describe(),
            "'hero' gives a ship, a condition is needed here (at character 1)"
        );
        let e = fails("all(boolean(true)");
        assert_eq!(
            e.describe(),
            "Expected ')' in 'all', found the end, written as all(a, b, ...) (at character 18)"
        );
        assert_eq!(e.expected, [")"]);
        assert_eq!(
            fails("has-effect(ish target())").message,
            "Unknown effect 'ish target('"
        );
        assert_eq!(
            fails("has-effect(npc-ish)").message,
            "Expected ',' in 'has-effect', found ')', written as has-effect(ish, target())"
        );
        assert_eq!(
            fails("boolean true").message,
            "Expected '(' in 'boolean', found 't', written as boolean(true)"
        );
        let e = fails("if(number(1) ! number(2))");
        assert_eq!(
            e.describe(),
            "Expected a comparison: >, >=, =, <= or < (at character 14)"
        );
        assert_eq!(e.expected, [">=", "<=", ">", "<", "="]);
        assert_eq!(
            fails("if(number( abc) > number(1))").describe(),
            "'abc' is not a number (at character 12)"
        );
        assert_eq!(
            fails("if(number(1e3) > number(1))").message,
            "'1e3' is not a number"
        );
        assert_eq!(
            fails("if(number() > number(1))").message,
            "Expected a number"
        );
        assert_eq!(fails("if(50 > number(1))").message, "Expected a number");
        assert_eq!(
            fails("if(number(1) > hero())").message,
            "'hero' gives a ship, a number is needed here"
        );
        let e = fails("has-effect(shiny, hero())");
        assert_eq!(e.describe(), "Unknown effect 'shiny' (at character 12)");
        assert_eq!(e.expected.len(), 64);
        assert_eq!(
            fails("has-formation(kite, hero())").message,
            "Unknown formation 'kite'"
        );
        let e = fails("has-relation(Foe, target())");
        assert_eq!(e.message, "Unknown relation 'Foe'");
        assert_eq!(
            e.expected,
            ["no-target", "npc", "enemy", "allied", "not-attack-pact"]
        );
        assert_eq!(
            fails("if(hp-type(armor, health(hero())) > number(0))").message,
            "Unknown hp-type 'armor'"
        );
        let e = fails("if(stat-type(general:gold, earned) > number(1))");
        assert_eq!(e.message, "Unknown stat-type 'general:gold'");
        assert_eq!(e.expected[0], "general:credits");
        assert_eq!(
            fails("if(stat-type(uridium, total) > number(1))").message,
            "Unknown data-type 'total'"
        );
        let e = fails("after(-1, boolean(true))");
        assert_eq!(e.describe(), "The time cannot be negative (at character 7)");
        let e = fails("boolean(maybe)");
        assert_eq!(e.message, "Expected true, false or null, not 'maybe'");
        assert_eq!(e.expected, ["true", "false", "null"]);
        assert_eq!(
            fails("equal(map(1-1), number(1))").message,
            "'number' gives a number, a map is needed here"
        );
        let e = fails("equal(hero-map(), map(1-))");
        assert_eq!(e.message, "Unknown map '1-'");
        assert!(e.expected.contains(&"1-1".to_owned()) && !e.expected.contains(&"2-1".to_owned()));
        assert_eq!(
            fails("boolean(true) x").describe(),
            "Unused characters after the end (at character 15)"
        );
        assert_eq!(
            fails("all(, boolean(true))").message,
            "Expected a condition"
        );
        assert_eq!(fails("all()").message, "Expected a condition");
        assert_eq!(fails("equal(, hero())").message, "Expected a value");
    }

    #[test]
    fn reads_the_hero_and_its_target() {
        let world = world();
        let low = "if(hp-type(hp-percent, health(hero())) < percent(50))";
        assert_eq!(holds(low, &world, false), Some(true));
        assert_eq!(
            holds(
                "if(hp-type(hp, health(hero())) = number(400))",
                &world,
                false
            ),
            Some(true)
        );
        assert_eq!(
            holds(
                "if(hp-type(shield-percent, health(hero())) >= percent(100))",
                &world,
                false
            ),
            Some(true)
        );
        assert_eq!(
            holds(
                "if(hp-type(nano-hull, health(hero())) = number(250))",
                &world,
                false
            ),
            Some(true)
        );
        let target_half = "if(hp-type(hp-percent, health(target())) <= percent(50))";
        assert_eq!(holds(target_half, &world, true), Some(true));
        // No target: undecided, so not holding.
        assert_eq!(holds(target_half, &world, false), None);
        assert_eq!(
            holds(
                "if(distance(ship-loc(hero()), ship-loc(target())) = number(500))",
                &world,
                true
            ),
            Some(true)
        );
        assert_eq!(
            holds("has-relation(no-target, target())", &world, false),
            Some(true)
        );
        assert_eq!(
            holds("has-relation(npc, target())", &world, true),
            Some(true)
        );
        assert_eq!(
            holds("has-relation(enemy, target())", &world, true),
            Some(true)
        );
        assert_eq!(
            holds("has-relation(allied, target())", &world, true),
            Some(false)
        );
        assert_eq!(
            holds(
                "equal(name(target()), string(-=[ Streuner ]=-))",
                &world,
                true
            ),
            Some(true)
        );
        assert_eq!(
            holds("equal(name(hero()), string(Bob\\)))", &world, true),
            Some(true)
        );
        assert_eq!(holds("equal(hero(), target())", &world, true), Some(false));
        assert_eq!(
            holds("equal(hero-map(), map(1-1))", &world, false),
            Some(true)
        );
        assert_eq!(
            holds("equal(hero-map(), map(1-2))", &world, false),
            Some(false)
        );
        assert_eq!(
            holds(
                "if(stat-type(general:uridium, difference) = number(200))",
                &world,
                false
            ),
            Some(true)
        );
        assert_eq!(
            holds(
                "if(stat-type(uridium, initial) = number(4800))",
                &world,
                false
            ),
            Some(true)
        );
        // A currency not heard of yet: undecided.
        assert_eq!(
            holds("if(stat-type(credits, current) > number(0))", &world, false),
            None
        );
        assert_eq!(holds("has-quest()", &world, false), Some(false));
        // An NPC flies the standard formation; so does the hero before its item said otherwise.
        assert_eq!(
            holds("has-formation(standard, target())", &world, true),
            Some(true)
        );
        assert_eq!(
            holds("has-formation(diamond, hero())", &world, false),
            Some(false)
        );
        let mut world = world;
        world.formation = Some(Formation::Diamond.item().into());
        assert_eq!(
            holds("has-formation(diamond, hero())", &world, false),
            Some(true)
        );
    }

    #[test]
    fn effects_come_from_visual_modifiers_and_unshown_ones_are_never_on() {
        let mut world = world();
        world.apply(
            &Message::VisualModifierCommand(VisualModifierCommand {
                userId: 9,
                modifier: VisualModifier::INVINCIBILITY,
                activated: true,
                ..Default::default()
            }),
            0,
        );
        assert_eq!(
            holds("has-effect(npc-ish, target())", &world, true),
            Some(true)
        );
        assert_eq!(
            holds("has-effect(npc-ish, hero())", &world, true),
            Some(false)
        );
        assert_eq!(
            holds("has-effect(ish, target())", &world, true),
            Some(false)
        );
        assert_eq!(holds("has-effect(npc-ish, target())", &world, false), None);
        let example = "all(if(hp-type(hp-percent, health(hero())) < percent(50)), \
                       has-effect(npc-ish, target()))";
        assert_eq!(holds(example, &world, true), Some(true));
    }

    #[test]
    fn combinations_count_what_is_allowed() {
        let world = world();
        let cases = [
            ("all(boolean(true), boolean(true))", Some(true)),
            ("all(boolean(true), boolean(false))", Some(false)),
            // One undecided with one allowed: denied.
            ("all(boolean(true), boolean(null))", Some(false)),
            ("all(boolean(null), boolean(null))", None),
            ("any(boolean(false), boolean(true))", Some(true)),
            ("any(boolean(false), boolean(null))", Some(false)),
            ("any(boolean(null))", None),
            ("one(boolean(true), boolean(true))", Some(false)),
            ("one(boolean(true), boolean(false))", Some(true)),
            ("none(boolean(false), boolean(null))", Some(true)),
            ("none(boolean(true))", Some(false)),
            ("none(boolean(null))", Some(true)),
            ("equal(boolean(true), boolean(true))", Some(true)),
            ("equal(target(), hero())", None),
        ];
        for (src, want) in cases {
            assert_eq!(holds(src, &world, false), want, "{src}");
        }
    }

    #[test]
    fn after_and_until_keep_their_time_between_calls() {
        let mut world = world();
        let mut state = State::default();
        let after = "after(1.5, equal(hero-map(), map(1-1)))";
        assert_eq!(check(after, &world, false, 1000, &mut state), Some(false));
        assert_eq!(check(after, &world, false, 2499, &mut state), Some(false));
        assert_eq!(check(after, &world, false, 2500, &mut state), Some(true));
        world.map_id = Some(2);
        assert_eq!(check(after, &world, false, 2600, &mut state), Some(false));
        world.map_id = Some(1);
        assert_eq!(check(after, &world, false, 2700, &mut state), Some(false));
        state.reset();
        assert_eq!(check(after, &world, false, 9000, &mut state), Some(false));

        let until = "until(equal(hero-map(), map(1-2)), equal(hero-map(), map(1-3)))";
        let mut state = State::default();
        assert_eq!(check(until, &world, false, 0, &mut state), Some(false));
        world.map_id = Some(2);
        assert_eq!(check(until, &world, false, 1, &mut state), Some(true));
        world.map_id = Some(1);
        assert_eq!(check(until, &world, false, 2, &mut state), Some(true));
        world.map_id = Some(3);
        assert_eq!(check(until, &world, false, 3, &mut state), Some(false));
        world.map_id = Some(1);
        assert_eq!(check(until, &world, false, 4, &mut state), Some(false));
        // Another text starts its own timers.
        world.map_id = Some(2);
        assert_eq!(check(until, &world, false, 5, &mut state), Some(true));
        assert_eq!(check(after, &world, false, 6, &mut state), Some(false));
    }

    #[test]
    fn numbers_print_in_decimal_format() {
        assert_eq!(format_number(0.0), "0");
        assert_eq!(format_number(1500.0), "1_500");
        assert_eq!(format_number(-1234.5), "-1_234.5");
        assert_eq!(format_number(0.1234567), "0.123457");
        assert!(is_number("-.5") && is_number("5.") && is_number("12"));
        assert!(!is_number(".") && !is_number("-") && !is_number("+1") && !is_number("1.2.3"));
    }
}
