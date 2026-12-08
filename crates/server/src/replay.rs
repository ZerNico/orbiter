//! Death replays (Save replay on death): each connection keeps the server's frames of the last
//! ten minutes in memory (at most 10 MB, a frame counting 48 bytes over its body), and on the
//! hero's death they're
//! saved as `recordings/<account>-death-<unix seconds>.rec`, in the recording format, with the
//! account's log lines of that window in a `.log` beside it. The 20 newest of an account are
//! kept.
//!
//! Before the window the file has the connection's opening frames, up to the hero's first
//! `ShipInitializationCommand`, and the latest one of those after a jump, so a replay builds
//! the world from the start of the game.

use std::collections::{HashMap, VecDeque};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;

use tracing::field::{Field, Visit};
use tracing_subscriber::layer::Context;
use tracing_subscriber::registry::LookupSpan;

/// A recording's first line starts so, then names the protocol's hash.
const HEADER: &str = "orbiter-recording 2";
/// The window kept: ten minutes, 10 MB.
pub const WINDOW_MS: u32 = 600_000;
const WINDOW_BYTES: usize = 10 * 1024 * 1024;
/// What a frame costs over its body.
const FRAME_COST: usize = 48;
/// The opening frames, up to the ship, at most.
const OPENING_BYTES: usize = 2 * 1024 * 1024;
/// Death replays kept per account.
const KEEP: usize = 20;
/// Log lines kept per account, newest last; old ones go once out of the window.
const LOG_LINES: usize = 5000;

/// A frame: its number in the connection, when it came (ms of the account's clock), its body.
type Frame = (u64, u32, Vec<u8>);

/// The connection's frames for a death replay.
#[derive(Default)]
pub struct FrameRing {
    next: u64,
    /// Up to the first ship; closed by [`FrameRing::ship`].
    opening: Vec<Frame>,
    opening_bytes: usize,
    opened: bool,
    /// The latest ship (`ShipInitializationCommand`) after the first.
    ship: Option<Frame>,
    window: VecDeque<Frame>,
    window_bytes: usize,
}

impl FrameRing {
    pub fn push(&mut self, at: u32, payload: &[u8]) {
        let frame = (self.next, at, payload.to_vec());
        self.next += 1;
        if !self.opened && self.opening_bytes + payload.len() <= OPENING_BYTES {
            self.opening_bytes += payload.len();
            self.opening.push(frame.clone());
        }
        self.window_bytes += payload.len() + FRAME_COST;
        self.window.push_back(frame);
        while let Some((_, first, body)) = self.window.front()
            && (self.window_bytes > WINDOW_BYTES || at.saturating_sub(*first) > WINDOW_MS)
        {
            self.window_bytes -= body.len() + FRAME_COST;
            self.window.pop_front();
        }
    }

    /// The frame last pushed was the hero's ship.
    pub fn ship(&mut self) {
        if !self.opened {
            self.opened = true;
        } else {
            self.ship = self.window.back().cloned();
        }
    }

    /// The opening, the latest ship and the window, in order, each frame once.
    pub fn frames(&self) -> Vec<(u32, &[u8])> {
        let mut all: Vec<&Frame> = (self.opening.iter())
            .chain(&self.ship)
            .chain(&self.window)
            .collect();
        all.sort_by_key(|f| f.0);
        all.dedup_by_key(|f| f.0);
        all.into_iter()
            .map(|(_, at, b)| (*at, b.as_slice()))
            .collect()
    }

    /// When the window starts, ms of the account's clock.
    pub fn window_start(&self) -> Option<u32> {
        self.window.front().map(|f| f.1)
    }
}

/// Writes a recording: the header, then the frames.
pub fn write_recording(out: &mut impl Write, frames: &[(u32, &[u8])]) -> io::Result<()> {
    write_header(out)?;
    for &(at, body) in frames {
        write_frame(out, at, body)?;
    }
    Ok(())
}

/// A recording's first line.
pub fn write_header(out: &mut impl Write) -> io::Result<()> {
    writeln!(out, "{HEADER} {}", orbiter_protocol::PROTOCOL_HASH)
}

/// A frame: when it came (ms of the account's clock), its length, its body.
pub fn write_frame(out: &mut impl Write, at: u32, body: &[u8]) -> io::Result<()> {
    out.write_all(&at.to_be_bytes())?;
    out.write_all(&(body.len() as u32).to_be_bytes())?;
    out.write_all(body)
}

/// A recording's frames: when each came and its body.
pub fn frames(bytes: &[u8]) -> Result<Vec<(u32, &[u8])>, String> {
    let header_end = (bytes.iter().position(|&b| b == b'\n')).ok_or("Not a recording")?;
    if !bytes.starts_with(format!("{HEADER} ").as_bytes()) {
        return Err("Not a recording".into());
    }
    let mut rest = &bytes[header_end + 1..];
    let mut out = Vec::new();
    while rest.len() >= 8 {
        let at = u32::from_be_bytes(rest[..4].try_into().unwrap());
        let len = u32::from_be_bytes(rest[4..8].try_into().unwrap()) as usize;
        let Some(body) = rest.get(8..8 + len) else {
            break;
        };
        out.push((at, body));
        rest = &rest[8 + len..];
    }
    Ok(out)
}

