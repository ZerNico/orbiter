//! Reading and writing the field values in a message body.
//!
//! The format, as the client's own `read()` and `write()` do it:
//!
//! - numbers are big-endian; `i64` fields travel as an `f64`
//! - an `iN/k` field is bit-rotated: written rotated left by `k`, read rotated right by `k`
//! - strings are a `u16` length and then UTF-8 bytes
//! - a bool is one byte, `0` or `1`
//! - a list is a count and the elements: `List:` counts with a `u8`, `List2:` with an `i16` (the
//!   client reads it signed, so a negative count is an empty list)
//! - a field holding a class is a `u16` class id (`0` is absent) and then the body

use crate::{Error, Result};

/// Most nesting a message may have; a hostile frame can't then recurse without end.
const MAX_DEPTH: u32 = 64;

/// A message body cursor.
pub struct Cursor<'a> {
    buf: &'a [u8],
    pos: usize,
    depth: u32,
}

impl<'a> Cursor<'a> {
    pub fn new(buf: &'a [u8]) -> Self {
        Self {
            buf,
            pos: 0,
            depth: 0,
        }
    }

    /// Bytes not read yet.
    pub fn remaining(&self) -> usize {
        self.buf.len() - self.pos
    }

    fn take(&mut self, n: usize) -> Result<&'a [u8]> {
        if self.remaining() < n {
            return Err(Error::UnexpectedEnd { want: n });
        }
        let bytes = &self.buf[self.pos..self.pos + n];
        self.pos += n;
        Ok(bytes)
    }

    fn array<const N: usize>(&mut self) -> Result<[u8; N]> {
        let mut out = [0; N];
        out.copy_from_slice(self.take(N)?);
        Ok(out)
    }

    /// One level deeper, at most [`MAX_DEPTH`] levels.
    pub fn enter(&mut self) -> Result<()> {
        self.depth += 1;
        if self.depth > MAX_DEPTH {
            return Err(Error::TooDeep);
        }
        Ok(())
    }

    pub fn leave(&mut self) {
        self.depth -= 1;
    }

    /// The `u16` at `expected`, so a body that starts with the wrong id is caught.
    pub fn expect(&mut self, expected: u16, what: &'static str) -> Result<()> {
        let found = self.u16()?;
        if found != expected {
            return Err(Error::WrongId {
                expected,
                found,
                what,
            });
        }
        Ok(())
    }

    pub fn u8(&mut self) -> Result<u8> {
        Ok(self.take(1)?[0])
    }

    pub fn i8(&mut self) -> Result<i8> {
        Ok(self.u8()? as i8)
    }

    pub fn u16(&mut self) -> Result<u16> {
        Ok(u16::from_be_bytes(self.array()?))
    }

    pub fn i16(&mut self) -> Result<i16> {
        Ok(self.u16()? as i16)
    }

    pub fn u32(&mut self) -> Result<u32> {
        Ok(u32::from_be_bytes(self.array()?))
    }

    pub fn i32(&mut self) -> Result<i32> {
        Ok(self.u32()? as i32)
    }

    /// An `i64` field, which travels as an `f64`.
    pub fn i64(&mut self) -> Result<i64> {
        Ok(self.f64()? as i64)
    }

    pub fn f32(&mut self) -> Result<f32> {
        Ok(f32::from_be_bytes(self.array()?))
    }

    pub fn f64(&mut self) -> Result<f64> {
        Ok(f64::from_be_bytes(self.array()?))
    }

    pub fn i8_rot(&mut self, bits: u32) -> Result<i8> {
        Ok(self.u8()?.rotate_right(bits) as i8)
    }

    pub fn i16_rot(&mut self, bits: u32) -> Result<i16> {
        Ok(self.u16()?.rotate_right(bits) as i16)
    }

    pub fn i32_rot(&mut self, bits: u32) -> Result<i32> {
        Ok(self.u32()?.rotate_right(bits) as i32)
    }

    pub fn bool(&mut self) -> Result<bool> {
        Ok(self.u8()? != 0)
    }

    pub fn string(&mut self) -> Result<String> {
        let len = self.u16()? as usize;
        let bytes = self.take(len)?;
        String::from_utf8(bytes.to_vec()).map_err(|_| Error::Utf8)
    }

    pub fn count1(&mut self) -> Result<usize> {
        Ok(self.u8()? as usize)
    }

    pub fn count2(&mut self) -> Result<usize> {
        Ok(self.i16()?.max(0) as usize)
    }
}

