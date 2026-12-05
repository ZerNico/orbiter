//! The hero level each map needs: a table for the faction and neutral maps, and what the server taught when a jump was
//! refused for the level (legacy `0|k|<level>`). Other maps need nothing.

use std::collections::BTreeMap;

/// What a map needs.
#[derive(Clone, Copy)]
enum Need {
    /// A faction's map: one level for that faction, another for the rest.
    Faction { faction: i32, own: u32, enemy: u32 },
    /// A map of no faction.
    Neutral(u32),
}

const TABLE: [(u32, Need); 35] = [
    (
        1,
        Need::Faction {
            faction: 1,
            own: 1,
            enemy: 16,
        },
    ), // 1-1
    (
        2,
        Need::Faction {
            faction: 1,
            own: 1,
            enemy: 13,
        },
    ), // 1-2
    (
        3,
        Need::Faction {
            faction: 1,
            own: 2,
            enemy: 5,
        },
    ), // 1-3
    (
        4,
        Need::Faction {
            faction: 1,
            own: 3,
            enemy: 6,
        },
    ), // 1-4
    (
        5,
        Need::Faction {
            faction: 2,
            own: 1,
            enemy: 16,
        },
    ), // 2-1
    (
        6,
        Need::Faction {
            faction: 2,
            own: 1,
            enemy: 13,
        },
    ), // 2-2
    (
        7,
        Need::Faction {
            faction: 2,
            own: 2,
            enemy: 5,
        },
    ), // 2-3
    (
        8,
        Need::Faction {
            faction: 2,
            own: 3,
            enemy: 6,
        },
    ), // 2-4
    (
        9,
        Need::Faction {
            faction: 3,
            own: 1,
            enemy: 16,
        },
    ), // 3-1
    (
        10,
        Need::Faction {
            faction: 3,
            own: 1,
            enemy: 13,
        },
    ), // 3-2
    (
        11,
        Need::Faction {
            faction: 3,
            own: 2,
            enemy: 5,
        },
    ), // 3-3
    (
        12,
        Need::Faction {
            faction: 3,
            own: 3,
            enemy: 6,
        },
    ), // 3-4
    (13, Need::Neutral(8)), // 4-1
    (14, Need::Neutral(8)), // 4-2
    (15, Need::Neutral(8)), // 4-3
    (16, Need::Neutral(9)), // 4-4
    (
        17,
        Need::Faction {
            faction: 1,
            own: 10,
            enemy: 14,
        },
    ), // 1-5
    (
        18,
        Need::Faction {
            faction: 1,
            own: 11,
            enemy: 15,
        },
    ), // 1-6
    (
        19,
        Need::Faction {
            faction: 1,
            own: 11,
            enemy: 15,
        },
    ), // 1-7
    (
        20,
        Need::Faction {
            faction: 1,
            own: 12,
            enemy: 17,
        },
    ), // 1-8
    (
        21,
        Need::Faction {
            faction: 2,
            own: 10,
            enemy: 14,
        },
    ), // 2-5
    (
        22,
        Need::Faction {
            faction: 2,
            own: 11,
            enemy: 15,
        },
    ), // 2-6
    (
        23,
        Need::Faction {
            faction: 2,
            own: 11,
            enemy: 15,
        },
    ), // 2-7
    (
        24,
        Need::Faction {
            faction: 2,
            own: 12,
            enemy: 17,
        },
    ), // 2-8
    (
        25,
        Need::Faction {
            faction: 3,
            own: 10,
            enemy: 14,
        },
    ), // 3-5
    (
        26,
        Need::Faction {
            faction: 3,
            own: 11,
            enemy: 15,
        },
    ), // 3-6
    (
        27,
        Need::Faction {
            faction: 3,
            own: 11,
            enemy: 15,
        },
    ), // 3-7
    (
        28,
        Need::Faction {
            faction: 3,
            own: 12,
            enemy: 17,
        },
    ), // 3-8
    (29, Need::Neutral(10)), // 4-5
    (91, Need::Neutral(12)), // 5-1
    (92, Need::Neutral(12)), // 5-2
    (93, Need::Neutral(12)), // 5-3
    (
        306,
        Need::Faction {
            faction: 1,
            own: 17,
            enemy: 24,
        },
    ), // 1-BL
    (
        307,
        Need::Faction {
            faction: 2,
            own: 17,
            enemy: 24,
        },
    ), // 2-BL
    (
        308,
        Need::Faction {
            faction: 3,
            own: 17,
            enemy: 24,
        },
    ), // 3-BL
];

/// The level `map` needs from a hero of `faction`; `learned` from refused jumps wins.
pub fn required(map: u32, faction: i32, learned: &BTreeMap<u32, u32>) -> u32 {
    if let Some(&level) = learned.get(&map) {
        return level;
    }
    match TABLE
        .iter()
        .find(|(id, _)| *id == map)
        .map(|&(_, need)| need)
    {
        Some(Need::Neutral(level)) => level,
        // An unknown faction takes the lower of the two.
        Some(Need::Faction {
            faction: of,
            own,
            enemy,
        }) => match faction {
            1..=3 if faction == of => own,
            1..=3 => enemy,
            _ => own.min(enemy),
        },
        None => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_needs_the_tables_level_for_the_company_or_the_one_learned() {
        let none = BTreeMap::new();
        // 1-5: level 10 for MMO, 14 for the others; 4-4: 9 for all; 5-4: no limit.
        assert_eq!(required(17, 1, &none), 10);
        assert_eq!(required(17, 2, &none), 14);
        assert_eq!(required(16, 2, &none), 9);
        assert_eq!(required(94, 2, &none), 0);
        let learned = BTreeMap::from([(16, 11)]);
        assert_eq!(required(16, 2, &learned), 11);
    }
}
