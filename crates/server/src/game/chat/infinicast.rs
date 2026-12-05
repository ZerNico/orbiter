//! Infinicast, the chat server's protocol.
//!
//! A plain TCP socket. The client writes `0x2A 0x01`; the server greets with `0x10`, an `i32`
//! length and that many bytes, which are skipped. From then on every frame is a type byte, an
//! `i32` length and the body: `0x53` a message, `0x11` a ping (an `i64` and an `i32`) which is
//! answered with the pong `0x12`, length 8 and the same `i64`. Other frames are skipped.
//!
//! A message is an object: an `i32` count, then each field's name (an `i32` length and UTF-8)
//! and its value, a tag byte and the value's bytes, all big-endian.

use std::io;

/// A frame's type byte.
pub const MESSAGE: u8 = 0x53;
pub const PING: u8 = 0x11;
pub const PONG: u8 = 0x12;
/// The server's greeting.
pub const GREETING: u8 = 0x10;
/// What the client writes first.
pub const HELLO: [u8; 2] = [0x2A, 0x01];
/// Frames skipped without a word.
pub const QUIET: [u8; 4] = [0x10, 0x12, 0x50, 0x61];
/// A frame's body no bigger than this (a sanity bound; chat messages are small).
pub const MAX_FRAME: usize = 16 << 20;

/// A message's `t`: what it is.
pub mod kind {
    /// A request's answer.
    pub const RESPONSE: i32 = 2;
    /// The client's hello and the server's welcome with the endpoint.
    pub const INIT: i32 = 3;
    /// A message on a path.
    pub const MESSAGE: i32 = 8;
    /// Listening on a path.
    pub const LISTEN: i32 = 15;
    /// The server stopped a listen.
    pub const LISTEN_TERMINATE: i32 = 43;
}

/// A value of a message's field.
#[derive(Debug, Clone, PartialEq)]
pub enum Value {
    Null,
    Bool(bool),
    List(Vec<Value>),
    Int(i32),
    Object(Obj),
    Str(String),
    Byte(i8),
    Long(i64),
    Float(f32),
    Double(f64),
}

/// A message: its fields in order.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct Obj(pub Vec<(String, Value)>);

impl Obj {
    pub fn new() -> Self {
        Self::default()
    }

    /// With `key` set to `value`, in place if it's there.
    pub fn with(mut self, key: &str, value: impl Into<Value>) -> Self {
        let value = value.into();
        match self.0.iter_mut().find(|(k, _)| k == key) {
            Some((_, v)) => *v = value,
            None => self.0.push((key.to_owned(), value)),
        }
        self
    }

    pub fn get(&self, key: &str) -> Option<&Value> {
        self.0.iter().find(|(k, _)| k == key).map(|(_, v)| v)
    }

    pub fn str(&self, key: &str) -> Option<&str> {
        match self.get(key) {
            Some(Value::Str(s)) => Some(s),
            _ => None,
        }
    }

    /// A number as an `i64`, of whichever width.
    pub fn long(&self, key: &str) -> Option<i64> {
        match self.get(key)? {
            Value::Int(n) => Some(i64::from(*n)),
            Value::Long(n) => Some(*n),
            Value::Byte(n) => Some(i64::from(*n)),
            Value::Float(n) => Some(*n as i64),
            Value::Double(n) => Some(*n as i64),
            _ => None,
        }
    }

    pub fn int(&self, key: &str) -> Option<i32> {
        self.long(key).map(|n| n as i32)
    }

    pub fn bool(&self, key: &str) -> Option<bool> {
        match self.get(key) {
            Some(Value::Bool(b)) => Some(*b),
            _ => None,
        }
    }

    pub fn obj(&self, key: &str) -> Option<&Obj> {
        match self.get(key) {
            Some(Value::Object(o)) => Some(o),
            _ => None,
        }
    }

    pub fn list(&self, key: &str) -> &[Value] {
        match self.get(key) {
            Some(Value::List(l)) => l,
            _ => &[],
        }
    }

    pub fn encode(&self) -> Vec<u8> {
        let mut out = Vec::new();
        write_obj(&mut out, self);
        out
    }

    pub fn decode(bytes: &[u8]) -> io::Result<Obj> {
        let mut r = Reader(bytes);
        Ok(read_obj(&mut r)?.unwrap_or_default())
    }
}

impl From<&str> for Value {
    fn from(s: &str) -> Self {
        Value::Str(s.to_owned())
    }
}
impl From<String> for Value {
    fn from(s: String) -> Self {
        Value::Str(s)
    }
}
impl From<i32> for Value {
    fn from(n: i32) -> Self {
        Value::Int(n)
    }
}
impl From<bool> for Value {
    fn from(b: bool) -> Self {
        Value::Bool(b)
    }
}
impl From<Obj> for Value {
    fn from(o: Obj) -> Self {
        Value::Object(o)
    }
}

fn write_str(out: &mut Vec<u8>, s: &str) {
    out.extend_from_slice(&(s.len() as i32).to_be_bytes());
    out.extend_from_slice(s.as_bytes());
}

