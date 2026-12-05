//! Conditions: up to three clauses read left to right, each a
//! subject's value against a number, or yes/no. A value that isn't there (the target's, with no
//! target) fails every comparison.

use super::world::{Ms, Ship, World};
use crate::api::{Clause, Comparator, Condition, Join, ShipEffect, ShipKind, Subject};
use crate::game::geometry::distance;
use crate::game::world::effect::{PVP_PROTECTION, REVENGE};

/// [`Subject::EnemiesNearby`]'s reach.
const NEARBY: f64 = 1500.0;
/// The window of "regenerating".
const RECENT: Ms = 1000;

/// Whether `condition` holds, `target` being the ship fired at.
pub fn holds(condition: &Condition, world: &World, target: Option<&Ship>, now: Ms) -> bool {
    let clause = |c: &Clause| test(c, world, target, now);
    let joined = |held: bool, join: Join, next: &Clause| match join {
        Join::OnlyFirst => held,
        Join::And => held && clause(next),
        Join::Or => held || clause(next),
    };
    let first = clause(&condition.first);
    if condition.join == Join::OnlyFirst {
        return first;
    }
    let second = joined(first, condition.join, &condition.second);
    joined(second, condition.second_join, &condition.third)
}

fn test(clause: &Clause, world: &World, target: Option<&Ship>, now: Ms) -> bool {
    let yes_no = matches!(clause.comparator, Comparator::IsTrue | Comparator::IsFalse);
    if clause.subject == Subject::Always && yes_no {
        return clause.comparator == Comparator::IsTrue;
    }
    let a = value(clause.subject, clause.effect, world, target, now);
    let v = clause.value;
    if a.is_nan() {
        return false;
    }
    match clause.comparator {
        Comparator::AtMost => a <= v,
        Comparator::Below => a < v,
        Comparator::AtLeast => a >= v,
        Comparator::Above => a > v,
        Comparator::Equals => (a - v).abs() < 1e-4,
        Comparator::NotEquals => (a - v).abs() >= 1e-4,
        Comparator::IsTrue => a != 0.0,
        Comparator::IsFalse => a == 0.0,
    }
}

fn yes(b: bool) -> f64 {
    if b { 1.0 } else { 0.0 }
}

fn percent(now: f64, max: f64) -> f64 {
    if max > 0.0 {
        now / max * 100.0
    } else {
        f64::NAN
    }
}

