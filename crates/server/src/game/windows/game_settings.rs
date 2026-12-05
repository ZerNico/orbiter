//! The User Settings and Key Bindings tabs:
//! the game's own options and keymap for the account as the server last sent them
//! (`UserSettingsCommand`, `UserKeyBindingsUpdate`), edited on a form and sent back as the
//! client's settings window sends them.

use std::collections::BTreeMap;

use orbiter_protocol::{
    Message, UserKeyBindingsModule, UserKeyBindingsModuleActionType as Action,
    UserKeyBindingsUpdate,
};

use crate::api::{Act, GameSettingsAction, Input, InputKind, Layout, Section, WindowPage};
use crate::api::{ActStyle, FieldValue, Run};
use crate::game::bot::Orders;
use crate::game::world::World;

/// A settings field: how it goes in and out of a form.
trait Field: Copy {
    fn value(self) -> FieldValue;
    fn from(value: FieldValue) -> Option<Self>;
}

impl Field for bool {
    fn value(self) -> FieldValue {
        FieldValue::Toggle(self)
    }
    fn from(value: FieldValue) -> Option<Self> {
        match value {
            FieldValue::Toggle(v) => Some(v),
            FieldValue::Number(_) => None,
        }
    }
}

/// A level, -1 to 100 as the spinners take it.
fn level(value: FieldValue) -> Option<i32> {
    match value {
        FieldValue::Number(v) => Some(v.clamp(-1, 100)),
        FieldValue::Toggle(_) => None,
    }
}

impl Field for i32 {
    fn value(self) -> FieldValue {
        FieldValue::Number(self)
    }
    fn from(value: FieldValue) -> Option<Self> {
        level(value)
    }
}

impl Field for i16 {
    fn value(self) -> FieldValue {
        FieldValue::Number(self.into())
    }
    fn from(value: FieldValue) -> Option<Self> {
        level(value).map(|v| v as i16)
    }
}

/// A settings group: its fields with their defaults, read from the
/// server's module, sent as its request, and in and out of a form by field name.
macro_rules! group {
    ($name:ident, $module:ident, $request:ident { $($field:ident: $ty:ty = $default:expr),* $(,)? }) => {
        #[allow(non_snake_case)]
        #[derive(Debug, Clone, Copy, PartialEq, Eq)]
        pub struct $name {
            $(pub $field: $ty),*
        }

        impl Default for $name {
            fn default() -> Self {
                Self { $($field: $default),* }
            }
        }

        impl $name {
            fn read(m: &orbiter_protocol::$module) -> Self {
                Self { $($field: m.$field),* }
            }

            fn request(&self) -> Message {
                Message::$request(orbiter_protocol::$request { $($field: self.$field),* })
            }

            fn get(&self, field: &str) -> Option<FieldValue> {
                match field {
                    $(stringify!($field) => Some(self.$field.value()),)*
                    _ => None,
                }
            }

            /// With the form's values, the fields it lacks kept.
            fn edited(&self, values: &BTreeMap<String, FieldValue>) -> Self {
                let mut next = *self;
                $(if let Some(v) = values.get(stringify!($field)).and_then(|v| Field::from(*v)) {
                    next.$field = v;
                })*
                next
            }
        }
    };
}

group!(
    Quality,
    QualitySettingsModule,
    QualitySettingsRequest {
        qualityAttack: i16 = 0,
        qualityBackground: i16 = 0,
        qualityPresetting: i16 = 0,
        qualityCustomized: bool = false,
        qualityPOIzone: i16 = 0,
        qualityShip: i16 = 0,
        qualityEngine: i16 = 0,
        qualityExplosion: i16 = 0,
        qualityCollectables: i16 = 0,
        qualityEffect: i16 = 0,
    }
);

group!(
    Gameplay,
    GameplaySettingsModule,
    GameplaySettingsRequest {
        autoBoost: bool = false,
        autoRefinement: bool = false,
        quickslotStopAttack: bool = false,
        doubleclickAttack: bool = false,
        autoChangeAmmo: bool = false,
        autoStart: bool = false,
        autoBuyGreenBootyKeys: bool = false,
        showBattlerayNotifications: bool = false,
        showLowHealthWarning: bool = false,
    }
);

