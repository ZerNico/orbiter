//! NaNaClient, a third-party DarkOrbit client, as a window on an account's session.
//!
//! The client is started with the account's session and licence key, and with a SOCKS5 proxy on
//! 127.0.0.1 ([`relay`]) as its proxy:
//!
//! ```text
//! <client> <server> <dosid> <key> 127.0.0.1:<port>:<user>:<password>
//! ```
//!
//! Its web traffic (the login pages, the CDN, its licence check) goes on through the relay, out
//! through the account's proxy if it has one. Its game connection never reaches a game server:
//! the relay hands it to the account's [`Viewer`], which shows it the bot's own connection. The
//! bot plays on whatever the window does, and closing it changes nothing for the bot.
//!
//! The settings ([`NanaSettings`], `nana.json`) are for every account: where the client is and
//! the key, which is never sent back to the UI.

use std::io;
use std::path::{Path, PathBuf};
use std::process::Stdio;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;

use crate::AbortOnDrop;
use crate::api::NanaView;
use crate::game::viewer::Viewer;
use crate::proxy::{Proxy, serve_local, socks5_accept, socks5_reply};

/// Where the client's downloads are listed.
pub const VERSIONS: &str = "https://validation.ariaom.com/version";

/// The client's settings, for every account.
#[derive(Serialize, Deserialize, Clone, Default, PartialEq, Eq)]
#[serde(rename_all = "camelCase", default)]
pub struct NanaSettings {
    /// The client's executable (or its macOS app).
    pub path: String,
    /// The NaNaClient licence key, `XXXX-XXXX-XXXX-XXXX`.
    pub key: String,
}

impl NanaSettings {
    pub fn view(&self, available: bool) -> NanaView {
        NanaView {
            path: self.path.clone(),
            has_key: !self.key.is_empty(),
            available,
        }
    }
}

/// A key as the client takes them: four groups of four letters or digits.
pub fn valid_key(key: &str) -> bool {
    let groups: Vec<&str> = key.split('-').collect();
    groups.len() == 4
        && groups
            .iter()
            .all(|g| g.len() == 4 && g.chars().all(|c| c.is_ascii_alphanumeric()))
}

/// The executable to run for `path`: a launcher's game beside it (`game/NaNaClient.exe`), a
/// macOS app's binary, or the path itself.
pub fn resolve(path: &Path) -> Option<PathBuf> {
    let name = path.file_name()?.to_string_lossy().to_lowercase();
    if name.ends_with(".app") && path.is_dir() {
        let macos = path.join("Contents/MacOS");
        return std::fs::read_dir(macos)
            .ok()?
            .flatten()
            .map(|e| e.path())
            .find(|p| p.is_file());
    }
    if name.contains("launcher")
        && let Some(game) = path.parent().map(|d| d.join("game/NaNaClient.exe"))
        && game.is_file()
    {
        return Some(game);
    }
    path.is_file().then(|| path.to_owned())
}

/// The client's command line: the session, the key and the relay.
pub fn arguments(server: &str, dosid: &str, key: &str, relay: &Relay) -> Vec<String> {
    vec![
        server.to_owned(),
        dosid.to_owned(),
        key.to_owned(),
        format!("127.0.0.1:{}:{}:{}", relay.port, relay.user, relay.password),
    ]
}

