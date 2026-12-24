//! The game's item and gate icons, from DarkOrbit's CDN: fetched on first use and kept in
//! `icons/` under the data directory. The CDN answers an unknown path with a 200 HTML page, so
//! only a PNG counts; what it doesn't have is remembered until a restart.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::login::CDN;
use crate::store::write_atomic;

/// The game client's own.
const USER_AGENT: &str = "BigPointClient/1.6.9";
const PNG_MAGIC: [u8; 8] = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a];

/// Ids whose art is under another name (the elite and veteran ships,
/// which need the faction, have none here).
const OVERRIDES: [(&str, &str); 5] = [
    ("ammunition_mine_smb-01", "equipment_extra_cpu_smb-01"),
    ("drone_apis", "drone_apis-5"),
    ("drone_zeus", "drone_zeus-5"),
    ("equipment_extra_cpu_cl04k", "equipment_extra_cpu_cl04k-xs"),
    (
        "equipment_weapon_rocketlauncher_hst",
        "equipment_weapon_rocketlauncher_hst-2",
    ),
];

/// A transparent 1×1 PNG, served for an item the CDN has no icon for: an image, so a page asking
/// for many such icons doesn't read as a scan of missing paths. The web UI hides it.
pub const NONE: &[u8] = &[
    0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48, 0x44, 0x52,
    0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00, 0x00, 0x1f, 0x15, 0xc4,
    0x89, 0x00, 0x00, 0x00, 0x0b, 0x49, 0x44, 0x41, 0x54, 0x78, 0x9c, 0x63, 0x60, 0x00, 0x02, 0x00,
    0x00, 0x05, 0x00, 0x01, 0x7a, 0x5e, 0xab, 0x3f, 0x00, 0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44,
    0xae, 0x42, 0x60, 0x82,
];

/// An icon to serve.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Icon<'a> {
    /// A loot id (`ammunition_laser_lcb-10`), 30 or 100 pixels.
    Item(&'a str, u8),
    /// A galaxy gate by its id (`1`: Alpha).
    Gate(u16),
}

pub struct Icons {
    dir: PathBuf,
    client: reqwest::Client,
    /// The CDN's paths it has no PNG for.
    missing: Mutex<HashSet<String>>,
    /// One fetch per path at a time; a second waits for the first's file.
    fetching: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
}

impl Icons {
    pub fn new(data: &Path) -> Self {
        Self {
            dir: data.join("icons"),
            client: reqwest::Client::builder()
                .user_agent(USER_AGENT)
                .connect_timeout(Duration::from_secs(10))
                .timeout(Duration::from_secs(30))
                .build()
                .expect("the HTTP client's settings are valid"),
            missing: Mutex::new(HashSet::new()),
            fetching: Mutex::new(HashMap::new()),
        }
    }

    /// The icon's PNG; `Ok(None)`: the CDN has none; `Err`: it couldn't be asked.
    pub async fn get(&self, icon: Icon<'_>) -> Result<Option<Vec<u8>>, String> {
        // The size asked for, then the other one.
        for path in paths(icon) {
            if let Some(png) = self.fetch(&path).await? {
                return Ok(Some(png));
            }
        }
        Ok(None)
    }

    async fn fetch(&self, path: &str) -> Result<Option<Vec<u8>>, String> {
        let file = self.dir.join(path);
        if let Some(png) = read_png(&file) {
            return Ok(Some(png));
        }
        if self.missing.lock().unwrap().contains(path) {
            return Ok(None);
        }
        let lock = (self.fetching.lock().unwrap())
            .entry(path.to_owned())
            .or_default()
            .clone();
        let _held = lock.lock().await;
        // Another request may have fetched it meanwhile.
        let result = if let Some(png) = read_png(&file) {
            Ok(Some(png))
        } else if self.missing.lock().unwrap().contains(path) {
            Ok(None)
        } else {
            self.download(path, &file).await
        };
        self.fetching.lock().unwrap().remove(path);
        result
    }