group!(
    Display,
    DisplaySettingsModule,
    DisplaySettingsRequest {
        displayPlayerName: bool = false,
        displayResources: bool = true,
        displayBoxes: bool = true,
        displayHitpointBubbles: bool = false,
        displayChat: bool = true,
        displayDrones: bool = false,
        displayCargoboxes: bool = false,
        displayPenaltyCargoboxes: bool = false,
        showNotOwnedItems: bool = false,
        displayWindowBackground: bool = true,
        displayMinimapBackground: bool = false,
        displayNotifications: bool = false,
        preloadUserShips: bool = false,
        alwaysDraggableWindows: bool = true,
        shipHovering: bool = false,
        showSecondQuickslotBar: bool = false,
        useAutoQuality: bool = false,
        displayUse2d: bool = true,
        displaySetting3DqualityAntialias: i32 = 1,
        displaySetting3DqualityBackground: i32 = 1,
        displaySetting3DqualityEffects: i32 = 1,
        displaySetting3DqualityLights: i32 = 1,
        displaySetting3DqualityTextures: i32 = 1,
        displaySetting3DqualityZones: i32 = 1,
        displaySetting3DsizeTextures: i32 = 1,
        displaySetting3DtextureFiltering: i32 = 1,
        proActionBarEnabled: bool = false,
        proActionBarKeyboardInputEnabled: bool = false,
        proActionBarAutohideEnabled: bool = false,
        displayMyDrones: bool = false,
        pixelatedRenderingEnabled: bool = false,
    }
);

group!(
    Audio,
    AudioSettingsModule,
    AudioSettingsRequest {
        sound: i32 = 1,
        music: i32 = 1,
        voice: i32 = 1,
        playCombatMusic: bool = true,
    }
);

/// The game's settings for the account (defaults until the server sends them) and
/// its keymap: a key code by action and slot.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct GameSettings {
    pub quality: Quality,
    pub gameplay: Gameplay,
    pub display: Display,
    pub audio: Audio,
    pub keys: BTreeMap<(i16, i32), i32>,
}

impl GameSettings {
    /// The server's settings (a module it marks not set left as it was) and keymap changes.
    pub fn apply(&mut self, message: &Message) {
        match message {
            Message::UserSettingsCommand(c) => {
                if let Some(m) = c.qualitySettingsModule.as_deref().filter(|m| !m.notSet) {
                    self.quality = Quality::read(m);
                }
                if let Some(m) = c.displaySettingsModule.as_deref().filter(|m| !m.notSet) {
                    self.display = Display::read(m);
                }
                if let Some(m) = c.gameplaySettingsModule.as_deref().filter(|m| !m.notSet) {
                    self.gameplay = Gameplay::read(m);
                }
                if let Some(m) = c.audioSettingsModule.as_deref().filter(|m| !m.notSet) {
                    self.audio = Audio::read(m);
                }
            }
            Message::UserKeyBindingsUpdate(u) => {
                for b in u.changedKeyBindings.iter().flatten() {
                    let at = (b.actionType as i16, b.parameter);
                    if u.remove {
                        self.keys.remove(&at);
                    } else {
                        self.keys
                            .insert(at, b.keyCodes.first().copied().unwrap_or(-1));
                    }
                }
            }
            _ => {}
        }
    }

    /// Each group the form changed, sent in the client's order (Quality, Gameplay, Display,
    /// Audio) and kept; none changed: nothing to save.
    pub fn save(&mut self, values: &BTreeMap<String, FieldValue>) -> Result<Vec<Message>, String> {
        let mut out = Vec::new();
        let quality = self.quality.edited(values);
        if quality != self.quality {
            out.push(quality.request());
            self.quality = quality;
        }
        let gameplay = self.gameplay.edited(values);
        if gameplay != self.gameplay {
            out.push(gameplay.request());
            self.gameplay = gameplay;
        }
        let display = self.display.edited(values);
        if display != self.display {
            out.push(display.request());
            self.display = display;
        }
        let audio = self.audio.edited(values);
        if audio != self.audio {
            out.push(audio.request());
            self.audio = audio;
        }
        if out.is_empty() {
            return Err("No changes to save".into());
        }
        Ok(out)
    }

