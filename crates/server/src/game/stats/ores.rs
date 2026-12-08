//! Ore through the cargo, by where it came from or went: each change of the cargo's ore count is
//! put down to the message that explains it, or to the usual cause when none does.
//!
//! - Received: ore given, `0|LM|ST|LOT|resource_ore_<name>|<n>` (a Skylab transport landing).
//! - Collected: any other rise (the ship's and the P.E.T.'s pickups, which no message marks).
//! - Lab: a drop after a `LabUpdateItemRequest` sent for that ore (Auto Lab, the lab window).
//! - Sold: a drop after a `TradeSellOreRequest` sent for it (the Ore Seller, Palladium's trip).
//! - Other: any other drop.
//!
//! The cargo's count and its explanation can come in either order: a marker waits
//! [`MATCH_WINDOW`] for its change, and a rise counted as collected is taken back by a reward
//! line that follows it as closely. A connection's first count is where it starts (a hangar
//! switch is a new connection, so the ship's own cargo isn't counted as a flow).

use std::collections::BTreeMap;

use orbiter_protocol::{Message, OreCountModule};
use serde::{Deserialize, Serialize};

use crate::api::{StatCount, StatOres};
use crate::game::world::{ORE_NAMES, Unix};

/// A marker and the cargo's change it explains match when this close together (unix ms).
const MATCH_WINDOW: Unix = 10_000;

/// Where ore came from or went.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum Flow {
    Collected,
    Received,
    Lab,
    Sold,
    Other,
}

#[derive(Default, Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct OreFlows {
    /// How much of each ore (by name) went each way this session.
    totals: BTreeMap<Flow, BTreeMap<String, i64>>,
    /// Markers not matched to the cargo yet, by flow and ore id: how much, and when. A
    /// `Collected` one is a rise counted as collected that a late reward line takes back. Not
    /// saved: a restart starts a new connection.
    #[serde(skip)]
    open: BTreeMap<(Flow, i32), (i64, Unix)>,
}

impl OreFlows {
    /// The cargo's count of ore `id` went from `before` to `after`.
    pub fn cargo(&mut self, id: i32, before: i64, after: i64, at: Unix) {
        let change = after - before;
        if change > 0 {
            let received = self.take(Flow::Received, id, change, at);
            self.count(Flow::Collected, id, change - received);
            self.open(Flow::Collected, id, change - received, at);
        } else if change < 0 {
            let mut left = -change;
            for flow in [Flow::Lab, Flow::Sold] {
                let taken = self.take(flow, id, left, at);
                self.count(flow, id, taken);
                left -= taken;
            }
            self.count(Flow::Other, id, left);
        }
    }

    /// The game's reward line, if it gives ore (`LOT`, `resource_ore_promerium`, 670): received,
    /// whether the cargo's rise came already (then not collected) or comes next.
    pub fn reward(&mut self, kind: &str, loot: &str, amount: i64, at: Unix) -> bool {
        let Some(id) = (kind == "LOT")
            .then(|| loot.strip_prefix("resource_ore_"))
            .flatten()
            .and_then(ore_id)
        else {
            return false;
        };
        self.count(Flow::Received, id, amount);
        let collected = self.take(Flow::Collected, id, amount, at);
        self.count(Flow::Collected, id, -collected);
        self.open(Flow::Received, id, amount - collected, at);
        true
    }

    /// A message sent to the game: ore asked into the lab, or sold.
    pub fn sent(&mut self, message: &Message, at: Unix) {
        let (flow, ore) = match message {
            Message::LabUpdateItemRequest(r) => (Flow::Lab, &r.updateWith),
            Message::TradeSellOreRequest(r) => (Flow::Sold, &r.toSell),
            _ => return,
        };
        if let Some(OreCountModule { oreType, count }) = ore.as_deref() {
            let id = oreType.as_ref().map_or(0, |t| t.typeValue as i32);
            self.open(flow, id, *count, at);
        }
    }

    pub fn view(&self) -> StatOres {
        let rows = |flow: Flow| -> Vec<StatCount> {
            let mut rows: Vec<StatCount> = (self.totals.get(&flow).into_iter().flatten())
                .filter(|(_, count)| **count > 0)
                .map(|(name, &count)| StatCount {
                    name: name.clone(),
                    count,
                })
                .collect();
            rows.sort_by(|a, b| b.count.cmp(&a.count).then_with(|| a.name.cmp(&b.name)));
            rows
        };
        StatOres {
            collected: rows(Flow::Collected),
            received: rows(Flow::Received),
            lab: rows(Flow::Lab),
            sold: rows(Flow::Sold),
            other: rows(Flow::Other),
        }
    }

    fn count(&mut self, flow: Flow, id: i32, amount: i64) {
        if amount != 0 {
            *(self.totals.entry(flow).or_default())
                .entry(ore_name(id))
                .or_default() += amount;
        }
    }

    /// A marker of `amount`, added to a recent one of the same flow and ore.
    fn open(&mut self, flow: Flow, id: i32, amount: i64, at: Unix) {
        if amount <= 0 {
            return;
        }
        let entry = self.open.entry((flow, id)).or_insert((0, at));
        if at - entry.1 > MATCH_WINDOW {
            entry.0 = 0;
        }
        *entry = (entry.0 + amount, at);
    }

