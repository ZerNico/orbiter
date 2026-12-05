//! The companies, MMO faction 1, EIC 2, VRU 3: their names and maps.

/// The companies' X-1s, MMO, EIC, VRU.
pub const HOME_MAPS: [u32; 3] = [1, 5, 9];

/// The BL maps, 1-BL, 2-BL, 3-BL: each company's X-9.
pub const BL_MAPS: [u32; 3] = [306, 307, 308];

/// The company's X-`slot`: X-1 to X-8, 9 its BL map. None for a faction not known yet (0 until
/// `ShipInitializationCommand`): the callers wait for it.
pub fn company_map(slot: u32, faction: i32) -> Option<u32> {
    let f = u32::try_from(faction)
        .ok()
        .filter(|f| (1..=3).contains(f))?;
    Some(match slot {
        1..=4 => (f - 1) * 4 + slot,
        5..=8 => 17 + (f - 1) * 4 + slot - 5,
        _ => 305 + f,
    })
}

/// A lower map's company (1 to 3): X-1 to X-8 and its BL map.
pub fn company_of(map: u32) -> Option<i32> {
    match map {
        1..=12 => Some(((map - 1) / 4 + 1) as i32),
        17..=28 => Some(((map - 17) / 4 + 1) as i32),
        306..=308 => Some((map - 305) as i32),
        _ => None,
    }
}

/// A lower map's slot within its company (the `N` of X-`N`), X-1 to X-8.
pub fn slot_of(map: u32) -> Option<u32> {
    match map {
        1..=12 => Some((map - 1) % 4 + 1),
        17..=28 => Some((map - 17) % 4 + 5),
        _ => None,
    }
}

/// The company's X-1, where its hangar is.
pub fn home_map(faction: i32) -> Option<u32> {
    company_map(1, faction)
}

/// The company's BL map.
pub fn bl_map(faction: i32) -> Option<u32> {
    company_map(9, faction)
}

/// Any company's X-1 or X-8.
pub fn is_base(map: u32) -> bool {
    (1..=3).any(|f| [company_map(1, f), company_map(8, f)].contains(&Some(map)))
}

/// One of the BL maps.
pub fn is_bl_map(map: u32) -> bool {
    BL_MAPS.contains(&map)
}

/// The company's short name, MMO, EIC or VRU.
pub fn name(faction: i32) -> Option<&'static str> {
    match faction {
        1 => Some("MMO"),
        2 => Some("EIC"),
        3 => Some("VRU"),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_company_has_its_x1_x3_x7_x8_and_bl_map() {
        let maps = |f| [1, 3, 7, 8, 9].map(|slot| company_map(slot, f).unwrap());
        assert_eq!(maps(1), [1, 3, 19, 20, 306]);
        assert_eq!(maps(2), [5, 7, 23, 24, 307]);
        assert_eq!(maps(3), [9, 11, 27, 28, 308]);
        // Not known yet: no map, not MMO's.
        assert_eq!(company_map(9, 0), None);
        assert_eq!([1, 2, 3].map(|f| bl_map(f).unwrap()), BL_MAPS);
    }

    #[test]
    fn a_lower_map_gives_back_its_company_and_slot() {
        for f in 1..=3 {
            for slot in 1..=8 {
                let map = company_map(slot, f).unwrap();
                assert_eq!((company_of(map), slot_of(map)), (Some(f), Some(slot)));
            }
        }
        assert_eq!((company_of(307), slot_of(307)), (Some(2), None));
        assert_eq!((company_of(91), slot_of(91)), (None, None));
    }
}