    /// The whole keymap as the form has it, every row (`-1` for none), as the client's Save
    /// sends it; kept as sent.
    pub fn save_keys(&mut self, values: &BTreeMap<String, FieldValue>) -> Message {
        let mut changed = Vec::new();
        self.keys.clear();
        for (action, parameter) in rows() {
            let key = match values.get(&row_field(action, parameter)) {
                Some(FieldValue::Number(k)) if *k >= 0 => *k,
                _ => -1,
            };
            self.keys.insert((action as i16, parameter), key);
            changed.push(Some(Box::new(UserKeyBindingsModule {
                actionType: action,
                keyCodes: vec![key],
                parameter,
                charCode: 0,
            })));
        }
        Message::UserKeyBindingsUpdate(UserKeyBindingsUpdate {
            changedKeyBindings: changed,
            remove: false,
        })
    }

    fn get(&self, field: &str) -> FieldValue {
        (self.quality.get(field))
            .or_else(|| self.gameplay.get(field))
            .or_else(|| self.display.get(field))
            .or_else(|| self.audio.get(field))
            .unwrap_or(FieldValue::Toggle(false))
    }
}

/// A field name as a label: `qualityPOIzone` "POIzone",
/// `displaySetting3DsizeTextures` "3Dsize textures", `showNotOwnedItems` "Show not owned items".
fn humanize(field: &str) -> String {
    let mut s = field.to_string();
    if let Some(rest) = s.strip_prefix("displaySetting3D") {
        s = format!("3D{}", rest.strip_prefix("quality").unwrap_or(rest));
    }
    for prefix in ["quality", "display", "audio"] {
        if let Some(rest) = s.strip_prefix(prefix)
            && rest.starts_with(|c: char| c.is_ascii_uppercase())
        {
            s = rest.to_string();
            break;
        }
    }
    let mut spaced = String::new();
    let mut last = None::<char>;
    for c in s.chars() {
        if last.is_some_and(|l| l.is_ascii_lowercase())
            && (c.is_ascii_uppercase() || c.is_ascii_digit())
        {
            spaced.push(' ');
        }
        spaced.push(c);
        last = Some(c);
    }
    let words: Vec<String> = (spaced.split_whitespace())
        .map(|w| {
            if w.len() > 1 && w[1..].chars().any(|c| c.is_uppercase()) {
                w.to_string()
            } else {
                w.to_lowercase()
            }
        })
        .collect();
    let mut out = words.join(" ");
    if let Some(first) = out.get(..1) {
        out = first.to_uppercase() + &out[1..];
    }
    out
}

