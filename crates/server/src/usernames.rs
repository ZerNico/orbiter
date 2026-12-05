//! The Username Updater (a task on the Tasks page): the players kept
//! without a name get it from the website, one call at a time, and the names the Players page
//! queued (`player_lookups`) get their id. It runs off the game tick, beside the bot, with the
//! session of an account in the game (see `Fleet::look_up_names`).
//!
//! Its two calls, each a form `POST` with the account's `Cookie: dosid=…`:
//! - id → name: `ajax/user.php`, `command=loadUserInfo&userId=<id in base62>`;
//! - name → id: `ajax/pilotprofil.php`, `command=searchProfileFromPilotProfile&profileUsername=…`.

use std::collections::{BTreeMap, HashMap};
use std::time::{Duration, Instant};

use reqwest::header::{ACCEPT, CONTENT_TYPE, REFERER};
use serde_json::Value;

use crate::api::{PlayerLookup, Profile};
use crate::login::{self, Dosid, snippet};

/// The next call this soon while a scan pass has ids left or a lookup waits…
const BUSY: Duration = Duration::from_secs(10);
/// …this soon after a pass with failures…
const RETRY: Duration = Duration::from_secs(30);
/// …and this soon otherwise.
const IDLE: Duration = Duration::from_secs(300);
/// An id or a name given up after this many failures.
pub const MAX_TRIES: u32 = 5;
/// A lookup's error is cut to this many characters.
const MAX_REASON: usize = 160;

/// What a step asks the website.
#[derive(Debug, PartialEq)]
pub enum Ask {
    /// The name of this user id.
    Name(u32),
    /// The id of this name, for the queued lookup.
    Id(String),
}

/// A profile's updater: its scan pass (the ids without a name, and how far it got), the
/// failures per id, and when it last worked, kept per profile, as the players are.
#[derive(Default)]
pub struct Updater {
    ids: Vec<u32>,
    cursor: usize,
    had_failed: bool,
    fails: HashMap<u32, u32>,
    last: Option<Instant>,
}

impl Updater {
    /// How long between two steps.
    fn interval(&self, profile: &Profile) -> Duration {
        if !self.ids.is_empty() || next_lookup(profile).is_some() {
            BUSY
        } else if self.had_failed {
            RETRY
        } else {
            IDLE
        }
    }

    /// Whether a step is due; if so, from `now`. The first one is.
    pub fn due(&mut self, profile: &Profile, now: Instant) -> bool {
        if (self.last).is_some_and(|last| now < last + self.interval(profile)) {
            return false;
        }
        self.last = Some(now);
        true
    }

    /// A step: what to ask the website, if anything. `in_view` names the players
    /// the accounts see, which need no call; one found there is written to `profile`, and the
    /// result says so.
    pub fn step(
        &mut self,
        profile: &mut Profile,
        in_view: &BTreeMap<u32, String>,
    ) -> (Option<Ask>, Option<String>) {
        if let Some(lookup) = next_lookup(profile) {
            let name = lookup.name.clone();
            let seen = (in_view.iter()).find(|(_, seen)| seen.eq_ignore_ascii_case(name.trim()));
            return match seen {
                Some((&id, seen)) => (None, Some(found_id(profile, &name, id, seen))),
                None => (Some(Ask::Id(name)), None),
            };
        }
        let mut said = None;
        if self.cursor >= self.ids.len() {
            self.ids = (profile.players.iter())
                .filter(|(id, p)| {
                    p.username.is_empty() && self.fails.get(id).copied().unwrap_or(0) < MAX_TRIES
                })
                .map(|(&id, _)| id)
                .collect();
            self.cursor = 0;
            self.had_failed = false;
            if self.ids.is_empty() {
                return (None, None);
            }
            said = Some(format!(
                "scan pass started: {} unresolved entries",
                self.ids.len()
            ));
        }
        let id = self.ids[self.cursor];
        self.cursor += 1;
        let Some(player) = profile.players.get_mut(&id) else {
            return (None, said);
        };
        if !player.username.is_empty() {
            self.fails.remove(&id);
            return (None, said);
        }
        if self.fails.get(&id).copied().unwrap_or(0) >= MAX_TRIES {
            return (None, said);
        }
        match in_view.get(&id) {
            Some(name) => {
                player.username = name.clone();
                self.fails.remove(&id);
                let line = format!("resolved id={id} -> '{name}'");
                (
                    None,
                    Some(said.map_or(line.clone(), |s| format!("{s}; {line}"))),
                )
            }
            None => (Some(Ask::Name(id)), said),
        }
    }

