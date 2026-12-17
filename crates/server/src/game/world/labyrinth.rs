//! The Frozen Labyrinth's news: the hero's keys, when it opens or closes, where the Synk is, the
//! Skolls announced, and the server's "no key" (`FrozenLabyrinth*Command`, the game's messages).
//!
//! Live, the Synk's info names its map as the game does (`Orion`, `ATLAS A`) and its side 1 to 4;
//! with the Synk alive its respawn comes negative, killed it counts down with no map.

use orbiter_protocol::{AnyMessageModule, Message};

use super::{Ms, secs_left};

/// The Skolls announced kept (the newest).
const SKOLLS: usize = 5;

/// The game's text key for a Skoll announced in the labyrinth, with `%MAP%` and `%ZONE%`.
pub const SKOLL_SPAWNED: &str = "msg_npc_skoll-labyrinth_spawn_now";
/// The server's "no Labyrinth Key" on a portal.
pub const NO_KEY: &str = "log_msg_flb_no_accesskey";

#[derive(Debug, Clone, Default, PartialEq)]
pub struct Labyrinth {
    /// The hero's Labyrinth Keys, once said.
    pub keys: Option<i32>,
    /// Seconds until it closes and until it opens next, as said `at`.
    pub times: Option<(i64, i64, Ms)>,
    pub synk: Option<Synk>,
    /// The Skolls announced, oldest first, numbered on from the connection's first.
    pub skolls: Vec<SkollNews>,
    /// The last "no key", and when.
    pub no_key_at: Option<Ms>,
}

/// Where the Synk is (`FrozenLabyrinthSynkInfoCommand`).
#[derive(Debug, Clone, PartialEq)]
pub struct Synk {
    pub gate_active: bool,
    /// Its map's name, empty while it's dead.
    pub map: String,
    /// Its side, 1 to 4 (0: none).
    pub zone: i32,
    pub respawn_s: i64,
    pub at: Ms,
}

/// A Skoll announced: on which map (its name) and side (as the game said it).
#[derive(Debug, Clone, PartialEq)]
pub struct SkollNews {
    pub seq: u64,
    pub at: Ms,
    pub map: String,
    pub zone: String,
}

impl Synk {
    /// Seconds until it's back (0: it's out, or no countdown).
    pub fn respawn_left(&self, now: Ms) -> i64 {
        secs_left(self.respawn_s, self.at, now).max(0)
    }
}

impl Labyrinth {
    /// Seconds until it closes, counted down to `now`.
    pub fn closes_in(&self, now: Ms) -> i64 {
        self.times
            .map_or(0, |(end, _, at)| secs_left(end, at, now).max(0))
    }

    /// Seconds until it opens next, counted down to `now`.
    pub fn opens_in(&self, now: Ms) -> i64 {
        self.times
            .map_or(0, |(_, next, at)| secs_left(next, at, now).max(0))
    }

    /// Open now: the Synk's gate said active, or time left before it closes.
    pub fn open(&self, now: Ms) -> bool {
        self.synk.as_ref().is_some_and(|s| s.gate_active) || self.closes_in(now) > 0
    }

    /// Anything said of it at all.
    pub fn known(&self) -> bool {
        self.keys.is_some() || self.times.is_some() || self.synk.is_some()
    }

    pub(super) fn apply(&mut self, message: &Message, now: Ms) {
        match message {
            Message::FrozenLabyrinthInfoCommand(info) => {
                self.keys = Some(info.labyrinthKeys);
                if let Some(t) = &info.timeInfo {
                    self.times = Some((t.timeToEndLabyrinth, t.timeToNextLabyrinth, now));
                }
            }
            Message::FrozenLabyrinthKeyInfoCommand(k) => self.keys = Some(k.labyrinthKeys),
            Message::FrozenLabyrinthTimeInfoCommand(t) => {
                self.times = Some((t.timeToEndLabyrinth, t.timeToNextLabyrinth, now));
            }
            Message::FrozenLabyrinthSynkInfoCommand(s) => {
                self.synk = Some(Synk {
                    gate_active: s.isGateActive,
                    map: s.mapName.trim().to_owned(),
                    zone: s.zone,
                    respawn_s: s.respawnInSeconds,
                    at: now,
                });
            }
            Message::LegacyModule(legacy) => {
                let parts: Vec<&str> = legacy.message.split('|').collect();
                let key = |p: &str| p.split(':').next().unwrap_or(p).to_owned();
                if parts.iter().any(|p| key(p) == NO_KEY) {
                    self.no_key(now);
                }
                if let Some(i) = parts.iter().position(|p| key(p) == SKOLL_SPAWNED) {
                    let text = parts.get(i + 1).copied().unwrap_or("");
                    let value = |k| super::replacement(text, k).unwrap_or_default();
                    self.skoll(value("%MAP%"), value("%ZONE%"), now);
                }
            }
            Message::MessageCommand(m) => {
                if let Some(AnyMessageModule::WildcardMessageModule(w)) = m.messageModule.as_deref()
                    && let Some(text) = &w.message
                {
                    let value = |k: &str| {
                        (text.wildCardReplacements.iter().flatten())
                            .find(|r| r.wildcard == k)
                            .map(|r| r.replacement.clone())
                            .unwrap_or_default()
                    };
                    match text.baseKey.as_str() {
                        SKOLL_SPAWNED => self.skoll(value("%MAP%"), value("%ZONE%"), now),
                        NO_KEY => self.no_key(now),
                        _ => {}
                    }
                }
            }
            Message::LogMessageCommand(log)
                if log.message.as_ref().is_some_and(|m| m.baseKey == NO_KEY) =>
            {
                self.no_key(now);
            }
            _ => {}
        }
    }

