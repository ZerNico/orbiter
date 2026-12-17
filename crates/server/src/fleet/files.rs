//! Each account's own files in the data folder, one folder per kind and named by its id: learnt
//! ranges, Black Light times, Daily Quests' paid rerolls, clan payouts, the clan last read, loadout
//! backups, side logs, recordings and death replays. Deleting an account removes them.

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Write};
use std::time::{Duration, Instant};

use super::Fleet;
use super::connection::GameEvents;
use crate::api::LoadoutTemplate;
use crate::clock::{unix_ms, unix_secs};
use crate::game;
use crate::store::DataDir;

/// The learnt laser ranges, `ranges/<id>.json`.
const RANGES: &str = "ranges";
/// The Black Light times.
const BL_TIMES: &str = "bl_times";
/// Daily Quests' paid rerolls today.
const PAID_REROLLS: &str = "paid_rerolls";
/// The Clan Credit Sender's payouts.
const CLAN_PAYOUTS: &str = "clan_payouts";
/// The clan last read (see [`game::clan::Saved`]).
const CLAN: &str = "clan";
/// Auto Loadout's backups, `backups/<id>/<hull>/<ms>.json`.
const BACKUPS: &str = "backups";
/// The side logs, `logs/<name>.<kind>.log`.
const LOGS: &str = "logs";
/// Recordings (`<id>-<unix seconds>.rec`) and death replays (`<id>-death-<unix seconds>.rec`).
pub(super) const RECORDINGS: &str = "recordings";

/// An account's file of a kind: `<kind>/<id>.json`.
fn account_file(kind: &str, id: &str) -> String {
    format!("{kind}/{id}.json")
}

impl Fleet {
    /// The account's learnt laser ranges, none if unreadable.
    pub(super) fn ranges(&self, id: &str) -> game::behaviours::auto_range::Ranges {
        let npcs = self.data.read_or_default(&account_file(RANGES, id));
        game::behaviours::auto_range::Ranges::load(npcs)
    }

    /// The account's Clan Credit Sender payouts; unreadable, a ledger that pays no one.
    pub(super) fn clan_paid(&self, id: &str) -> game::tasks::clan_credits::Ledger {
        match self.data.read_json(&account_file(CLAN_PAYOUTS, id)) {
            Ok(ledger) => ledger.unwrap_or_default(),
            Err(e) => {
                tracing::error!(account = id, "reading the clan payouts: {e}");
                game::tasks::clan_credits::Ledger {
                    unreadable: true,
                    ..Default::default()
                }
            }
        }
    }

    pub(super) fn save_clan_paid(
        &self,
        id: &str,
        ledger: &game::tasks::clan_credits::Ledger,
    ) -> bool {
        self.data
            .write_or_warn(&account_file(CLAN_PAYOUTS, id), ledger)
    }

    /// The account's clan as last read, its times on a clock that started at `wall_zero`
    /// (unix ms); none if unreadable.
    pub(super) fn saved_clan(&self, id: &str, wall_zero: i64) -> game::clan::Clan {
        let saved = self.data.read_or_default(&account_file(CLAN, id));
        game::clan::Clan::restored(saved, wall_zero)
    }

    /// Saves the account's clan as read ([`game::clan::Clan::saved`]); none, the file goes.
    pub(super) fn save_clan(&self, id: &str, saved: Option<&game::clan::Saved>) {
        let name = account_file(CLAN, id);
        match saved {
            Some(saved) => {
                self.data.write_or_warn(&name, saved);
            }
            None => match std::fs::remove_file(self.data.path().join(&name)) {
                Err(e) if e.kind() != io::ErrorKind::NotFound => {
                    tracing::warn!("removing {name}: {e}");
                }
                _ => {}
            },
        }
    }

    /// The account's Black Light times, none if unreadable.
    pub(super) fn bl_times(&self, id: &str) -> game::modules::blacklight::BlTimes {
        self.data.read_or_default(&account_file(BL_TIMES, id))
    }

    pub(super) fn save_bl_times(&self, id: &str, times: &game::modules::blacklight::BlTimes) {
        self.data.write_or_warn(&account_file(BL_TIMES, id), times);
    }

    /// The account's Daily Quests paid rerolls, none if unreadable.
    pub(super) fn paid_rerolls(&self, id: &str) -> game::modules::daily_quests::PaidRerolls {
        self.data.read_or_default(&account_file(PAID_REROLLS, id))
    }

    pub(super) fn save_paid_rerolls(
        &self,
        id: &str,
        paid: &game::modules::daily_quests::PaidRerolls,
    ) {
        self.data
            .write_or_warn(&account_file(PAID_REROLLS, id), paid);
    }

