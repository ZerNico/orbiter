//! Framing: every frame is a big-endian length and then a message body.
//!
//! The game server always uses a 3-byte length. Our side uses a 4-byte length for its very first
//! frame and 3 bytes after that, which is what the official client does. Once compression is
//! offered, a server frame may be an envelope of several (see [`crate::compression`]); the
//! decoder hands out the message bodies inside.

use std::collections::VecDeque;

use crate::{Error, Message, Result, compression};

/// The longest frame the game server sends (`u16::MAX` is too small, a busy zone sends more).
pub const MAX_FRAME: usize = 8_000_000;

/// Splits a byte stream into frames, keeping a partial one for later.
#[derive(Default)]
pub struct FrameDecoder {
    buf: Vec<u8>,
    /// Where the next frame starts; what's before it is handed out already.
    start: usize,
    /// The login offered compression, so envelopes may come.
    compressed: bool,
    /// Bodies from an envelope not handed out yet.
    unpacked: VecDeque<Vec<u8>>,
}

impl FrameDecoder {
    /// Adds bytes from the socket.
    pub fn push(&mut self, bytes: &[u8]) {
        self.buf_mut().extend_from_slice(bytes);
    }

    /// The buffer to read the socket straight into.
    pub fn buf_mut(&mut self) -> &mut Vec<u8> {
        // Drop what's handed out, once per read rather than once per frame.
        self.buf.drain(..self.start);
        self.start = 0;
        &mut self.buf
    }

    /// Unpacks envelopes from now on: the login offered [`compression::CAPABILITY`].
    pub fn offer_compression(&mut self) {
        self.compressed = true;
    }

    /// The next message body, if a complete one is there.
    pub fn next_body(&mut self) -> Result<Option<Vec<u8>>> {
        if let Some(body) = self.unpacked.pop_front() {
            return Ok(Some(body));
        }
        let Some(frame) = self.next_frame()? else {
            return Ok(None);
        };
        self.unpacked = compression::unpack(frame, self.compressed)?.into();
        Ok(self.unpacked.pop_front())
    }

    /// The next complete frame as it came, if there is one.
    fn next_frame(&mut self) -> Result<Option<Vec<u8>>> {
        let rest = &self.buf[self.start..];
        if rest.len() < 3 {
            return Ok(None);
        }
        let len = len3(rest);
        if len == 0 || len > MAX_FRAME {
            return Err(Error::BadFrameLength(len));
        }
        if rest.len() < 3 + len {
            return Ok(None);
        }
        let frame = rest[3..3 + len].to_vec();
        self.start += 3 + len;
        Ok(Some(frame))
    }

    /// The next complete message, decoded.
    pub fn next_message(&mut self) -> Result<Option<Message>> {
        match self.next_body()? {
            None => Ok(None),
            Some(payload) => Ok(Some(Message::decode(&payload)?)),
        }
    }
}

/// Writes frames, remembering that the first one has a 4-byte length.
pub struct FrameEncoder {
    first: bool,
}

impl Default for FrameEncoder {
    fn default() -> Self {
        Self { first: true }
    }
}

impl FrameEncoder {
    /// An encoder whose first frame is already written, i.e. for a server that always uses a
    /// 3-byte length.
    pub fn following() -> Self {
        Self { first: false }
    }

    /// The frame for `message`, length included.
    pub fn frame(&mut self, message: &Message) -> Vec<u8> {
        let body = message.encode();
        let mut out = Vec::with_capacity(body.len() + 4);
        if std::mem::take(&mut self.first) {
            // A zero byte instead of the length's top one; the client always sends 0 there.
            out.push(0);
        }
        put_len3(&mut out, body.len());
        out.extend_from_slice(&body);
        out
    }
}

/// The 3-byte big-endian length at the start of `bytes` (at least 3 of them).
pub(crate) fn len3(bytes: &[u8]) -> usize {
    u32::from_be_bytes([0, bytes[0], bytes[1], bytes[2]]) as usize
}

/// Writes `len` as a 3-byte big-endian length.
pub(crate) fn put_len3(out: &mut Vec<u8>, len: usize) {
    out.extend_from_slice(&(len as u32).to_be_bytes()[1..]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hands_out_each_body_of_an_envelope() {
        let keepalive = Message::KeepAlive(Default::default()).encode();
        let envelope =
            compression::envelope(b"DOB3", &compression::framed(&[keepalive.as_slice(); 2]));

        let mut server = FrameEncoder::following();
        let mut stream = compression::framed(&[&envelope]);
        stream.extend_from_slice(&server.frame(&Message::KeepAlive(Default::default())));

        let mut decoder = FrameDecoder::default();
        decoder.push(&stream);
        assert_eq!(decoder.next_body(), Err(Error::BadEnvelope), "not offered");

        let mut decoder = FrameDecoder::default();
        decoder.offer_compression();
        decoder.push(&stream);
        for _ in 0..3 {
            assert!(matches!(
                decoder.next_message(),
                Ok(Some(Message::KeepAlive(_)))
            ));
        }
        assert_eq!(decoder.next_body(), Ok(None));
    }

    /// A clan record of a full clan: some 80 KB of members, as one message.
    fn big_record() -> Message {
        use crate::{ClanAllInfoCommand, ClanMemberInfoCommand, LoginInitClanCommand};
        let members = (0..800)
            .map(|i| {
                Some(Box::new(ClanMemberInfoCommand {
                    name: format!("pilot number {i} of the clan"),
                    mapName: format!("{}-{}", i % 5, i % 8),
                    insertDate: "2026-12-05 21:01:01.0".into(),
                    userId: 170_000_000 + i,
                    ep: 1_000_000 * i64::from(i),
                    ..Default::default()
                }))
            })
            .collect();
        Message::LoginInitClanCommand(LoginInitClanCommand {
            clanAllInfoCommand: Some(Box::new(ClanAllInfoCommand {
                clanMemberInfoCommandList: members,
                ..Default::default()
            })),
        })
    }

    #[test]
    fn a_large_message_split_across_reads_comes_with_its_last_byte() {
        let record = big_record();
        let body = record.encode();
        assert!(body.len() > 60_000, "{}", body.len());
        let keepalive = Message::KeepAlive(Default::default()).encode();
        // As the server sends it: compressed with a keepalive after it, and plain after one.
        let envelope = compression::envelope(
            b"DOB3",
            &compression::framed(&[body.as_slice(), keepalive.as_slice()]),
        );
        for (stream, compressed) in [
            (compression::framed(&[&envelope]), true),
            (compression::framed(&[&keepalive, &body]), false),
        ] {
            // Socket reads of a TCP segment each, and of a byte each near the end.
            let last = stream.len() - 1;
            let mut decoder = FrameDecoder::default();
            decoder.offer_compression();
            let (mut at, mut first) = (0, !compressed);
            while at < last {
                let to = (at + 1_448).min(last);
                decoder.push(&stream[at..to]);
                at = to;
                if std::mem::take(&mut first) {
                    assert!(matches!(
                        decoder.next_message(),
                        Ok(Some(Message::KeepAlive(_)))
                    ));
                }
                assert_eq!(decoder.next_body(), Ok(None), "early at {at}");
            }
            decoder.push(&stream[last..]);
            assert_eq!(decoder.next_message(), Ok(Some(record.clone())));
            if compressed {
                assert!(matches!(
                    decoder.next_message(),
                    Ok(Some(Message::KeepAlive(_)))
                ));
            }
            assert_eq!(decoder.next_body(), Ok(None));
        }
    }
}