fn value(
    subject: Subject,
    effect: ShipEffect,
    world: &World,
    target: Option<&Ship>,
    now: Ms,
) -> f64 {
    let Some(hero) = world.hero.as_ref() else {
        return f64::NAN;
    };
    let here = hero.motion.at(now);
    let has = |id: i32| world.has_effect(id, effect);
    let enemies = || {
        (world.ships.values())
            .filter(|s| s.kind(hero.faction) == ShipKind::Enemy)
            .map(|s| distance(here, s.motion.at(now)))
    };
    let attacked_by =
        |npc: bool| (world.ships.values()).any(|s| s.npc == npc && s.fires_at(hero.user_id));
    match subject {
        Subject::Always => 1.0,
        Subject::HeroHpPercent => hero.hull_share() * 100.0,
        Subject::HeroHp => hero.hitpoints as f64,
        Subject::HeroShieldPercent => hero.shield_share() * 100.0,
        Subject::HeroShield => f64::from(hero.shield),
        Subject::HeroEffectiveHpPercent => {
            let max = hero.hitpoints_max as f64 + f64::from(hero.shield_max);
            if max > 0.0 {
                (hero.hitpoints as f64 + f64::from(hero.shield)) / max * 100.0
            } else {
                0.0
            }
        }
        Subject::HeroIsAttackedByPlayer => yes(attacked_by(false)),
        Subject::HeroIsAttackedByNpc => yes(attacked_by(true)),
        Subject::HeroIsMoving => yes(hero.motion.moving(now)),
        Subject::EnemiesNearby => enemies().filter(|&d| d <= NEARBY).count() as f64,
        Subject::NearestEnemyDistance => enemies().fold(f64::MAX, f64::min),
        Subject::HasTarget => yes(target.is_some()),
        Subject::TargetDistance => target.map_or(f64::MAX, |t| distance(here, t.motion.at(now))),
        Subject::HeroHasEffect => yes(has(hero.user_id)),
        Subject::PetIsEnabled => yes(world.pet.active),
        _ => {
            let Some(t) = target else {
                return f64::NAN;
            };
            match subject {
                Subject::TargetHpPercent => t
                    .hull
                    .map_or(f64::NAN, |(now, max)| percent(now as f64, max as f64)),
                Subject::TargetHp => t.hull.map_or(f64::NAN, |(now, _)| now as f64),
                Subject::TargetShieldPercent => (t.shield).map_or(f64::NAN, |(now, max)| {
                    percent(f64::from(now), f64::from(max))
                }),
                Subject::TargetShield => t.shield.map_or(f64::NAN, |(now, _)| f64::from(now)),
                Subject::TargetIsPlayer => yes(!t.npc),
                Subject::TargetIsNpc => yes(t.npc),
                Subject::TargetIsAttackingHero => yes(!t.npc && t.fires_at(hero.user_id)),
                Subject::TargetIsShooting => yes(t.laser_target.is_some()),
                Subject::TargetIsShootingSomeoneElse => {
                    yes(t.laser_target.is_some_and(|id| id != hero.user_id))
                }
                Subject::TargetIsMoving => yes(t.motion.moving(now)),
                Subject::TargetSpeed => t.motion.speed(),
                Subject::TargetShieldRegenerating => yes(t
                    .shield_rose_at
                    .is_some_and(|at| now.saturating_sub(at) <= RECENT)),
                // Berserker's revenge (effect 325) and PvP protection (290).
                Subject::TargetIsInvulnerable => yes(world.has_modifier(t.user_id, REVENGE)),
                Subject::TargetHasPvpProtection => {
                    yes(world.has_modifier(t.user_id, PVP_PROTECTION))
                }
                Subject::TargetHasEffect => yes(has(t.user_id)),
                _ => f64::NAN,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::testing::with_hero;
    use orbiter_protocol::{Message, ShipCreateCommand, ShipInitializationCommand, VisualModifier};

    fn world() -> World {
        with_hero(ShipInitializationCommand {
            userId: 7,
            factionId: 1,
            hitPoints: 400,
            hitMax: 1000,
            shield: 100,
            shieldMax: 100,
            ..Default::default()
        })
    }

    fn clause(subject: Subject, comparator: Comparator, value: f64) -> Clause {
        Clause {
            subject,
            comparator,
            value,
            ..Clause::default()
        }
    }

    #[test]
    fn the_default_always_holds() {
        assert!(holds(&Condition::default(), &world(), None, 0));
    }

    #[test]
    fn clauses_join_left_to_right_and_no_target_fails_target_clauses() {
        let world = world();
        let low = clause(Subject::HeroHpPercent, Comparator::Below, 50.0);
        let target_low = clause(Subject::TargetHpPercent, Comparator::Below, 50.0);
        let mut condition = Condition {
            first: target_low.clone(),
            ..Condition::default()
        };
        assert!(!holds(&condition, &world, None, 0));
        // A false target clause fails NOT_EQUALS and IS_FALSE too.
        condition.first.comparator = Comparator::IsFalse;
        assert!(!holds(&condition, &world, None, 0));
        condition.first = target_low;
        condition.join = Join::Or;
        condition.second = low;
        assert!(holds(&condition, &world, None, 0));
        condition.second_join = Join::And;
        condition.third = clause(Subject::HeroIsMoving, Comparator::IsTrue, 0.0);
        assert!(!holds(&condition, &world, None, 0));
    }

    #[test]
    fn effects_come_from_visual_modifiers() {
        let mut world = world();
        world.apply(
            &Message::ShipCreateCommand(ShipCreateCommand {
                userId: 9,
                npc: true,
                modifier: vec![Some(Box::new(orbiter_protocol::VisualModifierCommand {
                    userId: 9,
                    modifier: VisualModifier::INVINCIBILITY,
                    activated: true,
                    ..Default::default()
                }))],
                ..Default::default()
            }),
            0,
        );
        let npc = world.ships[&9].clone();
        let condition = Condition {
            first: Clause {
                subject: Subject::TargetHasEffect,
                comparator: Comparator::IsTrue,
                effect: ShipEffect::NpcIsh,
                value: 0.0,
            },
            ..Condition::default()
        };
        assert!(holds(&condition, &world, Some(&npc), 0));
        world.apply(
            &Message::VisualModifierCommand(orbiter_protocol::VisualModifierCommand {
                userId: 9,
                modifier: VisualModifier::INVINCIBILITY,
                activated: false,
                ..Default::default()
            }),
            0,
        );
        assert!(!holds(&condition, &world, Some(&npc), 0));
    }
}
