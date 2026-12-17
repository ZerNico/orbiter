//! The Tasks page: Auto Buy Booster, Auto Buy Items, Username Updater, Skylab Builder and
//! the Clan Credit Sender.

use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// Skylab Builder: every so often the Skylab is looked at; the modules ticked are
/// upgraded, the Base module first and the others up to its level, and with Buy collector
/// robots the collectors are given robots up to their most, never at a uridium price. With
/// Promerium or Seprom ticked, each is sent to the ship (one transport at a time) while the
/// cargo holds less than Keep in cargo: Per send at most, never more than the Skylab has, the
/// cargo has room for or the cargo needs to get there, and nothing under Min send.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct SkylabSettings {
    pub enabled: bool,
    pub check_interval_min: u32,
    pub buy_collector_robots: bool,
    /// The modules to upgrade.
    pub upgrade: Vec<SkylabModule>,
    pub transport_promerium: bool,
    pub transport_seprom: bool,
    /// Send while the cargo holds less than this of an ore.
    pub keep_in_cargo: u32,
    pub per_send: u32,
    pub min_send: u32,
}

impl Default for SkylabSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            check_interval_min: 30,
            buy_collector_robots: false,
            upgrade: Vec::new(),
            transport_promerium: false,
            transport_seprom: false,
            keep_in_cargo: 1000,
            per_send: 1000,
            min_send: 50,
        }
    }
}

/// A Skylab module, in its table's order.
#[derive(Serialize, Deserialize, TS, Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub enum SkylabModule {
    PrometiumCollector,
    EnduriumCollector,
    TerbiumCollector,
    StorageModule,
    SolarModule,
    BaseModule,
    PrometidRefinery,
    DuraniumRefinery,
    PromeriumRefinery,
    XenoModule,
    SepromRefinery,
}

impl SkylabModule {
    pub const ALL: [Self; 11] = [
        Self::PrometiumCollector,
        Self::EnduriumCollector,
        Self::TerbiumCollector,
        Self::StorageModule,
        Self::SolarModule,
        Self::BaseModule,
        Self::PrometidRefinery,
        Self::DuraniumRefinery,
        Self::PromeriumRefinery,
        Self::XenoModule,
        Self::SepromRefinery,
    ];

    /// The module's name on the wire (`moduleType`, `construction`).
    pub fn construction(self) -> &'static str {
        match self {
            Self::PrometiumCollector => "PROMETIUM_COLLECTOR",
            Self::EnduriumCollector => "ENDURIUM_COLLECTOR",
            Self::TerbiumCollector => "TERBIUM_COLLECTOR",
            Self::StorageModule => "STORAGE_MODULE",
            Self::SolarModule => "SOLAR_MODULE",
            Self::BaseModule => "BASE_MODULE",
            Self::PrometidRefinery => "PROMETID_REFINERY",
            Self::DuraniumRefinery => "DURANIUM_REFINERY",
            Self::PromeriumRefinery => "PROMERIUM_REFINERY",
            Self::XenoModule => "XENO_MODULE",
            Self::SepromRefinery => "SEPROM_REFINERY",
        }
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::PrometiumCollector => "Prometium collector",
            Self::EnduriumCollector => "Endurium collector",
            Self::TerbiumCollector => "Terbium collector",
            Self::StorageModule => "Storage module",
            Self::SolarModule => "Solar module",
            Self::BaseModule => "Base module",
            Self::PrometidRefinery => "Prometid refinery",
            Self::DuraniumRefinery => "Duranium refinery",
            Self::PromeriumRefinery => "Promerium refinery",
            Self::XenoModule => "Xenomit module",
            Self::SepromRefinery => "Seprom refinery",
        }
    }

    /// The collectors, which take robots.
    pub fn collector(self) -> bool {
        matches!(
            self,
            Self::PrometiumCollector | Self::EnduriumCollector | Self::TerbiumCollector
        )
    }
}

/// The tasks (the Tasks page), each with its own settings.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct TaskSettings {
    pub auto_buy_booster: AutoBuyBoosterSettings,
    pub auto_buy: AutoBuySettings,
    pub username_updater: UsernameUpdaterSettings,
    pub skylab: SkylabSettings,
    pub clan_credits: ClanCreditsSettings,
}

/// Clan Credit Sender: once a day, at Send time (this machine's clock) or after, each
/// member ticked is paid their max payout out of the clan treasury, with Reason in the tax log.
/// Off by default: it spends clan credits.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ClanCreditsSettings {
    pub enabled: bool,
    /// `H:mm`.
    pub send_time: String,
    pub reason: String,
    /// The members ticked, with their name when ticked.
    pub members: Vec<ClanPayee>,
}