/// The form, group by group: a section's title, its columns and fields.
const SETTINGS: [(&str, u8, &[&str]); 8] = [
    (
        "Quality",
        3,
        &[
            "qualityCustomized",
            "qualityAttack",
            "qualityBackground",
            "qualityPresetting",
            "qualityPOIzone",
            "qualityShip",
            "qualityEngine",
            "qualityExplosion",
            "qualityCollectables",
            "qualityEffect",
        ],
    ),
    (
        "Gameplay",
        3,
        &[
            "autoBoost",
            "autoRefinement",
            "quickslotStopAttack",
            "doubleclickAttack",
            "autoChangeAmmo",
            "autoStart",
            "autoBuyGreenBootyKeys",
            "showBattlerayNotifications",
            "showLowHealthWarning",
        ],
    ),
    (
        "Display · On screen",
        3,
        &[
            "displayPlayerName",
            "displayResources",
            "displayBoxes",
            "displayHitpointBubbles",
            "displayChat",
            "displayDrones",
            "displayMyDrones",
            "displayCargoboxes",
            "displayPenaltyCargoboxes",
            "showNotOwnedItems",
            "displayNotifications",
            "shipHovering",
        ],
    ),
    (
        "Display · Windows and action bars",
        3,
        &[
            "displayWindowBackground",
            "displayMinimapBackground",
            "alwaysDraggableWindows",
            "showSecondQuickslotBar",
            "proActionBarEnabled",
            "proActionBarKeyboardInputEnabled",
            "proActionBarAutohideEnabled",
        ],
    ),
    (
        "Display · Rendering",
        3,
        &[
            "useAutoQuality",
            "displayUse2d",
            "pixelatedRenderingEnabled",
            "preloadUserShips",
        ],
    ),
    (
        "",
        2,
        &[
            "displaySetting3DqualityAntialias",
            "displaySetting3DqualityBackground",
            "displaySetting3DqualityEffects",
            "displaySetting3DqualityLights",
            "displaySetting3DqualityTextures",
            "displaySetting3DqualityZones",
            "displaySetting3DsizeTextures",
            "displaySetting3DtextureFiltering",
        ],
    ),
    ("Audio", 2, &["sound", "music", "voice"]),
    ("", 2, &["playCombatMusic"]),
];

fn field(name: &str, label: String, value: FieldValue) -> Input {
    let kind = match value {
        FieldValue::Toggle(value) => InputKind::Toggle { value },
        FieldValue::Number(v) => InputKind::Number {
            value: v.into(),
            min: -1,
            max: Some(100),
            step: 1,
            each: None,
            have: None,
        },
    };
    Input {
        field: name.into(),
        label: Some(label),
        kind,
    }
}

fn set_form(label: &str, values: BTreeMap<String, FieldValue>) -> Act {
    Act::new(label, Run::SetForm { values }, ActStyle::Plain)
}

fn save(action: GameSettingsAction) -> Act {
    let action = action.into();
    Act::new("Save to server", Run::Form { action }, ActStyle::Primary)
}

/// The User Settings page: Save sends the groups that changed, Revert drops the edits.
pub fn user_settings(page: &mut WindowPage, s: &GameSettings) {
    page.actions = vec![
        save(GameSettingsAction::SaveUserSettings {
            values: BTreeMap::new(),
        }),
        set_form("Revert", BTreeMap::new()),
    ];
    for (title, columns, fields) in SETTINGS {
        let fields = (fields.iter())
            .map(|f| field(f, humanize(f), s.get(f)))
            .collect();
        page.sections.push(Section::new(
            title,
            Layout::Form { columns, fields },
            Vec::new(),
            "",
        ));
    }
}

/// Every action in the client's order; a quick slot bar's once per slot, 0 to 9.
fn rows() -> impl Iterator<Item = (Action, i32)> {
    (0..=17)
        .filter_map(|n| Action::from_i16(n).ok())
        .flat_map(|a| {
            let slots = if slotted(a) { 0..10 } else { 0..1 };
            slots.map(move |p| (a, p))
        })
}

fn slotted(action: Action) -> bool {
    matches!(action, Action::QUICKSLOT | Action::QUICKSLOT_PREMIUM)
}

fn row_field(action: Action, parameter: i32) -> String {
    if slotted(action) {
        format!("{action:?}/{parameter}")
    } else {
        format!("{action:?}")
    }
}

/// A row's label (`ACTION_LABELS`); a slot's number as on the bar, slot 9 being 0.
fn row_label(action: Action, parameter: i32) -> String {
    let name = match action {
        Action::JUMP => "Activate jump gate",
        Action::CHANGE_CONFIG => "Switch config",
        Action::ACTIVATE_LASER => "Laser attack",
        Action::LAUNCH_ROCKET => "Rocket attack",
        Action::PET_ACTIVATE => "Activate pet",
        Action::PET_GUARD_MODE => "Pet guard mode",
        Action::PET_REPAIR_SHIP => "Pet repair ship",
        Action::LOGOUT => "Logout",
        Action::QUICKSLOT => "Quick slot",
        Action::QUICKSLOT_PREMIUM => "Premium quick slot",
        Action::TOGGLE_WINDOWS => "Minimize / maximize all windows",
        Action::PERFORMANCE_MONITORING => "Toggle FPS",
        Action::ZOOM_IN => "Zoom in",
        Action::ZOOM_OUT => "Zoom out",
        Action::FOCUS_CHAT => "Focus chat",
        Action::TOGGLE_CATEGORY_BAR => "Category bar",
        Action::TOGGLE_PRO_ACTION_BAR => "Pro action bar",
        Action::AUTO_ACTION_BAR => "Auto action bar",
    };
    if slotted(action) {
        format!("{name} {}", if parameter == 9 { 0 } else { parameter + 1 })
    } else {
        name.into()
    }
}

