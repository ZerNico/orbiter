//! The desktop app: Orbiter's server runs inside it, and its window shows the UI from that
//! server, the same way a browser does with Docker. The window gets no Tauri permissions. A
//! login's captcha opens a window of its own (`captcha`); a link the UI opens in a new tab opens
//! in the system's browser.

// No console window next to the app on Windows, in release builds.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod captcha;

use std::error::Error;
use std::path::PathBuf;
use std::sync::Arc;

use orbiter_server::{Config, Server};
use tauri::webview::NewWindowResponse;
use tauri::window::Color;
use tauri::{App, Manager, Url, WebviewUrl, WebviewWindowBuilder};
use tokio::net::TcpListener;

/// The installed app takes any free port the OS gives it (port 0), so it never clashes with
/// another program; a second copy is kept out by the data folder's lock, not the port. A dev
/// build keeps a fixed one, as Vite passes /api on to it and has to know where.
const ADDRESS: &str = if cfg!(debug_assertions) {
    "127.0.0.1:7417"
} else {
    "127.0.0.1:0"
};

fn main() {
    orbiter_server::init_logging();

    tauri::Builder::default()
        .setup(open)
        .run(tauri::generate_context!())
        .expect("Orbiter failed to start");
}

fn open(app: &mut App) -> Result<(), Box<dyn Error>> {
    let server = Server::open(Config {
        data_dir: data_dir(app)?,
        password: None,
        without_login: false,
        manual_captcha: Some(Arc::new(captcha::CaptchaWindow(app.handle().clone()))),
        desktop: true,
    })?;
    // Bound before the window opens, so it can't show something else listening on the port.
    let listener = tauri::async_runtime::block_on(TcpListener::bind(ADDRESS))?;
    let address = listener.local_addr()?;
    let code = server.issue_code();
    tauri::async_runtime::spawn(async move {
        if let Err(e) = server.serve(listener).await {
            tracing::error!("the server stopped: {e}");
        }
    });

    // In development the window shows Vite's hot-reloading UI, which passes /api on to us.
    let origin = match &app.config().build.dev_url {
        Some(url) if cfg!(debug_assertions) => url.clone(),
        _ => format!("http://{address}").parse::<Url>()?,
    };
    // The code logs the window in, so it never shows a login page.
    let url = origin.join(&format!("api/auth/code?c={code}"))?;
    WebviewWindowBuilder::new(app, "main", WebviewUrl::External(url))
        .title("Orbiter")
        .inner_size(1280.0, 800.0)
        .min_inner_size(900.0, 560.0)
        .background_color(Color(12, 12, 14, 255))
        .on_new_window(|url, _| {
            open_in_browser(&url);
            NewWindowResponse::Deny
        })
        .build()?;
    Ok(())
}

/// Opens a web link in the system's browser.
fn open_in_browser(url: &Url) {
    if !matches!(url.scheme(), "http" | "https") {
        return;
    }
    let url = url.as_str();
    let opened = if cfg!(target_os = "macos") {
        std::process::Command::new("open").arg(url).spawn()
    } else if cfg!(windows) {
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", url])
            .spawn()
    } else {
        std::process::Command::new("xdg-open").arg(url).spawn()
    };
    if let Err(e) = opened {
        tracing::warn!("opening {url} in the browser: {e}");
    }
}

/// The OS's folder for app data; a dev build uses its own, so it never touches real accounts.
fn data_dir(app: &App) -> tauri::Result<PathBuf> {
    let dir = app.path().app_data_dir()?;
    if !cfg!(debug_assertions) {
        return Ok(dir);
    }
    let mut name = dir.file_name().unwrap_or_default().to_owned();
    name.push("-dev");
    Ok(dir.with_file_name(name))
}
