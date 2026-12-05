//! The DarkOrbit game protocol: message types, their fields and the frames they travel in.
//!
//! Plain TCP, big-endian, length-prefixed frames; a frame body is a `u16` message id and then the
//! message's fields in the order the client reads them, with number fields bit-rotated (undone
//! here, so callers only see real values). There is no encryption.
//!
//! Everything here is generated from `spec/`, a protocol spec pinned per client version; see
//! `spec/NOTICE` for where it comes from and `pnpm proto:update` for replacing it. The crate is
//! pure: no network, no async, no clock. [`frame::FrameDecoder`] and [`FrameEncoder`] only turn
//! bytes into messages and back.
//!
//! ```
//! # fn main() -> orbiter_protocol::Result<()> {
//! use orbiter_protocol::{frame::FrameEncoder, Message, VersionRequest, PROTOCOL_HASH};
//!
//! // The first frame a client sends has a 4-byte length, every later one 3 bytes.
//! let mut encoder = FrameEncoder::default();
//! let bytes = encoder.frame(&Message::VersionRequest(VersionRequest {
//!     version: PROTOCOL_HASH.to_owned(),
//! }));
//! let length = u32::from_be_bytes(bytes[..4].try_into().unwrap()) as usize;
//! assert_eq!(length, bytes.len() - 4);
//!
//! // The server's frames always have a 3-byte length.
//! let mut server = FrameEncoder::following();
//! let mut decoder = orbiter_protocol::frame::FrameDecoder::default();
//! decoder.push(&server.frame(&Message::KeepAlive(Default::default())));
//! assert!(matches!(
//!     decoder.next_message()?,
//!     Some(Message::KeepAlive(_))
//! ));
//! # Ok(())
//! # }
//! ```

pub mod compression;
mod error;
pub mod frame;
mod wire;

pub use error::{Error, Result};
pub use wire::{Cursor, ModuleBody, Writer, write_module};