/// The keymap the game ships with: quick slots 1 to 0, premium F1 to F10, J, C, Ctrl, Space, E,
/// R, D, L, H, F, Num +, Num -, Enter, Tab, Shift.
fn default_key(action: Action, parameter: i32) -> i32 {
    match action {
        Action::QUICKSLOT if parameter == 9 => 48,
        Action::QUICKSLOT => 49 + parameter,
        Action::QUICKSLOT_PREMIUM => 112 + parameter,
        Action::JUMP => 74,
        Action::CHANGE_CONFIG => 67,
        Action::ACTIVATE_LASER => 17,
        Action::LAUNCH_ROCKET => 32,
        Action::PET_ACTIVATE => 69,
        Action::PET_GUARD_MODE => 82,
        Action::PET_REPAIR_SHIP => 68,
        Action::LOGOUT => 76,
        Action::TOGGLE_WINDOWS => 72,
        Action::PERFORMANCE_MONITORING => 70,
        Action::ZOOM_IN => 107,
        Action::ZOOM_OUT => 109,
        Action::FOCUS_CHAT => 13,
        Action::TOGGLE_CATEGORY_BAR => 9,
        Action::TOGGLE_PRO_ACTION_BAR => 16,
        Action::AUTO_ACTION_BAR => -1,
    }
}

/// The Key Bindings page: an action's key, picked by pressing it; Save sends the whole keymap.
pub fn key_bindings(page: &mut WindowPage, s: &GameSettings) {
    let defaults = (rows())
        .map(|(a, p)| (row_field(a, p), FieldValue::Number(default_key(a, p))))
        .collect();
    page.actions = vec![
        save(GameSettingsAction::SaveKeyBindings {
            values: BTreeMap::new(),
        }),
        set_form("Revert", BTreeMap::new()),
        set_form("Reset to defaults", defaults),
    ];
    let fields = (rows())
        .map(|(a, p)| Input {
            field: row_field(a, p),
            label: Some(row_label(a, p)),
            kind: InputKind::Key {
                value: s.keys.get(&(a as i16, p)).copied().unwrap_or(-1),
            },
        })
        .collect();
    page.sections.push(Section::new(
        "",
        Layout::Form { columns: 2, fields },
        Vec::new(),
        "",
    ));
    page.foot = Some("Click a key, then press the new one (Esc cancels).".into());
}