/// A message body writer.
#[derive(Default)]
pub struct Writer {
    buf: Vec<u8>,
}

impl Writer {
    pub fn into_vec(self) -> Vec<u8> {
        self.buf
    }

    pub fn u8(&mut self, value: u8) {
        self.buf.push(value);
    }

    pub fn i8(&mut self, value: i8) {
        self.u8(value as u8);
    }

    pub fn u16(&mut self, value: u16) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    pub fn i16(&mut self, value: i16) {
        self.u16(value as u16);
    }

    pub fn u32(&mut self, value: u32) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    pub fn i32(&mut self, value: i32) {
        self.u32(value as u32);
    }

    pub fn i64(&mut self, value: i64) {
        self.f64(value as f64);
    }

    pub fn f32(&mut self, value: f32) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    pub fn f64(&mut self, value: f64) {
        self.buf.extend_from_slice(&value.to_be_bytes());
    }

    pub fn i8_rot(&mut self, value: i8, bits: u32) {
        self.u8((value as u8).rotate_left(bits));
    }

    pub fn i16_rot(&mut self, value: i16, bits: u32) {
        self.u16((value as u16).rotate_left(bits));
    }

    pub fn i32_rot(&mut self, value: i32, bits: u32) {
        self.u32((value as u32).rotate_left(bits));
    }

    pub fn bool(&mut self, value: bool) {
        self.u8(u8::from(value));
    }

    pub fn string(&mut self, value: &str) {
        // The client reads the length as a signed short, so longer strings break its reader.
        // Cut on a character boundary so what's sent stays valid UTF-8.
        let bytes = &value.as_bytes()[..value.floor_char_boundary(i16::MAX as usize)];
        self.u16(bytes.len() as u16);
        self.buf.extend_from_slice(bytes);
    }

    /// Writes a list's count, capped to what fits; returns how many items to write.
    pub fn count1(&mut self, n: usize) -> usize {
        let n = n.min(u8::MAX as usize);
        self.u8(n as u8);
        n
    }

    /// Like [`Writer::count1`], for two-byte counts, which the client reads signed.
    pub fn count2(&mut self, n: usize) -> usize {
        let n = n.min(i16::MAX as usize);
        self.u16(n as u16);
        n
    }
}

/// A message class, as the generated types implement it.
pub trait ModuleBody: Sized {
    /// The class id.
    const ID: u16;

    fn encode_body(&self, w: &mut Writer);
    fn decode_body(c: &mut Cursor<'_>) -> Result<Self>;

    /// The value's id and then its body.
    fn encode_module(&self, w: &mut Writer) {
        w.u16(Self::ID);
        self.encode_body(w);
    }

    /// An optional value: an id (`0` is absent) and then optionally the body.
    fn decode(c: &mut Cursor<'_>) -> Result<Option<Box<Self>>> {
        let id = c.u16()?;
        if id == 0 {
            return Ok(None);
        }
        if id != Self::ID {
            return Err(Error::WrongId {
                expected: Self::ID,
                found: id,
                what: "module",
            });
        }
        Ok(Some(Box::new(Self::decode_body(c)?)))
    }
}

/// Writes a class field, which is absent when `None`.
pub fn write_module<T: ModuleBody>(value: Option<&T>, w: &mut Writer) {
    match value {
        None => w.u16(0),
        Some(value) => value.encode_module(w),
    }
}
