use std::fmt;

/// Something the bytes didn't match: the protocol, or the code, is off.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    /// The body ended before a field did.
    UnexpectedEnd { want: usize },
    /// An id no class has.
    UnknownId(u16),
    /// A class id where a different class belongs.
    WrongId {
        expected: u16,
        found: u16,
        what: &'static str,
    },
    /// An enum value the client never declared.
    UnknownValue { enum_name: &'static str, value: i16 },
    /// Bytes after the message that no field claimed.
    Leftover(usize),
    /// A string whose bytes aren't UTF-8.
    Utf8,
    /// Nesting deeper than a message can be.
    TooDeep,
    /// A frame length of zero or more than [`crate::frame::MAX_FRAME`].
    BadFrameLength(usize),
    /// A compressed frame that doesn't unpack, or one we didn't ask for.
    BadEnvelope,
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnexpectedEnd { want } => write!(f, "message ended, {want} more bytes needed"),
            Self::UnknownId(id) => write!(f, "unknown message id {id}"),
            Self::WrongId {
                expected,
                found,
                what,
            } => write!(f, "{what} id {found}, expected {expected}"),
            Self::UnknownValue { enum_name, value } => {
                write!(f, "{enum_name} has no value {value}")
            }
            Self::Leftover(n) => write!(f, "{n} bytes left after the message"),
            Self::Utf8 => write!(f, "string is not UTF-8"),
            Self::TooDeep => write!(f, "messages nested too deeply"),
            Self::BadFrameLength(n) => write!(f, "frame length {n}"),
            Self::BadEnvelope => write!(f, "compressed frame doesn't unpack"),
        }
    }
}

impl std::error::Error for Error {}

pub type Result<T> = std::result::Result<T, Error>;