/// Saves a death replay and its log in `dir`, then prunes the account's oldest past
/// [`KEEP`]; gives the replay's path.
pub fn save_death(
    dir: &Path,
    account: &str,
    unix_seconds: u64,
    frames: &[(u32, &[u8])],
    log: &[String],
) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    let path = dir.join(format!("{account}-death-{unix_seconds}.rec"));
    let mut file = io::BufWriter::new(std::fs::File::create(&path)?);
    write_recording(&mut file, frames)?;
    file.flush()?;
    let mut text = log.join("\n");
    text.push('\n');
    std::fs::write(path.with_extension("log"), text)?;
    for old in deaths(dir, account).into_iter().skip(KEEP) {
        let old = dir.join(format!("{account}-death-{old}.rec"));
        let _ = std::fs::remove_file(&old);
        let _ = std::fs::remove_file(old.with_extension("log"));
    }
    Ok(path)
}

/// The account's death replays, by their unix seconds, newest first.
pub fn deaths(dir: &Path, account: &str) -> Vec<u64> {
    let prefix = format!("{account}-death-");
    let mut found: Vec<u64> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter_map(|e| {
            let name = e.file_name().into_string().ok()?;
            name.strip_prefix(&prefix)?
                .strip_suffix(".rec")?
                .parse()
                .ok()
        })
        .collect();
    found.sort_unstable_by(|a, b| b.cmp(a));
    found
}

/// The unix seconds in a death replay's file stem, `<account>-death-<n>`.
pub fn death_seconds(stem: &str) -> Option<u64> {
    stem.rsplit_once("-death-")?.1.parse().ok()
}

/// A death replay's file name, or its log's, as the UI asks for it: `<account>-death-<n>.rec`
/// or `.log`, nothing else.
pub fn is_death_file(name: &str) -> bool {
    let Some(stem) = (name.strip_suffix(".rec")).or_else(|| name.strip_suffix(".log")) else {
        return false;
    };
    let Some((account, n)) = stem.rsplit_once("-death-") else {
        return false;
    };
    !account.is_empty()
        && account
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || "_-".contains(c))
        && !n.is_empty()
        && n.chars().all(|c| c.is_ascii_digit())
}

/// Each account's recent log lines: those with an `account` field, or in a span with one.
static LOGS: LazyLock<Mutex<HashMap<String, Lines>>> = LazyLock::new(Mutex::default);

/// An account's lines, oldest first, each with when it came.
type Lines = VecDeque<(Instant, String)>;

/// The account's log lines since `since`.
pub fn log_since(account: &str, since: Instant) -> Vec<String> {
    let logs = LOGS.lock().unwrap();
    (logs.get(account).into_iter().flatten())
        .filter(|(at, _)| *at >= since)
        .map(|(_, line)| line.clone())
        .collect()
}

fn keep_line(account: &str, line: String) {
    let now = Instant::now();
    let mut logs = LOGS.lock().unwrap();
    let lines = logs.entry(account.to_owned()).or_default();
    lines.push_back((now, line));
    let window = std::time::Duration::from_millis(u64::from(WINDOW_MS));
    while lines
        .front()
        .is_some_and(|(at, _)| lines.len() > LOG_LINES || now.duration_since(*at) > window)
    {
        lines.pop_front();
    }
}

/// The tracing layer that keeps each account's log lines for its death replays (see
/// [`crate::init_logging`]).
pub(crate) struct AccountLog;

/// Tests that read accounts' lines ([`log_since`]) keep them through one subscriber for the whole
/// test binary. A thread-local one (`set_default`) misses lines now and then: tracing caches per
/// log statement, for the process, whether anyone listens, and another test's thread can settle
/// that as "no one" first.
#[cfg(test)]
pub(crate) fn keep_lines_in_tests() {
    use tracing_subscriber::layer::SubscriberExt;
    static ONCE: std::sync::Once = std::sync::Once::new();
    ONCE.call_once(|| {
        let subscriber = tracing_subscriber::registry().with(AccountLog);
        tracing::subscriber::set_global_default(subscriber).expect("no other global subscriber");
    });
}

/// An event's or a span's `account`, its message and its other fields.
#[derive(Default)]
struct Fields {
    account: Option<String>,
    message: String,
    rest: String,
}

impl Visit for Fields {
    fn record_str(&mut self, field: &Field, value: &str) {
        if field.name() == "account" {
            self.account = Some(value.to_owned());
        } else {
            self.record_debug(field, &value);
        }
    }

