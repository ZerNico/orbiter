//! Conditions, as Custom Events, Ammo Rules and the NPC table
//! use them, and the ship effects they read.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// A condition of up to three clauses, read left to right. The
/// default always holds.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Condition {
    pub first: Clause,
    pub join: Join,
    pub second: Clause,
    pub second_join: Join,
    pub third: Clause,
}

#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Clause {
    pub subject: Subject,
    pub comparator: Comparator,
    pub value: f64,
    /// Read by the "has effect" subjects.
    pub effect: ShipEffect,
}

impl Default for Clause {
    fn default() -> Self {
        Self {
            subject: Subject::Always,
            comparator: Comparator::AtMost,
            value: 50.0,
            effect: ShipEffect::PrismaticEndurance,
        }
    }
}

#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, Default)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Join {
    #[default]
    OnlyFirst,
    And,
    Or,
}

#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Comparator {
    AtMost,
    Below,
    AtLeast,
    Above,
    Equals,
    NotEquals,
    IsTrue,
    IsFalse,
}

/// What a clause reads.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum Subject {
    Always,
    HeroHpPercent,
    HeroHp,
    HeroShieldPercent,
    HeroShield,
    HeroEffectiveHpPercent,
    HeroIsAttackedByPlayer,
    HeroIsAttackedByNpc,
    HeroIsMoving,
    EnemiesNearby,
    NearestEnemyDistance,
    HasTarget,
    TargetHpPercent,
    TargetHp,
    TargetShieldPercent,
    TargetShield,
    TargetDistance,
    TargetIsPlayer,
    TargetIsNpc,
    TargetIsAttackingHero,
    TargetIsShooting,
    TargetIsShootingSomeoneElse,
    TargetIsMoving,
    TargetSpeed,
    TargetShieldRegenerating,
    TargetIsInvulnerable,
    TargetHasPvpProtection,
    HeroHasEffect,
    TargetHasEffect,
    PetIsEnabled,
}

/// An effect on a ship (those the server shows).
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum ShipEffect {
    PrismaticEndurance,
    CitadelFortify,
    CitadelProtected,
    DrawFireVictim,
    DiminisherWeakenShields,
    Lightning,
    SolarisIncinerate,
    HecateParticleBeam,
    MimesisPhaseOut,
    PrometheusShotLoaded,
    TartarusSpeedBoost,
    TartarusRapidFire,
    HoloReversalSelf,
    HoloReversalEnemy,
    Assimilate,
    BerserkerShieldLink,
    BerserkerBerserk,
    BerserkerRevenge,
    DisruptorRedirect,
    DisruptorShieldDisarray,
    DisruptorDdol,
    NpcIsh,
    EnergyLeech,
    BattleRepairBot,
    BattleRepairBot2,
    HpLink,
    PvpProtection,
    MarkedTargetRed,
    MarkedTargetBlue,
    SpeedBurstTech,
    AntiMineTransmitterTech,
    StickyBomb,
    EmperorLordakiumSpawn,
    Infection,
    PolarityPositive,
    PolarityNegative,
    Polarity,
    BigPumpkinAbility1,
    DeflectorShield,
    CooldownTimer,
    LeonovHomeBonus,
    WarpAnimation,
    WarpPowerup,
    BoxCollecting,
    BootyCollecting,
}

impl ShipEffect {
    /// The `VisualModifier`s that show it.
    pub fn modifiers(self) -> &'static [i16] {
        match self {
            Self::PrismaticEndurance => &[105],
            Self::CitadelFortify => &[8],
            Self::CitadelProtected => &[10],
            Self::DrawFireVictim => &[12],
            Self::DiminisherWeakenShields => &[120],
            Self::Lightning => &[118],
            Self::SolarisIncinerate => &[87],
            Self::HecateParticleBeam => &[74],
            Self::MimesisPhaseOut => &[4],
            Self::PrometheusShotLoaded => &[67],
            Self::TartarusSpeedBoost => &[0],
            Self::TartarusRapidFire => &[1],
            Self::HoloReversalSelf => &[103],
            Self::HoloReversalEnemy => &[104],
            Self::Assimilate => &[99],
            Self::BerserkerShieldLink => &[83],
            Self::BerserkerBerserk => &[84],
            Self::BerserkerRevenge => &[85],
            Self::DisruptorRedirect => &[81],
            Self::DisruptorShieldDisarray => &[80],
            Self::DisruptorDdol => &[82],
            Self::NpcIsh => &[33],
            Self::EnergyLeech => &[59],
            Self::BattleRepairBot => &[60],
            Self::BattleRepairBot2 => &[61],
            Self::HpLink => &[86],
            Self::PvpProtection => &[79],
            Self::MarkedTargetRed => &[55],
            Self::MarkedTargetBlue => &[53, 54],
            Self::SpeedBurstTech => &[95],
            Self::AntiMineTransmitterTech => &[96],
            Self::StickyBomb => &[28, 47],
            Self::EmperorLordakiumSpawn => &[48],
            Self::Infection => &[57],
            Self::PolarityPositive => &[43],
            Self::PolarityNegative => &[44],
            Self::Polarity => &[45],
            Self::BigPumpkinAbility1 => &[29, 30],
            Self::DeflectorShield => &[34],
            Self::CooldownTimer => &[34, 35, 71],
            Self::LeonovHomeBonus => &[24],
            Self::WarpAnimation => &[22],
            Self::WarpPowerup => &[46],
            Self::BoxCollecting => &[90],
            Self::BootyCollecting => &[72],
        }
    }
}

/// A condition written as text, as the server reads it: as it prints it back, or why not, where
/// (from 0) and what would do there.
#[derive(Serialize, TS, Clone, Debug, PartialEq)]
#[serde(tag = "type")]
#[ts(export)]
pub enum ParsedCondition {
    Parsed {
        text: String,
    },
    Error {
        message: String,
        position: u32,
        expected: Vec<String>,
    },
}