    /// Up to `amount` of a recent marker: how much it explains.
    fn take(&mut self, flow: Flow, id: i32, amount: i64, at: Unix) -> i64 {
        let Some((have, since)) = self.open.remove(&(flow, id)) else {
            return 0;
        };
        if at - since > MATCH_WINDOW {
            return 0;
        }
        let taken = have.min(amount);
        if have > taken {
            self.open.insert((flow, id), (have - taken, since));
        }
        taken
    }
}

/// An ore's name by its `OreType`.
fn ore_name(id: i32) -> String {
    (usize::try_from(id).ok().and_then(|i| ORE_NAMES.get(i)))
        .map_or_else(|| format!("Ore-{id}"), |n| (*n).to_owned())
}

/// The `OreType` of an ore's loot name (`promerium`).
fn ore_id(name: &str) -> Option<i32> {
    (ORE_NAMES.iter())
        .position(|n| n.eq_ignore_ascii_case(name))
        .and_then(|i| i32::try_from(i).ok())
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiter_protocol::*;

    const PROMETIUM: i32 = 0;
    const PROMERIUM: i32 = 6;

    fn ore(id: i32, count: i64) -> Option<Box<OreCountModule>> {
        Some(Box::new(OreCountModule {
            oreType: Some(Box::new(OreTypeModule {
                typeValue: OreType::from_i16(id as i16).unwrap(),
            })),
            count,
        }))
    }

    fn lab(id: i32, count: i64) -> Message {
        Message::LabUpdateItemRequest(LabUpdateItemRequest {
            itemToUpdate: Some(Box::new(LabItemModule {
                itemValue: LabItem::DRIVING,
            })),
            updateWith: ore(id, count),
        })
    }

    fn sell(id: i32, count: i64) -> Message {
        Message::TradeSellOreRequest(TradeSellOreRequest {
            toSell: ore(id, count),
        })
    }

    fn rows(flows: &OreFlows) -> [Vec<(String, i64)>; 5] {
        let view = flows.view();
        [
            view.collected,
            view.received,
            view.lab,
            view.sold,
            view.other,
        ]
        .map(|rows| rows.into_iter().map(|r| (r.name, r.count)).collect())
    }

    fn one(name: &str, n: i64) -> Vec<(String, i64)> {
        vec![(name.to_owned(), n)]
    }

    #[test]
    fn a_transport_landing_is_received_in_either_order_and_a_pickup_still_collected() {
        for line_first in [true, false] {
            let mut flows = OreFlows::default();
            if line_first {
                assert!(flows.reward("LOT", "resource_ore_promerium", 670, 1000));
                flows.cargo(PROMERIUM, 10, 680, 1100);
            } else {
                flows.cargo(PROMERIUM, 10, 680, 1000);
                assert!(flows.reward("LOT", "resource_ore_promerium", 670, 1100));
            }
            // The ship's pickup, a while on.
            flows.cargo(PROMERIUM, 680, 683, 60_000);
            let [collected, received, lab, sold, other] = rows(&flows);
            assert_eq!(collected, one("Promerium", 3), "line first: {line_first}");
            assert_eq!(received, one("Promerium", 670));
            assert!(lab.is_empty() && sold.is_empty() && other.is_empty());
        }
    }

    #[test]
    fn ore_given_that_never_lands_is_received_and_leaves_pickups_alone() {
        let mut flows = OreFlows::default();
        flows.reward("LOT", "resource_ore_seprom", 100, 0);
        flows.cargo(7, 0, 5, 60_000);
        let [collected, received, ..] = rows(&flows);
        assert_eq!(collected, one("Seprom", 5));
        assert_eq!(received, one("Seprom", 100));
        // Not ore: the stats take it as loot.
        assert!(!flows.reward("LOT", "drone_flax", 1, 0));
        assert!(!flows.reward("BAT", "resource_ore_seprom", 1, 0));
    }

    #[test]
    fn the_lab_and_a_sale_are_told_apart_and_an_unexplained_drop_is_other() {
        let mut flows = OreFlows::default();
        flows.sent(&lab(PROMERIUM, 670), 1000);
        flows.cargo(PROMERIUM, 700, 30, 1200);
        flows.sent(&sell(PROMERIUM, 30), 2000);
        flows.sent(&sell(PROMETIUM, 100), 2000);
        flows.cargo(PROMERIUM, 30, 0, 2300);
        flows.cargo(PROMETIUM, 100, 0, 2300);
        // A top-up the game never took, then a drop long after.
        flows.sent(&lab(PROMERIUM, 500), 3000);
        flows.cargo(PROMERIUM, 50, 0, 100_000);
        let [collected, received, lab, sold, other] = rows(&flows);
        assert!(collected.is_empty() && received.is_empty());
        assert_eq!(lab, one("Promerium", 670));
        assert_eq!(
            sold,
            [("Prometium".to_owned(), 100), ("Promerium".to_owned(), 30)]
        );
        assert_eq!(other, one("Promerium", 50));
    }
}
