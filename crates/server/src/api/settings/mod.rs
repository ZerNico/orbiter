//! The bot profile, by settings page.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use ts_rs::TS;

use crate::api::SchedulerSettings;

mod bases;
mod behaviours;
mod blacklight;
mod condition;
mod ebg_hagel;
mod gates;
mod general;
mod misc;
mod modules;
mod npc_killer;
mod pvp;
mod tasks;

pub use bases::*;
pub use behaviours::*;
pub use blacklight::*;
pub use condition::*;
pub use ebg_hagel::*;
pub use gates::*;
pub use general::*;
pub use misc::*;
pub use modules::*;
pub use npc_killer::*;
pub use pvp::*;
pub use tasks::*;

/// A bot configuration, which accounts share by name. Every setting has a default, so a part
/// the UI leaves out is the default.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct Profile {
    /// The map the bot works on; it travels there first. `null`: wherever it is.
    pub working_map: Option<u32>,
    /// The bot's main job.
    pub module: ModuleKind,
    /// The ship config and drone formation for each activity.
    pub configs: ConfigSettings,
    pub galaxy_gate: GalaxyGateSettings,
    pub follow: FollowSettings,
    /// The PvP and Trainwreck modules' shared PvP settings.
    pub pvp: PvpSettings,
    pub trainwreck: TrainwreckSettings,
    pub palladium: PalladiumSettings,
    pub quest: QuestSettings,
    pub train_builder: TrainBuilderSettings,
    pub daily_quests: DailyQuestsSettings,
    pub hitac: HitacSettings,
    /// The Behemoth, Invoke and Strokelight modules', which they share.
    pub blacklight: BlSettings,
    pub spaceball: SpaceballSettings,
    pub unknown_map: UnknownMapSettings,
    pub cubikon: CubikonSettings,
    pub vortex_of_terror: VortexOfTerrorSettings,
    pub voyagers_ascent: VoyagersAscentSettings,
    pub trinity_trials: TrinityTrialsSettings,
    pub gauntlet_of_plutus: GauntletOfPlutusSettings,
    pub mimesis_mutiny: MimesisMutinySettings,
    pub kristallon_apotheosis: KristallonApotheosisSettings,
    pub fiesta_gate: FiestaGateSettings,
    pub treacherous_domain: TreacherousDomainSettings,
    pub hades: HadesSettings,
    pub quarantine: QuarantineSettings,
    pub eternal_blacklight: EternalBlacklightSettings,
    pub eternal_blacklight_hagel: EbgHagelSettings,
    pub vortex_of_greed: VortexOfGreedSettings,
    pub labyrinth: LabyrinthSettings,
    pub low_gate: LowGateSettings,
    pub galaxy_trek_dailies: GalaxyTrekDailiesSettings,
    pub deep_space_echoes: DeepSpaceEchoesSettings,
    pub base_builder: BaseBuilderSettings,
    pub base_defend: BaseDefendSettings,
    pub base_destroyer: BaseDestroyerSettings,
    pub safety: SafetySettings,
    pub running: RunningSettings,
    pub roaming: RoamingSettings,
    pub travel: TravelSettings,
    pub server_restart: ServerRestart,
    pub collect: CollectSettings,
    /// Ore Seller.
    pub ore_seller: OreSellerSettings,
    /// Scheduler: which schedule, and what off hours do.
    pub scheduler: SchedulerSettings,
    /// Group automation.
    pub group: GroupSettings,
    /// Behaviours: what runs alongside any module.
    pub behaviours: BehaviourSettings,
    /// Tasks: background chores, beside the module and the behaviours.
    pub tasks: TaskSettings,
    pub npc_killer: NpcKillerSettings,
    pub auto_cpu: AutoCpuSettings,
    pub pet: PetSettings,
    pub misc: MiscSettings,
    /// The tags players can carry.
    pub player_tags: Vec<PlayerTag>,
    /// Players kept, by user id, with their tags.
    #[serde(with = "map_keys")]
    #[ts(as = "BTreeMap<u32, PlayerInfo>")]
    pub players: BTreeMap<u32, PlayerInfo>,
    /// Names added on the Players page that Username Updater looks up.
    pub player_lookups: Vec<PlayerLookup>,
    /// Safe places changed from their defaults, per map id.
    #[serde(with = "map_keys")]
    #[ts(as = "BTreeMap<u32, Vec<SafetyPlace>>")]
    pub safety_places: BTreeMap<u32, Vec<SafetyPlace>>,
    /// Where to roam, per map id: with none, anywhere.
    #[serde(with = "map_keys")]
    #[ts(as = "BTreeMap<u32, ZoneGrid>")]
    pub preferred: BTreeMap<u32, ZoneGrid>,
    /// Where never to go, per map id: flown around, never roamed to,
    /// boxes in them left.
    #[serde(with = "map_keys")]
    #[ts(as = "BTreeMap<u32, ZoneGrid>")]
    pub avoided: BTreeMap<u32, ZoneGrid>,
    /// The zone editor's grid size, cells per side.
    pub zone_resolution: u32,
    /// Draw the zones on the map.
    pub show_zones: bool,
    /// The stats' starred rows, in the Favorites tab's order: each row's key, as the UI makes
    /// it.
    pub favourite_stat_items: Vec<String>,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            working_map: None,
            module: ModuleKind::default(),
            configs: ConfigSettings::default(),
            galaxy_gate: GalaxyGateSettings::default(),
            follow: FollowSettings::default(),
            pvp: PvpSettings::default(),
            trainwreck: TrainwreckSettings::default(),
            palladium: PalladiumSettings::default(),
            quest: QuestSettings::default(),
            train_builder: TrainBuilderSettings::default(),
            daily_quests: DailyQuestsSettings::default(),
            hitac: HitacSettings::default(),
            blacklight: BlSettings::default(),
            spaceball: SpaceballSettings::default(),
            unknown_map: UnknownMapSettings::default(),
            cubikon: CubikonSettings::default(),
            voyagers_ascent: VoyagersAscentSettings::default(),
            trinity_trials: TrinityTrialsSettings::default(),
            vortex_of_terror: VortexOfTerrorSettings::default(),
            gauntlet_of_plutus: GauntletOfPlutusSettings::default(),
            mimesis_mutiny: MimesisMutinySettings::default(),
            kristallon_apotheosis: KristallonApotheosisSettings::default(),
            fiesta_gate: FiestaGateSettings::default(),
            treacherous_domain: TreacherousDomainSettings::default(),
            hades: HadesSettings::default(),
            quarantine: QuarantineSettings::default(),
            eternal_blacklight: EternalBlacklightSettings::default(),
            eternal_blacklight_hagel: EbgHagelSettings::default(),
            vortex_of_greed: VortexOfGreedSettings::default(),
            labyrinth: LabyrinthSettings::default(),
            low_gate: LowGateSettings::default(),
            galaxy_trek_dailies: GalaxyTrekDailiesSettings::default(),
            deep_space_echoes: DeepSpaceEchoesSettings::default(),
            base_builder: BaseBuilderSettings::default(),
            base_defend: BaseDefendSettings::default(),
            base_destroyer: BaseDestroyerSettings::default(),
            safety: SafetySettings::default(),
            running: RunningSettings::default(),
            roaming: RoamingSettings::default(),
            travel: TravelSettings::default(),
            server_restart: ServerRestart::default(),
            collect: CollectSettings::default(),
            ore_seller: OreSellerSettings::default(),
            scheduler: SchedulerSettings::default(),
            group: GroupSettings::default(),
            behaviours: BehaviourSettings::default(),
            tasks: TaskSettings::default(),
            npc_killer: NpcKillerSettings::default(),
            auto_cpu: AutoCpuSettings::default(),
            pet: PetSettings::default(),
            misc: MiscSettings::default(),
            player_tags: Vec::new(),
            players: BTreeMap::new(),
            player_lookups: Vec::new(),
            safety_places: BTreeMap::new(),
            preferred: BTreeMap::new(),
            avoided: BTreeMap::new(),
            zone_resolution: 30,
            show_zones: true,
            favourite_stat_items: Vec::new(),
        }
    }
}

/// Maps keyed by map id, read and written with string keys: JSON's object keys are strings, and
/// inside an internally tagged enum (a `Call`) serde can't turn `"7"` back into a number itself.
mod map_keys {
    use std::collections::BTreeMap;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<T: Serialize, S: Serializer>(
        map: &BTreeMap<u32, T>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        let keyed: BTreeMap<String, &T> = map.iter().map(|(k, v)| (k.to_string(), v)).collect();
        keyed.serialize(serializer)
    }

    pub fn deserialize<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<BTreeMap<u32, T>, D::Error> {
        BTreeMap::<String, T>::deserialize(deserializer)?
            .into_iter()
            .map(|(k, v)| {
                k.parse()
                    .map(|k| (k, v))
                    .map_err(|_| serde::de::Error::custom(format!("map id {k:?}")))
            })
            .collect()
    }
}

/// Zones on one map: the map cut into `resolution` × `resolution`
/// cells, whichever are set.
#[derive(Serialize, Deserialize, TS, Clone, Debug, PartialEq, Default)]
#[serde(rename_all = "camelCase", default)]
#[ts(export)]
pub struct ZoneGrid {
    pub resolution: u32,
    /// The set cells, each `x + y * resolution`, ascending.
    pub cells: Vec<u32>,
}