    /// The website's answer to [`Ask::Name`], written to `profile`; what to log.
    pub fn named(
        &mut self,
        profile: &mut Profile,
        id: u32,
        name: Result<String, String>,
    ) -> String {
        match name {
            Ok(name) => {
                self.fails.remove(&id);
                match profile.players.get_mut(&id) {
                    Some(player) => {
                        player.username = name.clone();
                        format!("resolved id={id} -> '{name}'")
                    }
                    None => format!("resolved id={id} -> '{name}', no longer kept"),
                }
            }
            Err(why) => {
                let fails = self.fails.entry(id).or_default();
                *fails += 1;
                self.had_failed = true;
                format!("failed to resolve id={id} (attempt {fails}/{MAX_TRIES}): {why}")
            }
        }
    }
}

/// The website's answer to [`Ask::Id`], written to `profile`; what to log.
pub fn identified(profile: &mut Profile, name: &str, id: Result<u32, String>) -> String {
    match id {
        Ok(id) => found_id(profile, name, id, name.trim()),
        Err(why) => {
            let Some(lookup) = (profile.player_lookups.iter_mut()).find(|l| l.name == name) else {
                return format!("queued lookup of {name} failed after it was removed - {why}");
            };
            let why: String = why.split_whitespace().collect::<Vec<_>>().join(" ");
            let why = snippet(&why, MAX_REASON);
            lookup.attempts += 1;
            let line = format!(
                "queued lookup of {name} failed (attempt {}/{MAX_TRIES}) - {why}",
                lookup.attempts
            );
            if lookup.attempts >= MAX_TRIES {
                lookup.error = Some(why);
                format!("{line}; giving up")
            } else {
                line
            }
        }
    }
}

/// The queued `name` found as `id`, named `username`: the lookup done, the player kept with it
/// and the lookup's tags.
fn found_id(profile: &mut Profile, name: &str, id: u32, username: &str) -> String {
    let tags = (profile.player_lookups.iter())
        .find(|l| l.name == name)
        .map(|l| l.tags.clone())
        .unwrap_or_default();
    profile.player_lookups.retain(|l| l.name != name);
    let name = username;
    let known = profile.players.contains_key(&id);
    let player = profile.players.entry(id).or_default();
    player.username = name.into();
    for tag in tags {
        if !player.tags.contains(&tag) {
            player.tags.push(tag);
        }
    }
    if known {
        format!("queued: updated id={id} '{name}'")
    } else {
        format!("queued: added id={id} '{name}'")
    }
}

/// The first queued lookup not given up.
fn next_lookup(profile: &Profile) -> Option<&PlayerLookup> {
    profile.player_lookups.iter().find(|l| l.error.is_none())
}

/// A user's name.
pub async fn user_name(dosid: &Dosid, id: u32) -> Result<String, String> {
    let body = ajax(
        dosid,
        "ajax/user.php",
        "indexInternal.es?action=internalStart&prc=100",
        &[("command", "loadUserInfo"), ("userId", &to_base62(id))],
    )
    .await?;
    parse_user(&body)
}

/// A name's user id.
pub async fn user_id(dosid: &Dosid, name: &str) -> Result<u32, String> {
    let body = ajax(
        dosid,
        "ajax/pilotprofil.php",
        "indexInternal.es?action=internalPilotSheet",
        &[
            ("command", "searchProfileFromPilotProfile"),
            ("profileUsername", name.trim()),
        ],
    )
    .await?;
    parse_profile(&body, name.trim())
}