/// Starts the client, its output going to the account's log with the session and the key left
/// out. It's killed when the handle is dropped.
pub fn launch(exe: &Path, args: &[String], account: &str) -> io::Result<tokio::process::Child> {
    let mut command = tokio::process::Command::new(exe);
    command
        .args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    if let Some(dir) = exe.parent() {
        command.current_dir(dir);
    }
    if std::env::var_os("DOSM_USER_AGENT").is_none() {
        command.env("DOSM_USER_AGENT", "Unity");
    }
    let mut child = command.spawn()?;
    let secrets = [(args[1].clone(), "<dosid>"), (args[2].clone(), "<license>")];
    let pipes: [Option<Box<dyn tokio::io::AsyncRead + Send + Unpin>>; 2] = [
        child.stdout.take().map(|p| Box::new(p) as _),
        child.stderr.take().map(|p| Box::new(p) as _),
    ];
    for pipe in pipes.into_iter().flatten() {
        let (account, secrets) = (account.to_owned(), secrets.clone());
        tokio::spawn(async move {
            let mut lines = BufReader::new(pipe).lines();
            while let Ok(Some(mut line)) = lines.next_line().await {
                for (secret, mask) in &secrets {
                    if !secret.is_empty() {
                        line = line.replace(secret.as_str(), mask);
                    }
                }
                tracing::info!(account = %account, "NaNaClient: {line}");
            }
        });
    }
    Ok(child)
}

/// A SOCKS5 proxy on 127.0.0.1 for the client: its credentials, and the port. It stops when
/// dropped.
pub struct Relay {
    pub port: u16,
    pub user: String,
    pub password: String,
    _task: AbortOnDrop,
}

/// Whether a connection the client asks for is its game connection: anything but the web, and
/// the game servers' names in any case.
pub fn game_target(host: &str, port: u16) -> bool {
    let host = host.to_lowercase();
    host.contains("gameserver") || host.contains("infinicast") || !matches!(port, 80 | 443)
}

/// Starts the client's relay: the game connection to `viewer`, the rest out through `proxy`.
pub fn relay(viewer: Arc<Viewer>, proxy: Option<Proxy>) -> io::Result<Relay> {
    let user = crate::store::random_id();
    let password = crate::store::hex(&crate::store::random_bytes::<12>());
    let (u, p) = (user.clone(), password.clone());
    let (at, task) = serve_local("NaNaClient relay", move |client| {
        let (viewer, proxy, u, p) = (Arc::clone(&viewer), proxy.clone(), u.clone(), p.clone());
        async move { socks(client, &viewer, proxy.as_ref(), &u, &p).await }
    })?;
    Ok(Relay {
        port: at.port(),
        user,
        password,
        _task: task,
    })
}

/// One client connection: SOCKS5 with a username and password, then a `CONNECT` to its game
/// connection or out.
async fn socks(
    mut client: TcpStream,
    viewer: &Viewer,
    proxy: Option<&Proxy>,
    user: &str,
    password: &str,
) -> io::Result<()> {
    let (host, port) = socks5_accept(&mut client, Some((user, password))).await?;
    if game_target(&host, port) {
        client.write_all(&socks5_reply(0)).await?;
        let why = viewer.serve(client).await;
        tracing::info!(account = %viewer.account(), "NaNaClient's game connection ended: {why}");
        return Ok(());
    }
    match crate::proxy::connect_to(proxy, &host, port).await {
        Ok(mut upstream) => {
            client.write_all(&socks5_reply(0)).await?;
            tokio::io::copy_bidirectional(&mut client, &mut upstream).await?;
            Ok(())
        }
        Err(e) => {
            client.write_all(&socks5_reply(4)).await?;
            Err(e)
        }
    }
}

/// The client's download for this machine, from [`VERSIONS`]: its version and address.
pub async fn download() -> Result<(String, String), String> {
    let os = if cfg!(windows) {
        "windows"
    } else if cfg!(target_os = "macos") {
        "mac"
    } else {
        "linux"
    };
    let asked = async {
        let json: serde_json::Value = reqwest::get(VERSIONS).await?.json().await?;
        Ok::<_, reqwest::Error>(json)
    };
    let json = tokio::time::timeout(std::time::Duration::from_secs(15), asked)
        .await
        .map_err(|_| "NaNaClient's site didn't answer in 15 s".to_owned())?
        .map_err(|e| format!("NaNaClient's site: {e}"))?;
    let version = json["version"].as_str().unwrap_or("").to_owned();
    let url = json["download"][os]
        .as_str()
        .ok_or_else(|| format!("NaNaClient has no download for {os}"))?;
    Ok((version, url.to_owned()))
}