impl Default for ClanCreditsSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            send_time: "00:00".into(),
            reason: "Daily credits".into(),
            members: Vec::new(),
        }
    }
}

#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct ClanPayee {
    pub user_id: i32,
    pub name: String,
}

/// Username Updater: the players kept without a name, and the names queued, looked up on the
/// website. On by default.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct UsernameUpdaterSettings {
    pub enabled: bool,
}

impl Default for UsernameUpdaterSettings {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// Auto Buy Booster: the boosters ticked bought again when running low.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AutoBuyBoosterSettings {
    pub enabled: bool,
    pub check_every_min: u32,
    /// One with less than this many minutes left is bought.
    pub buy_below_min: u32,
    /// Its booster table, in [`BOOSTER_IDS`]' order.
    pub boosters: Vec<BoosterRow>,
}

impl Default for AutoBuyBoosterSettings {
    fn default() -> Self {
        Self {
            enabled: false,
            check_every_min: 5,
            buy_below_min: 30,
            boosters: BOOSTER_IDS
                .iter()
                .map(|&loot| BoosterRow {
                    loot: loot.into(),
                    auto_buy: false,
                })
                .collect(),
        }
    }
}

/// The boosters Auto Buy Booster lists.
pub const BOOSTER_IDS: [&str; 21] = [
    "booster_ep-b01",
    "booster_ep-b02",
    "booster_hon-b01",
    "booster_hon-b02",
    "booster_dmg-b01",
    "booster_dmg-b02",
    "booster_shd-b01",
    "booster_shd-b02",
    "booster_rep-b01",
    "booster_rep-b02",
    "booster_sreg-b01",
    "booster_sreg-b02",
    "booster_res-b01",
    "booster_res-b02",
    "booster_hp-b01",
    "booster_hp-b02",
    "booster_cd-b01",
    "booster_cd-b02",
    "booster_prc-b00",
    "booster_dmg-h01",
    "booster_dmg-pvp01",
];

#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct BoosterRow {
    pub loot: String,
    pub auto_buy: bool,
}

/// Auto Buy Items: an item ticked bought, so many at once, when the account has less
/// than its minimum.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct AutoBuySettings {
    pub enabled: bool,
    pub check_every_min: u32,
    /// "Luminaflux: buy full daily limit": an item with a daily limit bought up to it, whatever
    /// the account has.
    pub buy_full_daily_limit: bool,
    /// "Galaxy Coupon (Fiesta): buy daily limit": the coupon row bought (it is on exactly while
    /// this is).
    pub buy_galaxy_coupons: bool,
    /// Its item table: the saved rows, then any default row they lack.
    #[serde(with = "default_rows")]
    #[ts(as = "Vec<AutoBuyItem>")]
    pub items: Vec<AutoBuyItem>,
}

/// The Galaxy Coupon, which Fiesta's gate costs.
pub const GALAXY_COUPON: &str = "resource_collectable_galaxy-coupon";

