//! Loot ids of the items several features use: the item bar's CPUs, ammo and abilities, and
//! the cargo they count. One name each, as the item bar and the hangar have them.

/// Lasers: x4 (UCB-100), x2 (MCB-50), LCB-10, RSB-75, SAB-50.
pub const X4: &str = "ammunition_laser_ucb-100";
pub const LCB: &str = "ammunition_laser_lcb-10";
pub const RSB: &str = "ammunition_laser_rsb-75";
pub const SAB: &str = "ammunition_laser_sab-50";
/// Special ammo: EMP-01, PLD-8.
pub const EMP: &str = "ammunition_specialammo_emp-01";
pub const PLD8: &str = "ammunition_specialammo_pld-8";
/// CPUs: Insta-shield, the cloak.
pub const ISH: &str = "equipment_extra_cpu_ish-01";
pub const CLOAK: &str = "equipment_extra_cpu_cl04k";
/// Energy Leech, the Tech.
pub const LEECH: &str = "tech_energy-leech";
/// Orcus' assimilate, the ability.
pub const ORCUS: &str = "ability_orcus_assimilate";
/// Galaxy gate energy, the cargo.
pub const GGEU: &str = "resource_collectable_ggeu";