#[allow(clippy::all, non_snake_case, non_camel_case_types)]
mod generated {
    include!(concat!(env!("OUT_DIR"), "/protocol.rs"));
}
pub use generated::*;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::frame::{FrameDecoder, FrameEncoder};

    // The tests take ids and rotations from the pinned spec, so they hold for every client
    // version; what they check is that the code does what the spec says.

    /// The pinned spec, as the build read it.
    fn spec() -> serde_json::Map<String, serde_json::Value> {
        let text = std::fs::read_to_string(env!("ORBITER_SPEC")).unwrap();
        serde_json::from_str(&text).unwrap()
    }

    /// The rotation the spec gives `class.field`; 0 for none.
    fn rotation(class: &str, field: &str) -> u32 {
        let spec = spec();
        let (_, fields) = spec
            .iter()
            .find(|(key, _)| key.split('#').next() == Some(class))
            .unwrap();
        fields[field]
            .as_str()
            .unwrap()
            .split_once('/')
            .map_or(0, |(_, r)| r.parse().unwrap())
    }

    #[test]
    fn every_message_in_the_spec_is_generated() {
        let spec = spec();
        assert_eq!(spec["hash"], PROTOCOL_HASH);
        let messages = spec
            .keys()
            .filter(|k| k.contains('#') && !k.starts_with("Enums#"))
            .count();
        assert_eq!(Message::defaults().count(), messages);
    }

    #[test]
    fn a_list_too_long_for_its_count_is_cut_to_it() {
        let message = Message::AbilityEffectActivationCommand(AbilityEffectActivationCommand {
            targetIds: (0..300).collect(),
            ..Default::default()
        });
        match Message::decode(&message.encode()).unwrap() {
            Message::AbilityEffectActivationCommand(got) => {
                assert_eq!(got.targetIds, (0..255).collect::<Vec<_>>());
            }
            other => panic!("decoded as {}", other.name()),
        }
    }

    #[test]
    fn a_field_of_a_parent_class_can_hold_the_parent_itself() {
        // BoosterBattleStationDetailModule extends BoosterDetailModule; the client creates
        // whatever class the id names, the parent included.
        let message = Message::AttributeBoosterUpdateCommand(AttributeBoosterUpdateCommand {
            boostedDetailsUpdate: vec![
                Some(Box::new(AnyBoosterDetailModule::BoosterDetailModule(
                    Box::default(),
                ))),
                Some(Box::new(
                    AnyBoosterDetailModule::BoosterBattleStationDetailModule(Box::default()),
                )),
            ],
            ..Default::default()
        });
        assert_eq!(Message::decode(&message.encode()), Ok(message));
    }

    #[test]
    fn a_field_can_hold_a_subclass_of_a_subclass() {
        // GalaxyGateBuilderBatteryItemModule extends GalaxyGateBuilderLootItemModule, which
        // extends GalaxyGateBuilderItemModule: a spin's rewards hold any of them.
        let message =
            Message::GalaxyGateBuilderMultiEnergyCommand(GalaxyGateBuilderMultiEnergyCommand {
                items: vec![Some(Box::new(
                    AnyGalaxyGateBuilderItemModule::GalaxyGateBuilderLootItemModule(Box::new(
                        AnyGalaxyGateBuilderLootItemModule::GalaxyGateBuilderBatteryItemModule(
                            Box::default(),
                        ),
                    )),
                ))],
                ..Default::default()
            });
        assert_eq!(Message::decode(&message.encode()), Ok(message));
    }

    #[test]
    fn a_negative_two_byte_count_is_an_empty_list() {
        let mut bytes = QuestListRemoveCommand::ID.to_be_bytes().to_vec();
        bytes.extend_from_slice(&(-1i16).to_be_bytes());
        assert_eq!(
            Message::decode(&bytes),
            Ok(Message::QuestListRemoveCommand(Default::default()))
        );
    }

    #[test]
    fn a_string_too_long_is_cut_on_a_character() {
        // 'ä' is two bytes, so byte 32767 falls inside one.
        let long = "ä".repeat(20_000);
        let message = Message::LoginRequest(LoginRequest {
            sessionID: long.clone(),
            ..Default::default()
        });
        match Message::decode(&message.encode()).unwrap() {
            Message::LoginRequest(got) => {
                assert_eq!(got.sessionID.len(), 32_766);
                assert!(long.starts_with(&got.sessionID));
            }
            other => panic!("decoded as {}", other.name()),
        }
    }

    #[test]
    fn everything_round_trips() {
        for message in Message::defaults() {
            let bytes = message.encode();
            let decoded =
                Message::decode(&bytes).unwrap_or_else(|e| panic!("{}: {e}", message.name()));
            assert_eq!(decoded, message);
        }
    }

    #[test]
    fn the_first_frame_has_a_four_byte_length() {
        let mut encoder = FrameEncoder::default();
        let version = Message::VersionRequest(VersionRequest {
            version: PROTOCOL_HASH.to_owned(),
        });
        let first = encoder.frame(&version);
        let body = version.encode();
        assert_eq!(&first[..4], &(body.len() as u32).to_be_bytes());
        assert_eq!(first[0], 0);
        assert_eq!(&first[4..], body);

        let second = encoder.frame(&Message::KeepAlive(KeepAlive { MouseClick: true }));
        let body = Message::KeepAlive(KeepAlive { MouseClick: true }).encode();
        assert_eq!(&second[..3], &(body.len() as u32).to_be_bytes()[1..]);
    }

    #[test]
    fn the_handshake_is_the_bytes_the_client_sends() {
        let version = Message::VersionRequest(VersionRequest {
            version: PROTOCOL_HASH.to_owned(),
        });
        let mut expected = VersionRequest::ID.to_be_bytes().to_vec();
        expected.extend_from_slice(&[0x00, 0x20]); // 32-byte string
        expected.extend_from_slice(PROTOCOL_HASH.as_bytes());
        assert_eq!(version.encode(), expected);
    }

    #[test]
    fn login_fields_are_rotated_as_the_client_does() {
        let login = LoginRequest {
            userID: 1,
            factionID: 1,
            sessionID: "sid".into(),
            version: PROTOCOL_HASH.into(),
            instanceId: 1,
            isMiniClient: true,
        };
        let bytes = Message::LoginRequest(login.clone()).encode();
        let rotated = |field| rotation("LoginRequest", field);
        assert_eq!(&bytes[..2], &LoginRequest::ID.to_be_bytes());
        assert_eq!(
            &bytes[2..6],
            &1i32.rotate_left(rotated("userID")).to_be_bytes()
        );
        assert_eq!(
            &bytes[6..8],
            &1i16.rotate_left(rotated("factionID")).to_be_bytes()
        );
        assert_eq!(&bytes[8..13], b"\x00\x03sid"); // sessionID
        assert_eq!(&bytes[13..15], 32u16.to_be_bytes()); // version length
        let rest = &bytes[15 + 32..];
        assert_eq!(
            &rest[..4],
            &1i32.rotate_left(rotated("instanceId")).to_be_bytes()
        );
        assert_eq!(rest[4], 1); // isMiniClient

        assert_eq!(Message::decode(&bytes), Ok(Message::LoginRequest(login)));
    }

    #[test]
    fn a_subclass_writes_its_parent_id_first() {
        // AddOreCommand extends AddMapEntityCommand, so its body starts with the parent's id.
        let bytes = Message::AddOreCommand(AddOreCommand::default()).encode();
        assert_eq!(&bytes[..2], &AddOreCommand::ID.to_be_bytes());
        assert_eq!(&bytes[2..4], &AddMapEntityCommand::ID.to_be_bytes());
    }

    #[test]
    fn a_list_counts_and_a_module_can_be_absent() {
        let info = AmmunitionPrizeInfoCommand {
            ammunitionPrizeItemList: vec![Some(Box::new(AmmunitionPrizeItem::default()))],
        };
        let bytes = Message::AmmunitionPrizeInfoCommand(info.clone()).encode();
        assert_eq!(bytes[2], 1); // one element
        assert_eq!(
            Message::decode(&bytes),
            Ok(Message::AmmunitionPrizeInfoCommand(info))
        );

        let empty = AmmunitionPrizeInfoCommand {
            ammunitionPrizeItemList: vec![],
        };
        assert_eq!(
            Message::AmmunitionPrizeInfoCommand(empty.clone()).encode()[2],
            0
        );
        assert_eq!(
            Message::decode(&Message::AmmunitionPrizeInfoCommand(empty.clone()).encode()),
            Ok(Message::AmmunitionPrizeInfoCommand(empty))
        );
    }

    #[test]
    fn guards_catch_broken_bodies() {
        // Truncated in the middle of a field: VersionRequest starts with a string length.
        let id = VersionRequest::ID.to_be_bytes();
        assert_eq!(Message::decode(&id), Err(Error::UnexpectedEnd { want: 2 }));
        assert_eq!(
            Message::decode(&[id[0], id[1], 0x00]),
            Err(Error::UnexpectedEnd { want: 2 })
        );
        // Unknown id: the highest no message has.
        let unknown = (0..=u16::MAX)
            .rev()
            .find(|id| Message::defaults().all(|m| m.id() != *id))
            .unwrap();
        assert_eq!(
            Message::decode(&unknown.to_be_bytes()),
            Err(Error::UnknownId(unknown))
        );
        // Bytes left over.
        let mut long = Message::KeepAlive(KeepAlive::default()).encode();
        long.push(0);
        assert_eq!(Message::decode(&long), Err(Error::Leftover(1)));
        // Too short for an id.
        assert_eq!(
            Message::decode(&[0x00]),
            Err(Error::UnexpectedEnd { want: 2 })
        );
    }

    #[test]
    fn frames_split_and_keep_partials() {
        let mut frames = FrameEncoder::following();
        let a = frames.frame(&Message::KeepAlive(KeepAlive { MouseClick: false }));
        let b = frames.frame(&Message::KeepAlive(KeepAlive { MouseClick: true }));

        let mut decoder = FrameDecoder::default();
        decoder.push(&a[..2]);
        assert_eq!(decoder.next_message(), Ok(None));
        decoder.push(&[a[2..].as_ref(), &b[..4]].concat());
        assert_eq!(
            decoder.next_message(),
            Ok(Some(Message::KeepAlive(KeepAlive { MouseClick: false })))
        );
        assert_eq!(decoder.next_message(), Ok(None));
        decoder.push(&b[4..]);
        assert_eq!(
            decoder.next_message(),
            Ok(Some(Message::KeepAlive(KeepAlive { MouseClick: true })))
        );
        assert_eq!(decoder.next_message(), Ok(None));
    }

    #[test]
    fn a_zero_frame_length_is_rejected() {
        let mut decoder = FrameDecoder::default();
        decoder.push(&[0, 0, 0]);
        assert_eq!(decoder.next_body(), Err(Error::BadFrameLength(0)));
    }
}