    pub(super) fn save_ranges(
        &self,
        id: &str,
        npcs: &BTreeMap<String, game::behaviours::auto_range::NpcRange>,
    ) {
        self.data.write_or_warn(&account_file(RANGES, id), npcs);
    }

    /// An Auto Loadout backup: `backups/<account>/<hull>/<ms>.json`, the
    /// newest `keep` of the hull kept.
    pub(super) fn save_backup(&self, id: &str, hull: &str, backup: &LoadoutTemplate, keep: u32) {
        let hull = if hull.is_empty() { "any" } else { hull };
        let dir = format!("{BACKUPS}/{id}/{hull}");
        let ms = unix_ms();
        let written = (self.data.write_json(&format!("{dir}/{ms}.json"), backup)).and_then(|()| {
            let mut files: Vec<_> = std::fs::read_dir(self.data.path().join(&dir))?
                .filter_map(Result::ok)
                .map(|e| e.path())
                .filter(|p| p.extension().is_some_and(|e| e == "json"))
                .collect();
            files.sort();
            let old = files.len().saturating_sub(keep as usize);
            files
                .into_iter()
                .take(old)
                .try_for_each(std::fs::remove_file)
        });
        if let Err(e) = written {
            tracing::warn!(account = id, "saving the loadout backup: {e}");
        }
    }

    /// A line in the account's side log `logs/<account>.<kind>.log`, stamped now, in UTC.
    pub(super) fn log_side(&self, account: &str, kind: &str, entry: &str) {
        let name: String = (account.chars())
            .map(|c| {
                if c.is_ascii_alphanumeric() || "._-".contains(c) {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        let dir = self.data.path().join(LOGS);
        let path = dir.join(format!("{name}.{kind}.log"));
        let written = std::fs::create_dir_all(&dir).and_then(|()| {
            let mut file = std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(&path)?;
            writeln!(
                file,
                "[{} UTC] {entry}",
                chrono::Utc::now().format("%Y-%m-%d %H:%M:%S%.3f")
            )
        });
        if let Err(e) = written {
            tracing::warn!(name = account, "writing the {kind} log: {e}");
        }
    }

    /// The connection's last ten minutes and the account's log lines of them, saved in the
    /// background.
    pub(super) fn save_death_replay(&self, id: &str, events: &GameEvents) {
        let (frames, since) = {
            let ring = events.ring.lock().unwrap();
            let frames: Vec<(u32, Vec<u8>)> = ring
                .frames()
                .into_iter()
                .map(|(at, b)| (at, b.to_vec()))
                .collect();
            let since = ring.window_start().map_or_else(Instant::now, |at| {
                events.started + Duration::from_millis(u64::from(at))
            });
            (frames, since)
        };
        let log = crate::replay::log_since(id, since);
        let dir = self.data.path().join(RECORDINGS);
        let id = id.to_owned();
        let seconds = unix_secs();
        tokio::task::spawn_blocking(move || {
            let frames: Vec<(u32, &[u8])> =
                frames.iter().map(|(at, b)| (*at, b.as_slice())).collect();
            match crate::replay::save_death(&dir, &id, seconds, &frames, &log) {
                Ok(path) => {
                    tracing::info!(account = %id, "replay saved on death: {}", path.display())
                }
                Err(e) => tracing::warn!(account = %id, "saving the replay on death: {e}"),
            }
        });
    }

    /// A death replay or its log, by name (see [`crate::replay::is_death_file`]).
    pub fn death_file(&self, name: &str) -> Option<Vec<u8>> {
        crate::replay::is_death_file(name)
            .then(|| std::fs::read(self.data.path().join(RECORDINGS).join(name)).ok())
            .flatten()
    }

    /// Account `id`'s own files removed (ids are hex, so `<id>-` names only its recordings).
    pub(super) fn remove_files(&self, id: &str) {
        let data = self.data.path();
        for kind in [RANGES, BL_TIMES, PAID_REROLLS, CLAN_PAYOUTS, CLAN] {
            let _ = std::fs::remove_file(data.join(account_file(kind, id)));
        }
        let _ = std::fs::remove_dir_all(data.join(BACKUPS).join(id));
        let prefix = format!("{id}-");
        for entry in (std::fs::read_dir(data.join(RECORDINGS))
            .into_iter()
            .flatten())
        .flatten()
        {
            if entry.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
    }
}

/// Opens a recording file for the account: a header, then the frames as they come, each with
/// when it came.
pub(super) fn recording(data: &DataDir, account_id: &str) -> io::Result<File> {
    let dir = data.path().join(RECORDINGS);
    std::fs::create_dir_all(&dir)?;
    let seconds = unix_secs();
    let path = dir.join(format!("{account_id}-{seconds}.rec"));
    let mut file = File::create(&path)?;
    crate::replay::write_header(&mut file)?;
    tracing::info!("recording this session to {}", path.display());
    Ok(file)
}