/// A form `POST` to the account's server as the website's own scripts make it.
async fn ajax(
    dosid: &Dosid,
    path: &str,
    referer: &str,
    form: &[(&str, &str)],
) -> Result<String, String> {
    let site = login::Site::new(dosid).map_err(|e| e.to_string())?;
    let body: String = (form.iter())
        .map(|(k, v)| format!("{k}={}", form_encode(v)))
        .collect::<Vec<_>>()
        .join("&");
    let response = (site.post(path))
        .header(ACCEPT, "application/json, text/javascript, */*; q=0.01")
        .header("X-Requested-With", "XMLHttpRequest")
        .header(REFERER, site.url(referer).as_str())
        .header(
            CONTENT_TYPE,
            "application/x-www-form-urlencoded; charset=UTF-8",
        )
        .body(body)
        .send()
        .await
        .map_err(|e| format!("POST failed: {}", e.without_url()))?;
    if response.status().is_redirection() {
        return Err("the session expired".into());
    }
    if !response.status().is_success() {
        return Err(format!("POST failed: HTTP {}", response.status().as_u16()));
    }
    (response.text().await).map_err(|e| format!("POST failed: {}", e.without_url()))
}

/// `user.php`'s answer: `"result":"OK"` and the `"userName"`, URL-encoded.
fn parse_user(body: &str) -> Result<String, String> {
    let json = json(body)?;
    if json.get("result").and_then(Value::as_str) != Some("OK") {
        return Err(format!("not OK: {}", snippet(body, MAX_REASON)));
    }
    let name = json.get("userName").and_then(Value::as_str).unwrap_or("");
    if name.is_empty() {
        return Err("no userName".into());
    }
    // A name that can't be decoded is kept as it is.
    Ok(url_decode(name).unwrap_or_else(|| name.to_owned()))
}

/// `pilotprofil.php`'s answer: `"result":"OK"` and the profile's `"url"`, its id in base62.
fn parse_profile(body: &str, name: &str) -> Result<u32, String> {
    let json = json(body)?;
    if json.get("result").and_then(Value::as_str) != Some("OK") {
        return Err(format!("not OK: {}", snippet(body, MAX_REASON)));
    }
    let url = json.get("url").and_then(Value::as_str).unwrap_or("");
    if url.is_empty() || url == "false" {
        return Err(format!("no player matched username: {name}"));
    }
    profile_id(&url.replace("\\/", "/")).ok_or_else(|| "no profile id in response url".into())
}

/// The user id in a profile link: `…/p/<base62>-…` or `?profile=<base62>`.
pub fn profile_id(url: &str) -> Option<u32> {
    let after = |marker: &str| {
        let at = url.find(marker)? + marker.len();
        let id: String = url[at..]
            .chars()
            .take_while(char::is_ascii_alphanumeric)
            .collect();
        let next = url[at + id.len()..].chars().next();
        Some((id, next))
    };
    if let Some((id, Some('-'))) = after("/p/")
        && !id.is_empty()
    {
        return from_base62(&id).ok();
    }
    ["?profile=", "&profile="]
        .iter()
        .find_map(|m| after(m).filter(|(id, _)| !id.is_empty()))
        .and_then(|(id, _)| from_base62(&id).ok())
}

fn json(body: &str) -> Result<Value, String> {
    serde_json::from_str(body).map_err(|_| format!("not JSON: {}", snippet(body, MAX_REASON)))
}

/// An id in base62: `0-9`, `A-Z`, `a-z`.
pub fn to_base62(mut id: u32) -> String {
    const DIGITS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";
    if id == 0 {
        return "0".into();
    }
    let mut out = Vec::new();
    while id > 0 {
        out.push(DIGITS[(id % 62) as usize]);
        id /= 62;
    }
    out.reverse();
    String::from_utf8(out).expect("the digits are ASCII")
}