    async fn download(&self, path: &str, file: &Path) -> Result<Option<Vec<u8>>, String> {
        let url = format!("{CDN}/do_img/global/{path}");
        let response = (self.client.get(&url).send().await).map_err(|e| e.to_string())?;
        let status = response.status();
        if status.is_server_error() {
            return Err(format!("{url}: {status}"));
        }
        let body = response.bytes().await.map_err(|e| e.to_string())?;
        if !status.is_success() || !body.starts_with(&PNG_MAGIC) {
            self.missing.lock().unwrap().insert(path.to_owned());
            return Ok(None);
        }
        if let Err(e) = write_atomic(file, &body) {
            tracing::warn!("couldn't keep the icon {}: {e}", file.display());
        }
        Ok(Some(body.to_vec()))
    }
}

/// A loot id or gate number as the route takes it: only `[a-z0-9_-]`, so never a path.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 128
        && (id.bytes())
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'_' || b == b'-')
}

/// The CDN paths to try, in order: an item's category path is its id with `_` as `/`
/// (`ammunition_laser_lcb-10` is `items/ammunition/laser/lcb-10_30x30.png`).
fn paths(icon: Icon<'_>) -> Vec<String> {
    match icon {
        Icon::Item(id, size) => {
            // A shop's buy entry (`buy_ammunition_laser_lcb-10`) shows the item it buys.
            let id = id.strip_prefix("buy_").unwrap_or(id);
            let id = (OVERRIDES.iter())
                .find(|(from, _)| *from == id)
                .map_or(id, |(_, to)| to);
            let path = id.replace('_', "/");
            let sizes = if size >= 100 { [100, 30] } else { [30, 100] };
            (sizes.iter())
                .map(|s| format!("items/{path}_{s}x{s}.png"))
                .collect()
        }
        Icon::Gate(n) => vec![format!("jumpgate/gate_{n}.png")],
    }
}

fn read_png(file: &Path) -> Option<Vec<u8>> {
    std::fs::read(file)
        .ok()
        .filter(|b| b.starts_with(&PNG_MAGIC))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_become_cdn_paths() {
        assert_eq!(
            paths(Icon::Item("ammunition_laser_lcb-10", 30)),
            [
                "items/ammunition/laser/lcb-10_30x30.png",
                "items/ammunition/laser/lcb-10_100x100.png"
            ]
        );
        assert_eq!(
            paths(Icon::Item("equipment_weapon_laser_lf-4", 100))[0],
            "items/equipment/weapon/laser/lf-4_100x100.png"
        );
        assert_eq!(
            paths(Icon::Item("ammunition_mine_smb-01", 30))[0],
            "items/equipment/extra/cpu/smb-01_30x30.png"
        );
        assert_eq!(
            paths(Icon::Item("buy_ammunition_laser_lcb-10", 30))[0],
            "items/ammunition/laser/lcb-10_30x30.png"
        );
        assert_eq!(
            paths(Icon::Item("equipment_extra_cpu_cl04k", 30))[0],
            "items/equipment/extra/cpu/cl04k-xs_30x30.png"
        );
        assert_eq!(paths(Icon::Gate(12)), ["jumpgate/gate_12.png"]);
    }

    #[test]
    fn the_placeholder_is_a_1x1_png() {
        assert!(NONE.starts_with(&PNG_MAGIC));
        assert_eq!(&NONE[12..16], b"IHDR");
        assert_eq!(&NONE[16..24], [0, 0, 0, 1, 0, 0, 0, 1]);
        assert!(NONE.ends_with(b"IEND\xae\x42\x60\x82"));
    }

    #[test]
    fn only_plain_ids_pass() {
        assert!(valid_id("ammunition_laser_ucb-100"));
        assert!(valid_id("13"));
        for bad in ["", "..", "a/b", "a%2fb", "A_B", "x.png", "a\\b"] {
            assert!(!valid_id(bad), "{bad}");
        }
    }
}
