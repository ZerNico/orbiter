//! Auto lab upgrade: every few minutes it asks the lab for
//! its slots, then tops up each slot below its level with ore from the cargo, one slot every 5 s,
//! always aiming at the full 1,000,000 (1000 ores at a time, or all it takes). A slot whose
//! top-ups change nothing three times running is left alone until the next connection.

use crate::api::Profile;
use crate::game::bot::{LabOrder, Orders};
use crate::game::said::Said;
use crate::game::world::{Ms, ORE_NAMES, World, due, mins};

const MAX_VALUE: i64 = 1_000_000;
/// One ore adds this much to a slot.
const VALUE_PER_ORE: i64 = 10;
/// Between two requests to the lab.
const GAP: Ms = 5000;
/// Top-ups that change nothing before the slot is left alone.
const MAX_INEFFECTIVE: u8 = 3;
/// Ores a top-up adds at most, without "Apply max".
const TOP_UP: i64 = 1000;
const SLOTS: [&str; 4] = ["laser", "rockets", "speed", "shield"];

/// A top-up sent: the cargo and the slot's value before, in that ore.
#[derive(Clone, Copy)]
struct Pending {
    ore: i32,
    cargo: i64,
    value: i64,
}

#[derive(Default)]
pub struct AutoLab {
    seen_reports: u32,
    report_seen_at: Ms,
    next_check: Ms,
    checking: bool,
    cursor: usize,
    asked: bool,
    last_sent: Option<Ms>,
    slots: [Slot; 4],
}

/// A lab slot's top-ups.
#[derive(Default)]
struct Slot {
    pending: Option<Pending>,
    ineffective: u8,
    retired: bool,
    /// The lab doesn't report it: topped up at this report count.
    omitted_fed_at: Option<u32>,
    unconfirmed: bool,
    said: Said,
}

impl AutoLab {
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let settings = &profile.behaviours.auto_lab;
        if !settings.enabled {
            return;
        }
        if world.lab_reports != self.seen_reports {
            self.seen_reports = world.lab_reports;
            self.report_seen_at = now;
        }
        if !world.ores_known {
            return;
        }
        let interval = mins(settings.interval_min.max(1));
        if now >= self.next_check {
            (self.checking, self.cursor, self.asked) = (true, 0, false);
            self.next_check = now + interval;
            self.judge(world);
        }
        if !self.checking || !due(self.last_sent, GAP, now) {
            return;
        }
        // A check starts from a fresh report.
        let fresh = world.lab_reports > 0 && now < self.report_seen_at + interval;
        if self.cursor == 0 && !fresh {
            if !self.asked {
                self.asked = true;
                self.last_sent = Some(now);
                orders.lab = Some(LabOrder::Ask);
                tracing::info!("auto lab: asking the lab for its slots");
            }
            return;
        }
        while self.cursor < SLOTS.len() {
            let slot = self.cursor;
            self.cursor += 1;
            if let Some(order) = self.top_up(world, profile, slot) {
                orders.lab = Some(order);
                self.last_sent = Some(now);
                self.checking = self.cursor < SLOTS.len();
                return;
            }
        }
        self.checking = false;
    }

    /// The top-up `slot` takes, if any.
    fn top_up(&mut self, world: &World, profile: &Profile, slot: usize) -> Option<LabOrder> {
        let settings = &profile.behaviours.auto_lab;
        let (ore, target) = settings.slot(slot);
        let Some(ore) = ore.ore_type() else {
            self.say(slot, "no ore configured".into());
            return None;
        };
        if self.slots[slot].retired {
            self.say(slot, "left alone: top-ups changed nothing".into());
            return None;
        }
        let omitted = world.lab[slot].is_none();
        if omitted {
            if let Some(fed) = self.slots[slot].omitted_fed_at
                && world.lab_reports > fed
            {
                self.slots[slot].unconfirmed = true;
            }
            if self.slots[slot].unconfirmed {
                self.say(slot, "left alone: the lab doesn't report it".into());
                return None;
            }
            if self.slots[slot].omitted_fed_at.is_some() {
                self.say(slot, "waiting for the lab".into());
                return None;
            }
        }
        let target = i64::from(target).min(MAX_VALUE);
        let value = value(world, slot, ore);
        if value >= target {
            self.say(slot, format!("at level ({value} of {target})"));
            return None;
        }
        let have = world.ores.get(&ore).copied().unwrap_or(0);
        let spare = have - i64::from(settings.keep_in_cargo);
        let name = ORE_NAMES.get(ore as usize).copied().unwrap_or("ore");
        if spare <= 0 {
            self.say(
                slot,
                format!("no ore ({have} {name}, keeping {})", settings.keep_in_cargo),
            );
            return None;
        }
        let mut units = ((MAX_VALUE - value) / VALUE_PER_ORE).min(spare);
        if !settings.apply_max {
            units = units.min(TOP_UP);
        }
        if units <= 0 {
            return None;
        }
        if omitted {
            self.slots[slot].omitted_fed_at = Some(world.lab_reports);
        }
        self.slots[slot].pending = Some(Pending {
            ore,
            cargo: have,
            value,
        });
        self.slots[slot].said.changed("topping up");
        tracing::info!(
            "auto lab: {}: topping up with {units} {name} ({value} -> {}, level {target})",
            SLOTS[slot],
            value + units * VALUE_PER_ORE
        );
        Some(LabOrder::TopUp { slot, ore, units })
    }

    /// The last round's top-ups: one that neither raised the slot nor took ore counts against
    /// the slot.
    fn judge(&mut self, world: &World) {
        for (slot, name) in SLOTS.iter().enumerate() {
            let Some(before) = self.slots[slot].pending.take() else {
                continue;
            };
            let cargo = world.ores.get(&before.ore).copied().unwrap_or(0);
            let now = value(world, slot, before.ore);
            if now > before.value || cargo < before.cargo {
                self.slots[slot].ineffective = 0;
                continue;
            }
            self.slots[slot].ineffective += 1;
            tracing::warn!(
                "auto lab: {} top-up {}/{MAX_INEFFECTIVE} changed nothing (slot {} -> {now}, cargo {} -> {cargo})",
                name,
                self.slots[slot].ineffective,
                before.value,
                before.cargo
            );
            if self.slots[slot].ineffective >= MAX_INEFFECTIVE {
                self.slots[slot].retired = true;
            }
        }
    }

    /// Logs what `slot` is at, when that changed.
    fn say(&mut self, slot: usize, what: String) {
        let who = format!("auto lab: {}", SLOTS[slot]);
        self.slots[slot].said.say(&who, &what);
    }
}