/// A base62 id, at most 2^31 - 1.
pub fn from_base62(s: &str) -> Result<u32, String> {
    if s.is_empty() {
        return Err("empty base62".into());
    }
    let mut n: u64 = 0;
    for c in s.chars() {
        let d = match c {
            '0'..='9' => c as u64 - '0' as u64,
            'A'..='Z' => c as u64 - 'A' as u64 + 10,
            'a'..='z' => c as u64 - 'a' as u64 + 36,
            _ => return Err(format!("non-base62 char: {c}")),
        };
        n = n * 62 + d;
        if n > i32::MAX as u64 {
            return Err(format!("overflow: {s}"));
        }
    }
    Ok(n as u32)
}

/// Form-encodes a value, as a browser does (`+` for a space).
fn form_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'*' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Decodes a form-encoded value; `None` if a `%` isn't followed by two hex digits or the bytes
/// aren't UTF-8.
fn url_decode(s: &str) -> Option<String> {
    let mut bytes = Vec::new();
    let mut it = s.bytes();
    while let Some(b) = it.next() {
        match b {
            b'+' => bytes.push(b' '),
            b'%' => {
                let hex = [it.next()?, it.next()?];
                bytes.push(u8::from_str_radix(std::str::from_utf8(&hex).ok()?, 16).ok()?);
            }
            _ => bytes.push(b),
        }
    }
    String::from_utf8(bytes).ok()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::api::PlayerInfo;

    #[test]
    fn base62_goes_both_ways() {
        assert_eq!(to_base62(61), "z");
        assert_eq!(to_base62(62), "10");
        assert_eq!(to_base62(12_345_678), "pnfq");
        assert_eq!(from_base62("pnfq"), Ok(12_345_678));
        for id in [1, 9, 10, 35, 36, 3_844, 123_456_789, i32::MAX as u32] {
            assert_eq!(from_base62(&to_base62(id)), Ok(id));
        }
        assert_eq!(from_base62("2LKcb1"), Ok(i32::MAX as u32));
        assert!(from_base62("2LKcb2").unwrap_err().starts_with("overflow"));
        assert!(from_base62("ab-c").unwrap_err().starts_with("non-base62"));
        assert!(from_base62("").is_err());
    }

    #[test]
    fn reads_user_php() {
        let ok = r#"{"result":"OK","userName":"Space%20Cow%2B1","clan":"ABC"}"#;
        assert_eq!(parse_user(ok), Ok("Space Cow+1".into()));
        assert_eq!(
            parse_user(r#"{"result":"OK","userName":"Jürgen"}"#),
            Ok("Jürgen".into())
        );
        assert_eq!(
            parse_user(r#"{"result":"OK","userName":"100%"}"#),
            Ok("100%".into())
        );
        assert!(parse_user(r#"{"result":"ERROR","message":"x"}"#).is_err());
        assert!(parse_user(r#"{"result":"OK","userName":""}"#).is_err());
        assert!(parse_user("<html>").unwrap_err().starts_with("not JSON"));
    }

    #[test]
    fn reads_pilotprofil_php() {
        let ok = r#"{"result":"OK","url":"https:\/\/de2.darkorbit.com\/p\/pnfq-de2\/?lang=en"}"#;
        assert_eq!(parse_profile(ok, "x"), Ok(12_345_678));
        let query =
            r#"{"result":"OK","url":"indexInternal.es?action=internalPilotSheet&profile=pnfq"}"#;
        assert_eq!(parse_profile(query, "x"), Ok(12_345_678));
        assert_eq!(
            parse_profile(r#"{"result":"OK","url":false}"#, "Nobody"),
            Err("no player matched username: Nobody".into())
        );
        assert_eq!(
            parse_profile(r#"{"result":"OK","url":"https:\/\/x\/somewhere"}"#, "x"),
            Err("no profile id in response url".into())
        );
        assert!(parse_profile(r#"{"result":"ERROR"}"#, "x").is_err());
    }

    #[test]
    fn finds_profile_ids_in_links() {
        assert_eq!(
            profile_id("https://int1.darkorbit.com/p/10-int1/"),
            Some(62)
        );
        assert_eq!(profile_id("x?a=1&profile=z"), Some(61));
        assert_eq!(profile_id("https://x/p/10"), None);
        assert_eq!(profile_id("https://x/users/5"), None);
    }

    #[test]
    fn encodes_forms_as_a_browser() {
        assert_eq!(form_encode("Space Cow+1/ü"), "Space+Cow%2B1%2F%C3%BC");
    }

    fn profile(players: &[(u32, &str)]) -> Profile {
        let mut profile = Profile::default();
        for &(id, name) in players {
            profile.players.insert(
                id,
                PlayerInfo {
                    username: name.into(),
                    ..PlayerInfo::default()
                },
            );
        }
        profile
    }

    #[test]
    fn a_pass_asks_for_each_nameless_player_and_gives_up_after_five() {
        let mut p = profile(&[(1, "Known"), (2, ""), (3, "")]);
        let mut u = Updater::default();
        let seen = BTreeMap::from([(3, "Seen".to_owned())]);
        let (ask, said) = u.step(&mut p, &seen);
        assert_eq!(ask, Some(Ask::Name(2)));
        assert_eq!(
            said.as_deref(),
            Some("scan pass started: 2 unresolved entries")
        );
        assert_eq!(u.interval(&p), BUSY);
        // One in view needs no call.
        let (ask, said) = u.step(&mut p, &seen);
        assert_eq!(
            (ask, said.as_deref()),
            (None, Some("resolved id=3 -> 'Seen'"))
        );
        assert_eq!(p.players[&3].username, "Seen");
        for attempt in 1..=MAX_TRIES {
            let said = u.named(&mut p, 2, Err("down".into()));
            assert!(said.contains(&format!("attempt {attempt}/5")), "{said}");
            let (ask, _) = u.step(&mut p, &BTreeMap::new());
            assert_eq!(ask, (attempt < MAX_TRIES).then_some(Ask::Name(2)));
        }
        // Given up: nothing left, idle.
        assert_eq!(u.step(&mut p, &BTreeMap::new()), (None, None));
        assert_eq!(u.interval(&p), IDLE);
        assert_eq!(
            u.named(&mut p, 2, Ok("Late".into())),
            "resolved id=2 -> 'Late'"
        );
        assert_eq!(p.players[&2].username, "Late");
    }

    #[test]
    fn queued_names_come_first() {
        let mut p = profile(&[(2, "")]);
        p.player_lookups.push(PlayerLookup {
            name: "Cow".into(),
            ..PlayerLookup::default()
        });
        let mut u = Updater::default();
        assert_eq!(
            u.step(&mut p, &BTreeMap::new()).0,
            Some(Ask::Id("Cow".into()))
        );
        for _ in 1..MAX_TRIES {
            assert!(!identified(&mut p, "Cow", Err("no\nplayer".into())).contains("giving up"));
        }
        assert_eq!(
            identified(&mut p, "Cow", Err("no player".into())),
            "queued lookup of Cow failed (attempt 5/5) - no player; giving up"
        );
        assert_eq!(p.player_lookups[0].error.as_deref(), Some("no player"));
        // Given up, it's left for the scan.
        assert_eq!(u.step(&mut p, &BTreeMap::new()).0, Some(Ask::Name(2)));

        p.player_lookups = vec![PlayerLookup {
            name: "Bull".into(),
            tags: vec!["mates".into()],
            ..PlayerLookup::default()
        }];
        assert_eq!(
            identified(&mut p, "Bull", Ok(7)),
            "queued: added id=7 'Bull'"
        );
        assert_eq!(p.players[&7].username, "Bull");
        // Kept with the tags it was added with.
        assert_eq!(p.players[&7].tags, ["mates"]);
        assert!(p.player_lookups.is_empty());
        // Seen in view, no call.
        p.player_lookups.push(PlayerLookup {
            name: "bull".into(),
            ..PlayerLookup::default()
        });
        let seen = BTreeMap::from([(7, "Bull".to_owned())]);
        assert_eq!(
            u.step(&mut p, &seen),
            (None, Some("queued: updated id=7 'Bull'".into()))
        );
    }
}