    fn record_debug(&mut self, field: &Field, value: &dyn std::fmt::Debug) {
        match field.name() {
            "account" => self.account = Some(format!("{value:?}")),
            "message" => self.message = format!("{value:?}"),
            name => self.rest.push_str(&format!(" {name}={value:?}")),
        }
    }
}

/// A span's account, kept in its extensions.
struct SpanAccount(String);

impl<S> tracing_subscriber::Layer<S> for AccountLog
where
    S: tracing::Subscriber + for<'a> LookupSpan<'a>,
{
    fn on_new_span(
        &self,
        attrs: &tracing::span::Attributes<'_>,
        id: &tracing::span::Id,
        ctx: Context<'_, S>,
    ) {
        let mut fields = Fields::default();
        attrs.record(&mut fields);
        if let (Some(account), Some(span)) = (fields.account, ctx.span(id)) {
            span.extensions_mut().insert(SpanAccount(account));
        }
    }

    fn on_event(&self, event: &tracing::Event<'_>, ctx: Context<'_, S>) {
        let mut fields = Fields::default();
        event.record(&mut fields);
        let account = fields.account.or_else(|| {
            ctx.event_scope(event)?
                .find_map(|span| Some(span.extensions().get::<SpanAccount>()?.0.clone()))
        });
        let Some(account) = account else { return };
        let line = format!(
            "{} {:>5} {}{}",
            chrono::Utc::now().format("%H:%M:%S%.3f"),
            event.metadata().level(),
            fields.message,
            fields.rest
        );
        keep_line(&account, line);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_window_keeps_ten_minutes_and_the_opening_up_to_the_ship() {
        let mut ring = FrameRing::default();
        ring.push(0, b"login");
        ring.push(10, b"ship");
        ring.ship();
        ring.push(20, b"early");
        ring.push(400_000, b"jump ship");
        ring.ship();
        ring.push(700_000, b"late");
        let frames: Vec<_> = ring.frames().into_iter().map(|(_, b)| b).collect();
        assert_eq!(
            frames,
            [&b"login"[..], b"ship", b"jump ship", b"late"],
            "early is out of the window, the opening and the last ship stay"
        );
        assert_eq!(ring.window_start(), Some(400_000));
    }

    #[test]
    fn the_window_keeps_ten_megabytes() {
        let mut ring = FrameRing::default();
        let big = vec![0; 4 * 1024 * 1024];
        for at in 0..3 {
            ring.push(at, &big);
        }
        ring.ship();
        assert_eq!(ring.window.len(), 2);
        // The opening stopped at 2 MB.
        assert!(ring.opening.is_empty());
    }

    #[test]
    fn saved_replays_read_as_recordings_and_the_oldest_go() {
        let dir = crate::store::TestDir::new();
        for n in 0..(KEEP as u64 + 2) {
            save_death(&dir, "a1", 1000 + n, &[(5, b"hi")], &["line".into()]).unwrap();
        }
        save_death(&dir, "a10", 1, &[], &[]).unwrap();
        let kept = deaths(&dir, "a1");
        assert_eq!(kept.len(), KEEP);
        assert_eq!(kept[0], 1000 + KEEP as u64 + 1);
        assert!(!dir.join("a1-death-1000.log").exists());
        let bytes = std::fs::read(dir.join("a1-death-1021.rec")).unwrap();
        let header = format!("{HEADER} {}\n", orbiter_protocol::PROTOCOL_HASH);
        assert_eq!(&bytes[..header.len()], header.as_bytes());
        assert_eq!(&bytes[header.len()..], [0, 0, 0, 5, 0, 0, 0, 2, b'h', b'i']);
        assert_eq!(
            std::fs::read_to_string(dir.join("a1-death-1021.log")).unwrap(),
            "line\n"
        );
    }

    #[test]
    fn only_death_files_are_served() {
        assert!(is_death_file("abc-1-death-1712.rec"));
        assert!(is_death_file("abc-death-1712.log"));
        assert!(!is_death_file("abc-1712.rec"));
        assert!(!is_death_file("../x-death-1.rec"));
        assert!(!is_death_file("x-death-.rec"));
    }

    #[test]
    fn lines_are_kept_by_their_account_or_their_span() {
        keep_lines_in_tests();
        let since = Instant::now();
        tracing::info!(account = "log-test", "said");
        let span = tracing::info_span!("bot", account = %"log-test-span");
        span.in_scope(|| tracing::warn!(n = 3, "in the span"));
        tracing::info!("no one's");
        let lines = log_since("log-test", since);
        assert_eq!(lines.len(), 1);
        assert!(lines[0].ends_with(" INFO said"), "{}", lines[0]);
        let lines = log_since("log-test-span", since);
        assert!(lines[0].ends_with(" WARN in the span n=3"), "{}", lines[0]);
    }
}
