//! Dispatch: retrievers hired into the free
//! slots by priority, as many of each as set and affordable; finished ones collected; running
//! ones completed at once with quick coupons where set. The running list comes at login, and is
//! asked again every 30 minutes and after each hire or quick-complete.

use std::collections::BTreeMap;

use orbiter_protocol::{
    DispatchLootMessageCommandMessageType as Loot, DispatchMessageCommandMessageType as Msg,
};

use crate::api::{DispatchEntry, Profile};
use crate::game::bot::Orders;
use crate::game::said::Said;
use crate::game::world::{Ms, Retriever, World, due};

/// Between two actions.
const GAP: Ms = 500;
/// The running list asked again when this old.
const LIST_STALE: Ms = 1_800_000;
/// Unanswered, the list is asked again after 2 s, then twice as long each time, up to a minute.
const RETRY_FIRST: Ms = 2000;
const RETRY_MAX: Ms = 60_000;
/// Between two quick-completes, and before one is tried again on the same slot (with a newer
/// list); at most so many tries per slot.
const INSTANT_GAP: Ms = 2000;
const INSTANT_RETRY: Ms = 10_000;
const INSTANT_TRIES: u8 = 3;
/// Quick-completes paused this long after the server said there was nothing to pay with.
const QUICK_PAUSE: Ms = 60_000;
/// A collect isn't sent again for its slot for this long.
const COLLECT_GUARD: Ms = 8000;
/// A hire counts as running this long before the list shows it.
const HIRE_PENDING: Ms = 5000;

const QUICK_COUPON: &str = "resource_collectable_quickcoupon";
const PERMIT: &str = "resource_collectable_permit";
const PERMIT_PLUS: &str = "resource_collectable_permit-plus";

/// A retriever the dispatch offers: the server's id, its icon id (the settings' key), name,
/// tier, and what sending it costs.
pub struct Def {
    pub id: i16,
    pub icon: &'static str,
    pub name: &'static str,
    pub tier: i32,
    pub costs: &'static [(&'static str, i64)],
}

/// What each tier of the A, B and R retrievers costs.
const TIER_COSTS: [&[(&str, i64)]; 6] = [
    &[("currency_credits", 200_000)],
    &[("currency_uridium", 2000)],
    &[("currency_uridium", 2000), (PERMIT, 1)],
    &[("currency_uridium", 5000), (PERMIT, 1)],
    &[("currency_uridium", 10_000), (PERMIT, 1)],
    &[("currency_uridium", 10_000), (PERMIT_PLUS, 1)],
];

/// One kind's six tiers: ids from `$first`, icons `dispatch_retriever_<letter>01`…, names
/// `<UPPER>-01`….
macro_rules! tiers {
    ($first:literal, $letter:literal, $upper:literal) => {
        [
            tiers!(@ $first, $letter, $upper, 1, "01"),
            tiers!(@ $first + 1, $letter, $upper, 2, "02"),
            tiers!(@ $first + 2, $letter, $upper, 3, "03"),
            tiers!(@ $first + 3, $letter, $upper, 4, "04"),
            tiers!(@ $first + 4, $letter, $upper, 5, "05"),
            tiers!(@ $first + 5, $letter, $upper, 6, "06"),
        ]
    };
    (@ $id:expr, $letter:literal, $upper:literal, $tier:literal, $n:literal) => {
        Def {
            id: $id,
            icon: concat!("dispatch_retriever_", $letter, $n),
            name: concat!($upper, "-", $n),
            tier: $tier,
            costs: TIER_COSTS[$tier - 1],
        }
    };
}

const AMMO: [Def; 6] = tiers!(1, "a", "A");
const BASIC: [Def; 6] = tiers!(7, "b", "B");
const RESOURCE: [Def; 6] = tiers!(13, "r", "R");
const HITAC: [Def; 3] = [
    Def {
        id: 19,
        icon: "dispatch_retriever_h03",
        name: "H-03",
        tier: 3,
        costs: &[("currency_uridium", 5000), (PERMIT, 1)],
    },
    Def {
        id: 20,
        icon: "dispatch_retriever_h04",
        name: "H-04",
        tier: 4,
        costs: &[("currency_uridium", 10_000), (PERMIT, 1)],
    },
    Def {
        id: 21,
        icon: "dispatch_retriever_h05",
        name: "H-05",
        tier: 5,
        costs: &[("currency_uridium", 15_000), (PERMIT, 1)],
    },
];