pub(super) fn act(
    action: GameSettingsAction,
    world: &mut World,
    orders: &mut Orders,
) -> Result<(), String> {
    match action {
        GameSettingsAction::SaveUserSettings { values } => {
            orders.requests.extend(world.seen.settings.save(&values)?)
        }
        GameSettingsAction::SaveKeyBindings { values } => {
            orders.requests.push(world.seen.settings.save_keys(&values))
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use orbiter_protocol::{
        AudioSettingsModule, DisplaySettingsModule, QualitySettingsModule, UserSettingsCommand,
    };

    use super::*;

    fn round_trip(message: &Message) -> Message {
        Message::decode(&message.encode()).unwrap()
    }

    #[test]
    fn labels_humanize_field_names() {
        assert_eq!(humanize("qualityAttack"), "Attack");
        assert_eq!(humanize("qualityPOIzone"), "POIzone");
        assert_eq!(humanize("displayPlayerName"), "Player name");
        assert_eq!(humanize("displayUse2d"), "Use 2d");
        assert_eq!(humanize("displaySetting3DqualityAntialias"), "3DAntialias");
        assert_eq!(humanize("displaySetting3DsizeTextures"), "3Dsize textures");
        assert_eq!(humanize("showNotOwnedItems"), "Show not owned items");
        assert_eq!(
            humanize("autoBuyGreenBootyKeys"),
            "Auto buy green booty keys"
        );
        assert_eq!(humanize("sound"), "Sound");
        assert_eq!(humanize("playCombatMusic"), "Play combat music");
    }

    #[test]
    fn the_servers_settings_are_read_a_module_not_set_left_alone() {
        let sent = Message::UserSettingsCommand(UserSettingsCommand {
            qualitySettingsModule: Some(Box::new(QualitySettingsModule {
                qualityAttack: 3,
                qualityCustomized: true,
                ..Default::default()
            })),
            displaySettingsModule: Some(Box::new(DisplaySettingsModule {
                notSet: true,
                ..Default::default()
            })),
            audioSettingsModule: Some(Box::new(AudioSettingsModule {
                sound: 40,
                music: 0,
                voice: 75,
                ..Default::default()
            })),
            ..Default::default()
        });
        let mut s = GameSettings::default();
        s.apply(&round_trip(&sent));
        assert_eq!(s.quality.qualityAttack, 3);
        assert!(s.quality.qualityCustomized);
        assert_eq!(s.display, Display::default());
        assert_eq!(s.gameplay, Gameplay::default());
        assert_eq!((s.audio.sound, s.audio.music, s.audio.voice), (40, 0, 75));
        assert!(!s.audio.playCombatMusic);
    }

    #[test]
    fn save_sends_only_the_groups_that_changed_in_the_clients_order() {
        let mut s = GameSettings::default();
        let values: BTreeMap<String, FieldValue> = [
            ("sound".into(), FieldValue::Number(250)),
            ("autoStart".into(), FieldValue::Toggle(true)),
            ("displayChat".into(), FieldValue::Toggle(true)), // as it is
            ("qualityAttack".into(), FieldValue::Toggle(true)), // not a toggle: ignored
        ]
        .into();
        let sent = s.save(&values).unwrap();
        let names: Vec<_> = sent.iter().map(|m| m.name()).collect();
        assert_eq!(names, ["GameplaySettingsRequest", "AudioSettingsRequest"]);
        match round_trip(&sent[1]) {
            Message::AudioSettingsRequest(a) => {
                assert_eq!(
                    (a.sound, a.music, a.voice, a.playCombatMusic),
                    (100, 1, 1, true)
                );
            }
            other => panic!("{}", other.name()),
        }
        match round_trip(&sent[0]) {
            Message::GameplaySettingsRequest(g) => assert!(g.autoStart && !g.autoBoost),
            other => panic!("{}", other.name()),
        }
        assert!(s.gameplay.autoStart);
        assert_eq!(s.save(&values), Err("No changes to save".into()));
    }

    #[test]
    fn every_display_field_reaches_the_request() {
        let mut s = GameSettings::default();
        let values = [
            (
                "displaySetting3DtextureFiltering".into(),
                FieldValue::Number(4),
            ),
            ("pixelatedRenderingEnabled".into(), FieldValue::Toggle(true)),
        ]
        .into();
        let sent = s.save(&values).unwrap();
        match round_trip(&sent[0]) {
            Message::DisplaySettingsRequest(d) => {
                assert_eq!(d.displaySetting3DtextureFiltering, 4);
                assert!(d.pixelatedRenderingEnabled && d.displayUse2d && !d.displayPlayerName);
            }
            other => panic!("{}", other.name()),
        }
    }

    fn binding(action: Action, key: i32, parameter: i32) -> Option<Box<UserKeyBindingsModule>> {
        Some(Box::new(UserKeyBindingsModule {
            actionType: action,
            keyCodes: vec![key],
            parameter,
            charCode: 0,
        }))
    }

    #[test]
    fn the_keymap_is_updated_and_removed_from() {
        let mut s = GameSettings::default();
        s.apply(&round_trip(&Message::UserKeyBindingsUpdate(
            UserKeyBindingsUpdate {
                changedKeyBindings: vec![
                    binding(Action::JUMP, 74, 0),
                    binding(Action::QUICKSLOT, 50, 1),
                ],
                remove: false,
            },
        )));
        assert_eq!(s.keys.get(&(0, 0)), Some(&74));
        assert_eq!(s.keys.get(&(7, 1)), Some(&50));
        s.apply(&Message::UserKeyBindingsUpdate(UserKeyBindingsUpdate {
            changedKeyBindings: vec![binding(Action::JUMP, 74, 0)],
            remove: true,
        }));
        assert_eq!(s.keys.get(&(0, 0)), None);
    }

    #[test]
    fn save_sends_every_row_unset_ones_as_minus_one() {
        let mut s = GameSettings::default();
        let values = [
            ("JUMP".into(), FieldValue::Number(75)),
            ("QUICKSLOT/9".into(), FieldValue::Number(48)),
        ]
        .into();
        let sent = round_trip(&s.save_keys(&values));
        let Message::UserKeyBindingsUpdate(u) = sent else {
            panic!("{}", sent.name());
        };
        assert!(!u.remove);
        assert_eq!(u.changedKeyBindings.len(), 36);
        let rows: Vec<_> = (u.changedKeyBindings.iter().flatten())
            .map(|b| (b.actionType, b.parameter, b.keyCodes.clone()))
            .collect();
        assert_eq!(rows[0], (Action::JUMP, 0, vec![75]));
        assert_eq!(rows[1], (Action::CHANGE_CONFIG, 0, vec![-1]));
        assert_eq!(rows[16], (Action::QUICKSLOT, 9, vec![48]));
        assert_eq!(rows[35], (Action::AUTO_ACTION_BAR, 0, vec![-1]));
        assert_eq!(s.keys.get(&(0, 0)), Some(&75));
    }

    #[test]
    fn rows_are_labelled_and_defaulted() {
        let rows: Vec<_> = rows().collect();
        assert_eq!(rows.len(), 36);
        assert_eq!(row_label(Action::QUICKSLOT, 0), "Quick slot 1");
        assert_eq!(
            row_label(Action::QUICKSLOT_PREMIUM, 9),
            "Premium quick slot 0"
        );
        assert_eq!(default_key(Action::QUICKSLOT, 9), 48); // 0
        assert_eq!(default_key(Action::QUICKSLOT_PREMIUM, 9), 121); // F10
        assert_eq!(row_field(Action::QUICKSLOT, 3), "QUICKSLOT/3");
        let mut page = WindowPage::default();
        key_bindings(&mut page, &GameSettings::default());
        let labels: Vec<_> = page.actions.iter().map(|a| a.label.as_str()).collect();
        assert_eq!(labels, ["Save to server", "Revert", "Reset to defaults"]);
        let Layout::Form { fields, .. } = &page.sections[0].layout else {
            panic!("not a form");
        };
        assert_eq!(fields[0].label.as_deref(), Some("Activate jump gate"));
        assert_eq!(fields[0].kind, InputKind::Key { value: -1 });
    }

    #[test]
    fn the_settings_page_has_every_field_once() {
        let mut page = WindowPage::default();
        user_settings(&mut page, &GameSettings::default());
        let mut names: Vec<_> = (page.sections.iter())
            .flat_map(|s| match &s.layout {
                Layout::Form { fields, .. } => fields.iter().map(|f| f.field.clone()).collect(),
                _ => Vec::new(),
            })
            .collect();
        assert_eq!(names.len(), 10 + 9 + 31 + 4);
        names.sort();
        names.dedup();
        assert_eq!(names.len(), 54);
        let s = GameSettings::default();
        assert!(names.iter().all(|n| s.quality.get(n).is_some()
            || s.gameplay.get(n).is_some()
            || s.display.get(n).is_some()
            || s.audio.get(n).is_some()));
    }
}