/// Auto Buy Items' table as saved, read back with each default row whose item it lacks (one
/// added since) at the end.
mod default_rows {
    use super::AutoBuyItem;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(rows: &[AutoBuyItem], s: S) -> Result<S::Ok, S::Error> {
        rows.serialize(s)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<AutoBuyItem>, D::Error> {
        let mut rows = Vec::<AutoBuyItem>::deserialize(d)?;
        for row in AutoBuyItem::defaults() {
            if !rows.iter().any(|r| r.loot == row.loot) {
                rows.push(row);
            }
        }
        Ok(rows)
    }
}

impl Default for AutoBuySettings {
    fn default() -> Self {
        Self {
            enabled: false,
            check_every_min: 5,
            buy_full_daily_limit: true,
            buy_galaxy_coupons: false,
            items: AutoBuyItem::defaults(),
        }
    }
}

/// An Auto Buy Items row: the item (its loot id), as the table names it; ticked; bought when
/// the account has less than `min_stock`, `buy_amount` at once.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase")]
#[ts(export)]
pub struct AutoBuyItem {
    pub loot: String,
    pub name: String,
    pub enabled: bool,
    #[ts(type = "number")]
    pub min_stock: i64,
    pub buy_amount: i32,
}

impl AutoBuyItem {
    /// The rows, all off: the item bar's items named by their category's letter and short name
    /// (`L: LCB_10`), then the rest by loot id.
    pub fn defaults() -> Vec<Self> {
        const BAR: [(&str, &str, i64, i32); 30] = [
            ("L: LCB_10", "ammunition_laser_lcb-10", 5000, 10000),
            ("L: MCB_25", "ammunition_laser_mcb-25", 2000, 5000),
            ("L: MCB_50", "ammunition_laser_mcb-50", 1000, 5000),
            ("L: SAB_50", "ammunition_laser_sab-50", 500, 2000),
            ("L: RSB_75", "ammunition_laser_rsb-75", 200, 500),
            ("L: CBO_100", "ammunition_laser_cbo-100", 200, 500),
            ("L: JOB_100", "ammunition_laser_job-100", 500, 2000),
            ("L: RB_214", "ammunition_laser_rb-214", 200, 500),
            ("L: PIB_100", "ammunition_laser_pib-100", 100, 200),
            ("R: R_310", "ammunition_rocket_r-310", 500, 1000),
            ("R: PLT_2026", "ammunition_rocket_plt-2026", 200, 500),
            ("R: PLT_2021", "ammunition_rocket_plt-2021", 100, 500),
            ("R: PLT_3030", "ammunition_rocket_plt-3030", 100, 200),
            ("R: DCR_250", "ammunition_specialammo_dcr-250", 50, 100),
            ("R: PLD_8", "ammunition_specialammo_pld-8", 50, 100),
            ("R: K_300M", "ammunition_specialammo_k-300m", 50, 100),
            ("R: WIZ_X", "ammunition_specialammo_wiz-x", 50, 100),
            ("S: EMP_01", "ammunition_specialammo_emp-01", 20, 50),
            ("R: CBR", "ammunition_rocketlauncher_cbr", 200, 500),
            ("R: UBR_100", "ammunition_rocketlauncher_ubr-100", 100, 200),
            ("R: SAR_01", "ammunition_rocketlauncher_sar-01", 200, 500),
            ("R: SAR_02", "ammunition_rocketlauncher_sar-02", 100, 200),
            ("R: ECO_10", "ammunition_rocketlauncher_eco-10", 200, 500),
            (
                "R: HSTRM_01",
                "ammunition_rocketlauncher_hstrm-01",
                100,
                200,
            ),
            ("M: IM_01", "ammunition_mine_im-01", 50, 100),
            ("M: SLM_01", "ammunition_mine_slm-01", 20, 50),
            ("M: SABM_01", "ammunition_mine_sabm-01", 20, 50),
            ("M: EMPM_01", "ammunition_mine_empm-01", 20, 50),
            ("M: ACM_01", "ammunition_mine_acm-01", 20, 50),
            ("M: DDM_01", "ammunition_mine_ddm-01", 20, 50),
        ];
        let mut rows: Vec<Self> = Vec::new();
        let mut row = |name: &str, loot: &str, min_stock: i64, buy_amount: i32| {
            rows.push(Self {
                loot: loot.into(),
                name: name.into(),
                enabled: false,
                min_stock,
                buy_amount,
            });
        };
        for (name, loot, min, buy) in BAR {
            row(name, loot, min, buy);
        }
        for kind in ["ths", "cos", "els", "aus"] {
            // The shop sells aurum slugs from C02 down.
            let grades: &[&str] = if kind == "aus" {
                &["c02", "d01"]
            } else {
                &["b03", "c02", "d01"]
            };
            for grade in grades {
                let loot = format!("ammunition_slug_{kind}-{grade}");
                let name = format!("A: {}-{}", kind.to_uppercase(), grade.to_uppercase());
                row(&name, &loot, 200, 500);
            }
        }
        row("A: GSP-30", "ammunition_spool_gsp-30", 500, 1000);
        row("A: GSP-75", "ammunition_spool_gsp-75", 200, 500);
        row("A: GSP-150", "ammunition_spool_gsp-150", 100, 200);
        row("P: Pet Fuel", "resource_pet-fuel", 500, 1000);
        row("E: Xenomit", "resource_fuel_xenomit", 50, 100);
        row(
            "R: Luminaflux Alloy",
            "resource_collectable_luminaflux-alloy",
            1_000_000,
            200,
        );
        for (quality, loot) in [
            ("Common", "resource_echo-key-green"),
            ("Rare", "resource_echo-key-blue"),
            ("Epic", "resource_echo-key-purple"),
        ] {
            row(&format!("R: Echo Key ({quality})"), loot, 1_000_000, 1);
        }
        // The day's coupons: below its stock always, bought while the daily limit lasts.
        row("R: Galaxy Coupon (Fiesta)", GALAXY_COUPON, 1_000_000, 5);
        // The CPU row comes last, after the rows by loot id. The CL04K is
        // `equipment_extra_cpu_cl04k`; the shop sells it as `-xs`.
        row("C: CL04K", "equipment_extra_cpu_cl04k-xs", 5, 10);
        rows
    }
}