fn write_obj(out: &mut Vec<u8>, obj: &Obj) {
    out.extend_from_slice(&(obj.0.len() as i32).to_be_bytes());
    for (key, value) in &obj.0 {
        write_str(out, key);
        write_value(out, value);
    }
}

/// A value with its tag: 0 null, 1 bool (1 false, 2 true), 2 list, 3 int, 4 object, 5 string,
/// 6 byte, 7 long, 8 float, 9 double.
fn write_value(out: &mut Vec<u8>, value: &Value) {
    match value {
        Value::Null => out.push(0),
        Value::Bool(b) => out.extend_from_slice(&[1, if *b { 2 } else { 1 }]),
        Value::List(list) => {
            out.push(2);
            out.extend_from_slice(&(list.len() as i32).to_be_bytes());
            for v in list {
                write_value(out, v);
            }
        }
        Value::Int(n) => {
            out.push(3);
            out.extend_from_slice(&n.to_be_bytes());
        }
        Value::Object(o) => {
            out.push(4);
            write_obj(out, o);
        }
        Value::Str(s) => {
            out.push(5);
            write_str(out, s);
        }
        Value::Byte(n) => out.extend_from_slice(&[6, *n as u8]),
        Value::Long(n) => {
            out.push(7);
            out.extend_from_slice(&n.to_be_bytes());
        }
        Value::Float(n) => {
            out.push(8);
            out.extend_from_slice(&n.to_be_bytes());
        }
        Value::Double(n) => {
            out.push(9);
            out.extend_from_slice(&n.to_be_bytes());
        }
    }
}

struct Reader<'a>(&'a [u8]);

impl Reader<'_> {
    fn take<const N: usize>(&mut self) -> io::Result<[u8; N]> {
        let (head, rest) = self.0.split_first_chunk::<N>().ok_or_else(short)?;
        self.0 = rest;
        Ok(*head)
    }

    fn bytes(&mut self, n: usize) -> io::Result<&[u8]> {
        if n > self.0.len() {
            return Err(short());
        }
        let (head, rest) = self.0.split_at(n);
        self.0 = rest;
        Ok(head)
    }

    fn int(&mut self) -> io::Result<i32> {
        Ok(i32::from_be_bytes(self.take()?))
    }
}

fn short() -> io::Error {
    io::Error::new(io::ErrorKind::UnexpectedEof, "message cut short")
}

/// A string; a negative length is none.
fn read_str(r: &mut Reader) -> io::Result<Option<String>> {
    let n = r.int()?;
    if n < 0 {
        return Ok(None);
    }
    Ok(Some(
        String::from_utf8_lossy(r.bytes(n as usize)?).into_owned(),
    ))
}

/// An object; a negative count is none.
fn read_obj(r: &mut Reader) -> io::Result<Option<Obj>> {
    let n = r.int()?;
    if n < 0 {
        return Ok(None);
    }
    let mut obj = Obj::new();
    for _ in 0..n {
        let key = read_str(r)?.unwrap_or_default();
        let value = read_value(r)?;
        // A null field is left out.
        if value != Value::Null {
            obj.0.push((key, value));
        }
    }
    Ok(Some(obj))
}

fn read_value(r: &mut Reader) -> io::Result<Value> {
    let [tag] = r.take()?;
    Ok(match tag {
        0 => Value::Null,
        1 => match r.take::<1>()?[0] {
            0 => Value::Null,
            b => Value::Bool(b == 2),
        },
        2 => {
            let n = r.int()?;
            if n < 0 {
                return Ok(Value::Null);
            }
            let mut list = Vec::with_capacity((n as usize).min(1024));
            for _ in 0..n {
                list.push(read_value(r)?);
            }
            Value::List(list)
        }
        3 => Value::Int(r.int()?),
        4 => read_obj(r)?.map_or(Value::Null, Value::Object),
        5 => read_str(r)?.map_or(Value::Null, Value::Str),
        6 => Value::Byte(r.take::<1>()?[0] as i8),
        7 => Value::Long(i64::from_be_bytes(r.take()?)),
        8 => Value::Float(f32::from_be_bytes(r.take()?)),
        9 => Value::Double(f64::from_be_bytes(r.take()?)),
        t => {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                format!("Unknown type tag: 0x{t:x}"),
            ));
        }
    })
}

/// A message frame: `0x53`, the length, the encoded message.
pub fn frame(message: &Obj) -> Vec<u8> {
    let body = message.encode();
    let mut out = Vec::with_capacity(body.len() + 5);
    out.push(MESSAGE);
    out.extend_from_slice(&(body.len() as i32).to_be_bytes());
    out.extend_from_slice(&body);
    out
}

/// The pong to a ping's body (its `i64` first), if the body holds one.
pub fn pong(ping: &[u8]) -> Option<Vec<u8>> {
    let stamp: [u8; 8] = ping.get(..8)?.try_into().ok()?;
    let mut out = vec![PONG];
    out.extend_from_slice(&8i32.to_be_bytes());
    out.extend_from_slice(&stamp);
    Some(out)
}