    fn no_key(&mut self, now: Ms) {
        self.no_key_at = Some(now);
        self.keys = Some(0);
    }

    fn skoll(&mut self, map: String, zone: String, now: Ms) {
        let seq = self.skolls.last().map_or(1, |s| s.seq + 1);
        tracing::info!("labyrinth: Skoll announced on '{map}' zone '{zone}'");
        self.skolls.push(SkollNews {
            seq,
            at: now,
            map,
            zone,
        });
        if self.skolls.len() > SKOLLS {
            self.skolls.remove(0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use orbiter_protocol::{
        DisplayStyle, DisplayTarget, FrozenLabyrinthSynkInfoCommand, LegacyModule, MessageCommand,
        MessageKeyListWildcardModule, MessageWildcardReplacementModule, TextStyle,
        WildcardMessageModule,
    };

    #[test]
    fn the_synk_is_where_the_server_says_and_counts_down_when_dead() {
        let mut lab = Labyrinth::default();
        lab.apply(
            &Message::FrozenLabyrinthSynkInfoCommand(FrozenLabyrinthSynkInfoCommand {
                isGateActive: true,
                respawnInSeconds: -1797504429,
                mapName: "Orion".into(),
                zone: 4,
            }),
            0,
        );
        let synk = lab.synk.clone().unwrap();
        assert_eq!(
            (synk.map.as_str(), synk.zone, synk.respawn_left(0)),
            ("Orion", 4, 0)
        );
        assert!(lab.open(0));
        lab.apply(
            &Message::FrozenLabyrinthSynkInfoCommand(FrozenLabyrinthSynkInfoCommand {
                isGateActive: true,
                respawnInSeconds: 180,
                mapName: String::new(),
                zone: 0,
            }),
            1000,
        );
        assert_eq!(lab.synk.as_ref().unwrap().respawn_left(61_000), 120);
    }

    #[test]
    fn a_skoll_announced_is_kept_with_its_map_and_side() {
        let mut lab = Labyrinth::default();
        let wildcard = |k: &str, v: &str| {
            Some(Box::new(MessageWildcardReplacementModule {
                wildcard: k.into(),
                replacement: v.into(),
                replacementType: None,
            }))
        };
        lab.apply(
            &Message::MessageCommand(MessageCommand {
                messageModule: Some(Box::new(AnyMessageModule::WildcardMessageModule(Box::new(
                    WildcardMessageModule {
                        message: Some(Box::new(MessageKeyListWildcardModule {
                            baseKeyType: None,
                            wildCardReplacements: vec![
                                wildcard("%MAP%", "Cygni"),
                                wildcard("%ZONE%", "2"),
                            ],
                            baseKey: SKOLL_SPAWNED.into(),
                            textStyle: TextStyle::default(),
                        })),
                    },
                )))),
                displayStyle: DisplayStyle::default(),
                displayTarget: DisplayTarget::default(),
            }),
            5,
        );
        lab.apply(
            &Message::LegacyModule(LegacyModule {
                message: format!("0|n|s|0|0|{SKOLL_SPAWNED}|{{k:%MAP%,v:ATLAS A}}{{k:%ZONE%,v:4}}"),
            }),
            6,
        );
        let got: Vec<_> = (lab.skolls.iter())
            .map(|s| (s.seq, s.map.as_str(), s.zone.as_str()))
            .collect();
        assert_eq!(got, [(1, "Cygni", "2"), (2, "ATLAS A", "4")]);
    }

    #[test]
    fn no_key_leaves_none() {
        let mut lab = Labyrinth {
            keys: Some(3),
            ..Labyrinth::default()
        };
        lab.apply(
            &Message::LegacyModule(LegacyModule {
                message: format!("0|A|STM|{NO_KEY}"),
            }),
            7,
        );
        assert_eq!((lab.keys, lab.no_key_at), (Some(0), Some(7)));
    }
}