#[cfg(test)]
mod tests {
    use tokio::io::AsyncReadExt;

    use super::*;

    #[test]
    fn checks_keys() {
        assert!(valid_key("W24C-KY58-FXWA-E7MM"));
        assert!(!valid_key("W24C-KY58-FXWA"));
        assert!(!valid_key("W24C-KY58-FXWA-E7M!"));
        assert!(!valid_key(""));
    }

    #[test]
    fn only_the_web_goes_out() {
        assert!(!game_target("www.darkorbit.com", 443));
        assert!(!game_target("validation.ariaom.com", 443));
        assert!(game_target("1.2.3.4", 8080));
        assert!(game_target("1.2.3.4", 6001));
        assert!(game_target("int1-gameserver.example", 443));
    }

    #[test]
    fn finds_the_game_behind_a_launcher() {
        let dir = crate::store::TestDir::new();
        std::fs::create_dir_all(dir.join("game")).unwrap();
        let launcher = dir.join("NaNa Launcher.exe");
        std::fs::write(&launcher, b"").unwrap();
        assert_eq!(resolve(&launcher), Some(launcher.clone()));
        std::fs::write(dir.join("game/NaNaClient.exe"), b"").unwrap();
        assert_eq!(resolve(&launcher), Some(dir.join("game/NaNaClient.exe")));
        assert_eq!(resolve(&dir.join("missing")), None);
    }

    /// Opens a SOCKS5 connection to `host:port` through the relay with `user`/`password`; the
    /// reply code, or the auth's refusal.
    async fn through(relay: &Relay, password: &str, host: &str, port: u16) -> (TcpStream, u8) {
        let mut s = TcpStream::connect(("127.0.0.1", relay.port)).await.unwrap();
        s.write_all(&[5, 1, 2]).await.unwrap();
        let mut answer = [0u8; 2];
        s.read_exact(&mut answer).await.unwrap();
        assert_eq!(answer, [5, 2]);
        let login = crate::proxy::socks5_login(&relay.user, password);
        s.write_all(&login).await.unwrap();
        s.read_exact(&mut answer).await.unwrap();
        if answer != [1, 0] {
            return (s, 0xff);
        }
        let mut request = vec![5, 1, 0, 3, host.len() as u8];
        request.extend_from_slice(host.as_bytes());
        request.extend_from_slice(&port.to_be_bytes());
        s.write_all(&request).await.unwrap();
        let mut reply = [0u8; 10];
        s.read_exact(&mut reply).await.unwrap();
        (s, reply[1])
    }

    #[tokio::test]
    async fn hands_the_game_connection_to_the_viewer() {
        use orbiter_protocol::frame::{FrameDecoder, FrameEncoder};
        use orbiter_protocol::{Message, VersionCommand, VersionRequest};

        let viewer = Arc::new(Viewer::new("a"));
        viewer.reset(tokio::sync::mpsc::unbounded_channel().0);
        let version = Message::VersionCommand(VersionCommand {
            version: "hash".into(),
            equal: true,
        });
        viewer.push(&version.encode());
        let relay = relay(Arc::clone(&viewer), None).unwrap();
        assert_eq!(through(&relay, "wrong", "x", 1).await.1, 0xff);

        let (mut game, code) =
            through(&relay, &relay.password, "eu-gameserver.example", 8080).await;
        assert_eq!(code, 0);
        let frame = FrameEncoder::default().frame(&Message::VersionRequest(VersionRequest {
            version: "hash".into(),
        }));
        game.write_all(&frame).await.unwrap();
        let mut decoder = FrameDecoder::default();
        let answer = loop {
            if let Some(message) = decoder.next_message().unwrap() {
                break message;
            }
            assert_ne!(game.read_buf(decoder.buf_mut()).await.unwrap(), 0);
        };
        assert_eq!(answer, version);
    }
}