/// Every retriever, in the catalogue's order.
pub fn catalogue() -> impl Iterator<Item = &'static Def> {
    AMMO.iter().chain(&BASIC).chain(&RESOURCE).chain(&HITAC)
}

/// An entry's settings, or the defaults (not hired, the tier as priority).
fn entry(profile: &Profile, def: &Def) -> DispatchEntry {
    (profile.behaviours.dispatch.retrievers.get(def.icon))
        .cloned()
        .unwrap_or(DispatchEntry {
            priority: def.tier,
            ..DispatchEntry::default()
        })
}

#[derive(Debug, PartialEq, Clone, Copy)]
pub enum DispatchOrder {
    List,
    Hire(i16),
    Collect(i16),
    /// Complete the retriever in this slot now, with a quick coupon (then ask for the list).
    Instant(i16),
}

/// Asked again sooner or later the longer the answer takes.
#[derive(Default)]
struct Pacer {
    retry: Ms,
    sent_at: Ms,
}

impl Pacer {
    fn due(&self, now: Ms) -> bool {
        self.retry == 0 || now >= self.sent_at + self.retry
    }

    fn sent(&mut self, now: Ms) {
        self.retry = if self.retry == 0 {
            RETRY_FIRST
        } else {
            (self.retry * 2).min(RETRY_MAX)
        };
        self.sent_at = now;
    }
}

#[derive(Default)]
pub struct Dispatch {
    ready: bool,
    list_ask: Pacer,
    seen_lists: u32,
    seen_message: u32,
    seen_loot: Option<u32>,
    next_action: Ms,
    quick_paused_until: Ms,
    /// Quick-completes by slot: when, at which list, how many times.
    instant: BTreeMap<i16, (Ms, u32, u8)>,
    last_instant: Option<Ms>,
    collects: BTreeMap<i16, Ms>,
    /// Hires the server confirmed, by retriever, until the next list; one sent, not yet.
    hired: BTreeMap<i16, u32>,
    hiring: Option<(i16, Ms)>,
    said: Said,
}

impl Dispatch {
    pub fn tick(&mut self, world: &World, profile: &Profile, now: Ms, orders: &mut Orders) {
        let settings = &profile.behaviours.dispatch;
        if !settings.enabled {
            return;
        }
        if world.dispatch.lists != self.seen_lists {
            self.seen_lists = world.dispatch.lists;
            self.collects.clear();
            self.hired.clear();
            if self.ready {
                self.list_ask.retry = 0;
            }
        }
        if let Some((seq, kind)) = world.dispatch.message
            && seq != self.seen_message
        {
            self.seen_message = seq;
            self.message(kind, now, orders);
            self.say(profile, format!("{kind:?}"));
        }
        if let Some((seq, kind)) = world.dispatch.loot {
            if self.seen_loot.is_some_and(|seen| seen != seq) && kind == Loot::NO_RESOURCE {
                self.quick_paused_until = now + QUICK_PAUSE;
                self.say(
                    profile,
                    "quick-collect refused (no resource): paused 60 s".into(),
                );
            }
            self.seen_loot = Some(seq);
        }
        if now < self.next_action {
            return;
        }
        self.next_action = now + GAP;
        let list_at = world.dispatch.list_at;
        let slots = world.dispatch.slots.filter(|&(_, total)| total > 0);
        let (Some(list_at), Some((free, total))) = (list_at, slots) else {
            if self.list_ask.due(now) {
                self.ask_list(now, orders);
            }
            self.say(
                profile,
                "waiting for the retriever list and slot count".into(),
            );
            return;
        };
        if !self.ready {
            self.ready = true;
            self.list_ask.retry = 0;
        }
        if now > list_at + LIST_STALE && now > self.list_ask.sent_at + LIST_STALE {
            self.ask_list(now, orders);
            return;
        }
        let left = |r: &Retriever| r.left_s * 1000 + 1000 - now.saturating_sub(list_at) as i64;
        // A finished one collected, one at a time.
        if let Some(r) = (world.dispatch.running.iter())
            .find(|r| left(r) <= 0 && due(self.collects.get(&r.slot).copied(), COLLECT_GUARD, now))
        {
            self.collects.insert(r.slot, now);
            orders.dispatch.push(DispatchOrder::Collect(r.slot));
            self.say(profile, "collected a retriever".into());
            return;
        }
        if settings.use_quick_coupons
            && now >= self.quick_paused_until
            && self.instant(world, profile, now, orders, &left)
        {
            return;
        }
        if free > 0 {
            self.hire(world, profile, i32::from(total), now, orders);
        }
    }

