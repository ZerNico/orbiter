//! Downstream compression, as the client's `DownstreamCompression` decodes it.
//!
//! The client always offers [`CAPABILITY`] as its `LoginRequest.version`; from then on a frame body
//! from the server may be an envelope instead of a message:
//!
//! ```text
//! FF FF | magic u32 | raw length u32 | CRC-32 of the raw bytes u32 | LZ4 block   (big-endian)
//! ```
//!
//! - `DOB3`: the raw bytes are frames again, each a 3-byte length and a message body.
//! - `DOL4` (older servers): the raw bytes are one message body.
//!
//! Any body not starting with `FF FF` is a plain message (no message id is `0xFFFF`).

use crate::frame::len3;
use crate::{Error, Result};

/// What the client sends as `LoginRequest.version` to have the server compress.
pub const CAPABILITY: &str = "do-lz4-block-v3";

const ENVELOPE: [u8; 2] = [0xff, 0xff];
const BLOCK_MAGIC: u32 = u32::from_be_bytes(*b"DOB3");
const LEGACY_MAGIC: u32 = u32::from_be_bytes(*b"DOL4");
const HEADER_BYTES: usize = 14;
/// The most raw bytes the client unpacks one envelope to.
const MAX_RAW_BYTES: usize = 3 * 1024 * 1024;
/// LZ4 can't expand more than this, so a raw length beyond it is a lie.
const MAX_RATIO: usize = 64;

/// The message bodies a frame body carries: itself, or what its envelope unpacks to. Envelopes
/// count only when compression was offered.
pub fn unpack(body: Vec<u8>, offered: bool) -> Result<Vec<Vec<u8>>> {
    if !body.starts_with(&ENVELOPE) {
        return Ok(vec![body]);
    }
    let bad = Error::BadEnvelope;
    if !offered || body.len() < 6 {
        return Err(bad);
    }
    match be32(&body, 2) {
        BLOCK_MAGIC => {
            let raw = inflate(&body, 5)?;
            let mut bodies = Vec::new();
            let mut at = 0;
            while at < raw.len() {
                let len = raw.get(at..at + 3).map(len3).ok_or(bad.clone())?;
                at += 3;
                let inner = raw.get(at..at + len).ok_or(bad.clone())?;
                if len < 2 || inner.starts_with(&ENVELOPE) {
                    return Err(bad);
                }
                bodies.push(inner.to_vec());
                at += len;
            }
            if bodies.is_empty() {
                return Err(bad);
            }
            Ok(bodies)
        }
        LEGACY_MAGIC => Ok(vec![inflate(&body, 2)?]),
        _ => Err(bad),
    }
}

/// The checked raw bytes of an envelope, at least `min` of them.
fn inflate(envelope: &[u8], min: usize) -> Result<Vec<u8>> {
    if envelope.len() <= HEADER_BYTES {
        return Err(Error::BadEnvelope);
    }
    let raw_len = be32(envelope, 6) as usize;
    let block = &envelope[HEADER_BYTES..];
    if raw_len < min || raw_len > MAX_RAW_BYTES || raw_len > block.len() * MAX_RATIO {
        return Err(Error::BadEnvelope);
    }
    let raw = lz4_flex::block::decompress(block, raw_len).map_err(|_| Error::BadEnvelope)?;
    if raw.len() != raw_len || crc32fast::hash(&raw) != be32(envelope, 10) {
        return Err(Error::BadEnvelope);
    }
    Ok(raw)
}

fn be32(bytes: &[u8], at: usize) -> u32 {
    u32::from_be_bytes(bytes[at..at + 4].try_into().expect("four bytes"))
}

/// An envelope as the server builds one.
#[cfg(test)]
pub(crate) fn envelope(magic: &[u8; 4], raw: &[u8]) -> Vec<u8> {
    let mut out = ENVELOPE.to_vec();
    out.extend_from_slice(magic);
    out.extend_from_slice(&(raw.len() as u32).to_be_bytes());
    out.extend_from_slice(&crc32fast::hash(raw).to_be_bytes());
    out.extend_from_slice(&lz4_flex::block::compress(raw));
    out
}

/// `bodies` as frames, each after its 3-byte length.
#[cfg(test)]
pub(crate) fn framed(bodies: &[&[u8]]) -> Vec<u8> {
    let mut out = Vec::new();
    for body in bodies {
        crate::frame::put_len3(&mut out, body.len());
        out.extend_from_slice(body);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_plain_body_is_itself() {
        assert_eq!(unpack(vec![0, 1, 2], false), Ok(vec![vec![0, 1, 2]]));
        assert_eq!(unpack(vec![0, 1, 2], true), Ok(vec![vec![0, 1, 2]]));
    }

    #[test]
    fn a_block_envelope_holds_frames() {
        let one = [0u8, 7, 1, 1, 1, 1, 1, 1, 1, 1];
        let two = [0u8, 9];
        let env = envelope(b"DOB3", &framed(&[&one, &two, &one]));
        assert_eq!(
            unpack(env, true),
            Ok(vec![one.to_vec(), two.to_vec(), one.to_vec()])
        );
    }

    #[test]
    fn a_legacy_envelope_holds_one_body() {
        let body = b"\x00\x2aabcabcabcabcabc".to_vec();
        assert_eq!(unpack(envelope(b"DOL4", &body), true), Ok(vec![body]));
    }

    #[test]
    fn a_broken_envelope_is_refused() {
        let raw = framed(&[&[0, 7, 1, 2, 3]]);
        let good = envelope(b"DOB3", &raw);
        // Not offered, so the server mustn't send one.
        assert_eq!(unpack(good.clone(), false), Err(Error::BadEnvelope));
        // A wrong checksum, magic, length; a frame running past the end; a nested envelope.
        let mut crc = good.clone();
        crc[13] ^= 1;
        let mut magic = good.clone();
        magic[5] = b'X';
        let mut length = good.clone();
        length[9] += 1;
        let mut short = raw.clone();
        short[2] += 1;
        for env in [
            crc,
            magic,
            length,
            envelope(b"DOB3", &short),
            envelope(b"DOB3", &framed(&[&[0xff, 0xff, 0]])),
            envelope(b"DOB3", &framed(&[&[0]])),
            good[..HEADER_BYTES].to_vec(),
        ] {
            assert_eq!(unpack(env, true), Err(Error::BadEnvelope));
        }
    }
}
