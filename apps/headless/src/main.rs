//! `orbiter-headless`: runs the server without a window, for Docker and development.
//!
//! Configured by environment variables:
//! - `ORBITER_BIND`: address to listen on (default `127.0.0.1:7419`)
//! - `ORBITER_DATA`: data directory (default `./data`)
//! - `ORBITER_PASSWORD`: operator password; required unless bound to loopback
//! - `ORBITER_AUTH=none`: no login at all, for behind a reverse proxy that does it (Authelia)

use std::io;
use std::process::ExitCode;

use orbiter_server::{Config, Server};
use tokio::net::TcpListener;

const DEFAULT_BIND: &str = "127.0.0.1:7419";

#[tokio::main]
async fn main() -> ExitCode {
    orbiter_server::init_logging();

    match run().await {
        Ok(()) => ExitCode::SUCCESS,
        Err(e) => {
            tracing::error!("{e}");
            ExitCode::FAILURE
        }
    }
}

async fn run() -> io::Result<()> {
    let env = |name| std::env::var(name).ok().filter(|v| !v.is_empty());
    let password = env("ORBITER_PASSWORD");
    let without_login = match env("ORBITER_AUTH").as_deref() {
        None => false,
        Some("none") => true,
        Some(other) => {
            return Err(io::Error::other(format!(
                "ORBITER_AUTH={other}: the only value is `none`"
            )));
        }
    };
    let data_dir = env("ORBITER_DATA").unwrap_or_else(|| "data".into()).into();

    let listener =
        TcpListener::bind(env("ORBITER_BIND").as_deref().unwrap_or(DEFAULT_BIND)).await?;
    let addr = listener.local_addr()?;
    if without_login {
        tracing::warn!("ORBITER_AUTH=none: no login, whoever reaches {addr} controls Orbiter");
    } else if !addr.ip().is_loopback() && password.is_none() {
        return Err(io::Error::other(format!(
            "set ORBITER_PASSWORD: {addr} is reachable from other machines"
        )));
    }

    // No screen here for a captcha window: only a captcha service solves one.
    let server = Server::open(Config {
        data_dir,
        password,
        without_login,
        manual_captcha: None,
        desktop: false,
    })?;
    tracing::info!("listening on http://{addr}");
    if !without_login {
        tracing::info!("login code: {}", server.issue_code());
    }
    tokio::select! {
        result = server.serve(listener) => result,
        () = stopped() => {
            tracing::info!("stopping");
            server.stopping();
            Ok(())
        }
    }
}

/// Ctrl+C, or SIGTERM, which is how `docker stop` asks.
async fn stopped() {
    #[cfg(unix)]
    {
        let mut term = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("SIGTERM can be watched");
        tokio::select! {
            _ = tokio::signal::ctrl_c() => {}
            _ = term.recv() => {}
        }
    }
    #[cfg(not(unix))]
    let _ = tokio::signal::ctrl_c().await;
}