    /// The server's news about a request: a hire confirmed (the list asked again), or refused;
    /// an error holds actions off a while.
    fn message(&mut self, kind: Msg, now: Ms, orders: &mut Orders) {
        match kind {
            Msg::DISPATCH_SUCCESS_SEND_RETRIEVER => {
                if let Some((id, _)) = self.hiring.take() {
                    *self.hired.entry(id).or_default() += 1;
                }
                orders.dispatch.push(DispatchOrder::List);
            }
            Msg::DISPATCH_ERROR_NO_SLOT
            | Msg::DISPATCH_ERROR_NO_RESOURCE
            | Msg::DISPATCH_ERROR_SEND_RETRIEVER => self.hiring = None,
            _ => {}
        }
        let backoff = match kind {
            Msg::DISPATCH_SUCCESS_SEND_RETRIEVER
            | Msg::DISPATCH_SUCCESS_SEND_GATE
            | Msg::DISPATCH_SUCCESS_ADD_SLOT => return,
            Msg::DISPATCH_ERROR_NOT_READY | Msg::DISPATCH_ERROR_COLLECT => 5000,
            Msg::DISPATCH_ERROR_NO_SLOT => 10_000,
            Msg::DISPATCH_ERROR_NO_RESOURCE => 60_000,
            _ => 30_000,
        };
        self.next_action = self.next_action.max(now + backoff);
        if kind == Msg::DISPATCH_ERROR_COLLECT {
            self.collects.clear();
            self.ask_list(now, orders);
        }
    }

    fn ask_list(&mut self, now: Ms, orders: &mut Orders) {
        orders.dispatch.push(DispatchOrder::List);
        self.list_ask.sent(now);
    }

    /// A running retriever set to quick completed with a coupon, if any.
    fn instant(
        &mut self,
        world: &World,
        profile: &Profile,
        now: Ms,
        orders: &mut Orders,
        left: &dyn Fn(&Retriever) -> i64,
    ) -> bool {
        if world.amount(QUICK_COUPON) <= 0 || !due(self.last_instant, INSTANT_GAP, now) {
            return false;
        }
        for r in &world.dispatch.running {
            let Some(def) = catalogue().find(|d| d.id == r.id) else {
                continue;
            };
            if left(r) <= 0 || !entry(profile, def).quick {
                continue;
            }
            let (at, list, tries) = self.instant.get(&r.slot).copied().unwrap_or((0, 0, 0));
            if tries >= INSTANT_TRIES
                || tries > 0 && (self.seen_lists <= list || now < at + INSTANT_RETRY)
            {
                continue;
            }
            orders.dispatch.push(DispatchOrder::Instant(r.slot));
            self.instant
                .insert(r.slot, (now, self.seen_lists, tries + 1));
            self.last_instant = Some(now);
            self.list_ask.sent(now);
            self.say(profile, format!("quick-collecting {}", def.name));
            return true;
        }
        false
    }

    /// One hire: the retrievers set to hire share all the slots out by priority, each as many
    /// as set; the first short of its count, and affordable, is sent.
    fn hire(&mut self, world: &World, profile: &Profile, slots: i32, now: Ms, orders: &mut Orders) {
        let mut wanted: Vec<(&Def, DispatchEntry)> = catalogue()
            .map(|d| (d, entry(profile, d)))
            .filter(|(_, e)| e.hire && e.amount > 0)
            .collect();
        wanted.sort_by_key(|(d, e)| (e.priority, d.icon));
        let mut budget = slots;
        for (def, e) in wanted {
            let running = (world.dispatch.running.iter())
                .filter(|r| r.id == def.id)
                .count();
            let hired = self.hired.get(&def.id).copied().unwrap_or(0);
            let pending =
                (self.hiring).is_some_and(|(id, at)| id == def.id && now < at + HIRE_PENDING);
            let have = i32::try_from(running).unwrap_or(0)
                + i32::try_from(hired).unwrap_or(0)
                + i32::from(pending);
            let mut want = i32::try_from(e.amount).unwrap_or(0).min(budget);
            let short = if have < want {
                shortfall(world, def)
            } else {
                None
            };
            if short.is_some() {
                want = have;
            }
            budget = (budget - want).max(0);
            if let Some(short) = short {
                self.say(profile, format!("{}: {short}", def.name));
                continue;
            }
            if have < want {
                orders.dispatch.push(DispatchOrder::Hire(def.id));
                self.hiring = Some((def.id, now));
                self.say(profile, format!("hiring {}", def.name));
                return;
            }
        }
    }