/// The client's hello once greeted: its version, in `space` as
/// `role`.
pub fn hello(space: &str, role: &str) -> Obj {
    Obj::new()
        .with("data", Obj::new().with("version", "v1.04.02jv"))
        .with("t", kind::INIT)
        .with("role", role)
        .with("space", space)
}

/// A listen on `path`: for messages, with a termination handler unless it's one of the
/// endpoint's own paths.
pub fn listen(path: &str, request: i32, terminating: bool) -> Obj {
    let mut m = Obj::new().with("path", path);
    if terminating {
        m = m.with("data", Obj::new().with("terminationHandler", true));
    }
    m.with("t", kind::LISTEN)
        .with("handlerType", "Message")
        .with("requestId", request)
}

/// A message to `path`.
pub fn message(path: &str, data: Obj, request: i32) -> Obj {
    Obj::new()
        .with("path", path)
        .with("data", data)
        .with("t", kind::MESSAGE)
        .with("requestId", request)
}

/// A request to `path`, its kind `t`.
pub fn request(path: &str, data: Obj, request: i32, t: i32) -> Obj {
    Obj::new()
        .with("path", path)
        .with("data", data)
        .with("requestId", request)
        .with("t", t)
}

/// An answer's error: its reason and words.
pub fn error_of(answer: &Obj) -> Option<(String, String)> {
    let error = answer.obj("error")?;
    Some((
        error.str("reason").unwrap_or("").to_owned(),
        error.str("error").unwrap_or("unknown error").to_owned(),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tag_round_trips() {
        let m = Obj::new()
            .with("s", "héllo")
            .with("i", -7)
            .with("b", true)
            .with("f", false)
            .with(
                "o",
                Obj::new().with("l", Value::List(vec![Value::Int(1), "x".into()])),
            )
            .with("y", Value::Byte(-2))
            .with("L", Value::Long(1_700_000_000_000))
            .with("F", Value::Float(1.5))
            .with("D", Value::Double(-2.25));
        assert_eq!(Obj::decode(&m.encode()).unwrap(), m);
    }

    #[test]
    fn encodes_as_the_java_client() {
        // {"t": 3, "ok": true}: count 2, then key, tag, value.
        let bytes = Obj::new().with("t", 3).with("ok", true).encode();
        assert_eq!(
            bytes,
            [
                0, 0, 0, 2, //
                0, 0, 0, 1, b't', 3, 0, 0, 0, 3, //
                0, 0, 0, 2, b'o', b'k', 1, 2,
            ]
        );
        assert_eq!(
            Obj::new().with("f", false).encode()[9..],
            [1, 1],
            "false is 1"
        );
    }

    #[test]
    fn nulls_are_left_out_and_bad_tags_refused() {
        let mut bytes = vec![0, 0, 0, 2];
        bytes.extend([0, 0, 0, 1, b'a', 0]); // a: null
        bytes.extend([0, 0, 0, 1, b'b', 5, 0xff, 0xff, 0xff, 0xff]); // b: string of length -1
        assert_eq!(Obj::decode(&bytes).unwrap(), Obj::new());
        let bad = [0, 0, 0, 1, 0, 0, 0, 1, b'a', 0x2a];
        let e = Obj::decode(&bad).unwrap_err();
        assert_eq!(e.to_string(), "Unknown type tag: 0x2a");
        assert!(Obj::decode(&[0, 0, 0, 1, 0, 0]).is_err(), "cut short");
    }

    #[test]
    fn frames_hello_listen_and_pong() {
        let f = frame(&Obj::new().with("t", 8));
        assert_eq!(f[0], MESSAGE);
        assert_eq!(
            i32::from_be_bytes(f[1..5].try_into().unwrap()) as usize,
            f.len() - 5
        );
        let hi = hello("achat", "chatter");
        assert_eq!(hi.obj("data").unwrap().str("version"), Some("v1.04.02jv"));
        assert_eq!(hi.int("t"), Some(3));
        assert_eq!(
            hi.0.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
            ["data", "t", "role", "space"]
        );
        let l = listen("/room/x/", 4, true);
        assert_eq!(l.int("t"), Some(15));
        assert_eq!(
            l.obj("data").unwrap().bool("terminationHandler"),
            Some(true)
        );
        assert!(
            listen("/~endpoints/e/serverStatus/", 1, false)
                .get("data")
                .is_none()
        );
        let mut ping = 1_234_567_890_123i64.to_be_bytes().to_vec();
        ping.extend(9i32.to_be_bytes());
        let p = pong(&ping).unwrap();
        assert_eq!(p[..5], [PONG, 0, 0, 0, 8]);
        assert_eq!(p[5..], 1_234_567_890_123i64.to_be_bytes());
        assert_eq!(pong(&[1, 2]), None);
    }

    #[test]
    fn reads_an_error() {
        let a = Obj::new().with(
            "error",
            Obj::new()
                .with("reason", "SendLimitReached")
                .with("error", "slow"),
        );
        assert_eq!(
            error_of(&a),
            Some(("SendLimitReached".into(), "slow".into()))
        );
        assert_eq!(error_of(&Obj::new()), None);
    }
}