/// `slot`'s value in `ore`; another ore in it counts as none.
fn value(world: &World, slot: usize, ore: i32) -> i64 {
    world.lab[slot]
        .filter(|&(kind, _)| kind == ore)
        .map_or(0, |(_, value)| value)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::LabOre;

    #[test]
    fn asks_then_tops_up_slots_below_their_level_and_gives_up_on_a_dead_one() {
        let mut profile = Profile::default();
        let lab = &mut profile.behaviours.auto_lab;
        (lab.enabled, lab.lasers, lab.shield) = (true, LabOre::Prometid, LabOre::Seprom);
        let mut world = World {
            ores_known: true,
            ..World::default()
        };
        world.ores.insert(4, 5000);
        world.ores.insert(7, 50);
        let mut auto = AutoLab::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            auto.tick(world, &profile, now, &mut orders);
            orders.lab
        };
        // No report yet: it asks, once.
        assert_eq!(tick(&world, 0), Some(LabOrder::Ask));
        assert_eq!(tick(&world, 6000), None);
        // The report: the laser below its level gets 1000, then the shield its 50, 5 s apart.
        world.lab = [Some((4, 900_000)), None, None, Some((7, 900_000))];
        world.lab_reports = 1;
        let laser = LabOrder::TopUp {
            slot: 0,
            ore: 4,
            units: 1000,
        };
        assert_eq!(tick(&world, 7000), Some(laser));
        assert_eq!(tick(&world, 11_000), None);
        assert_eq!(
            tick(&world, 12_000),
            Some(LabOrder::TopUp {
                slot: 3,
                ore: 7,
                units: 50
            })
        );
        assert_eq!(tick(&world, 17_000), None);
        // The shield took its ore, the laser never changes: after three rounds it's left alone.
        world.ores.insert(7, 0);
        world.lab[3] = Some((7, 900_500));
        for round in 1..=3 {
            let at = round * 400_000;
            assert_eq!(tick(&world, at), Some(LabOrder::Ask));
            world.lab_reports += 1;
            let next = if round < 3 { Some(laser) } else { None };
            assert_eq!(tick(&world, at + 5000), next);
        }
        assert!(auto.slots[0].retired && !auto.slots[3].retired);
    }
}