    /// Logs what it does, when that changed and Log status is on.
    fn say(&mut self, profile: &Profile, status: String) {
        (self.said).say_if(profile.behaviours.dispatch.log_status, "dispatch", &status);
    }
}

/// What sending `def` lacks, if anything.
fn shortfall(world: &World, def: &Def) -> Option<&'static str> {
    def.costs.iter().find_map(|&(item, amount)| {
        let (have, lack) = match item {
            "currency_credits" => (world.credits(), "not enough credits"),
            "currency_uridium" => (world.uridium(), "not enough uridium"),
            PERMIT => (world.amount(PERMIT), "not enough permits"),
            PERMIT_PLUS => (world.amount(PERMIT_PLUS), "not enough permit-plus"),
            _ => return None,
        };
        (have < amount).then_some(lack)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiter_protocol::{
        DispatchGetRetrieverListCommand, DispatchMessageCommand, DispatchModule,
        DispatchSlotInfoCommand, Message, ShipInitializationCommand,
    };

    #[test]
    fn the_catalogue_has_the_21_retrievers() {
        let all: Vec<_> = catalogue().collect();
        assert_eq!(all.len(), 21);
        assert_eq!(
            (all[8].id, all[8].icon, all[8].name),
            (9, "dispatch_retriever_b03", "B-03")
        );
        assert_eq!(
            all[5].costs,
            &[("currency_uridium", 10_000), (PERMIT_PLUS, 1)]
        );
    }

    #[test]
    fn waits_for_the_list_then_hires_by_priority_and_collects() {
        let mut world = World::default();
        let apply = |world: &mut World, m: Message, now| world.apply(&m, now);
        apply(
            &mut world,
            Message::ShipInitializationCommand(ShipInitializationCommand {
                userId: 1,
                credits: 1_000_000,
                uridium: 3000,
                ..Default::default()
            }),
            0,
        );
        let mut profile = Profile::default();
        let d = &mut profile.behaviours.dispatch;
        d.enabled = true;
        for (icon, amount, priority) in [
            ("dispatch_retriever_a02", 1, 0),
            ("dispatch_retriever_b01", 2, 1),
        ] {
            let entry = DispatchEntry {
                hire: true,
                quick: false,
                amount,
                priority,
            };
            d.retrievers.insert(icon.into(), entry);
        }
        let mut dispatch = Dispatch::default();
        let mut tick = |world: &World, now| {
            let mut orders = Orders::default();
            dispatch.tick(world, &profile, now, &mut orders);
            orders.dispatch
        };
        // No list yet: asked, again after 2 s.
        assert_eq!(tick(&world, 0), vec![DispatchOrder::List]);
        assert_eq!(tick(&world, 1000), vec![]);
        assert_eq!(tick(&world, 2000), vec![DispatchOrder::List]);
        // Three slots, one free; B-01 in slot 1, one finishing in slot 2.
        let slots = |free| {
            Message::DispatchSlotInfoCommand(DispatchSlotInfoCommand {
                availableSlotCount: free,
                currentMaxSlotCount: 3,
            })
        };
        let list = |running: Vec<(i16, i16, i64)>| {
            Message::DispatchGetRetrieverListCommand(DispatchGetRetrieverListCommand {
                retrieverList: (running.into_iter())
                    .map(|(id, slot, duration)| {
                        Some(Box::new(DispatchModule {
                            id,
                            slotId: slot,
                            duration,
                        }))
                    })
                    .collect(),
                ..Default::default()
            })
        };
        apply(&mut world, slots(1), 2500);
        apply(&mut world, list(vec![(7, 1, 3600), (7, 2, 0)]), 2500);
        // The A-02 first (priority 0); then the finished one collected.
        assert_eq!(tick(&world, 3000), vec![DispatchOrder::Hire(2)]);
        assert_eq!(tick(&world, 4000), vec![DispatchOrder::Collect(2)]);
        // The hire confirmed: the list asked again; B-01 has its 2 meanwhile.
        apply(
            &mut world,
            Message::DispatchMessageCommand(DispatchMessageCommand {
                messageType: Msg::DISPATCH_SUCCESS_SEND_RETRIEVER,
            }),
            4200,
        );
        assert_eq!(tick(&world, 5000), vec![DispatchOrder::List]);
        // The new list: one B-01 short, and a slot free.
        apply(&mut world, slots(1), 5200);
        apply(&mut world, list(vec![(7, 1, 3600), (2, 3, 21_600)]), 5200);
        assert_eq!(tick(&world, 6000), vec![DispatchOrder::Hire(7)]);
    }
}
