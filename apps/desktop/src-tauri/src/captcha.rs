//! Manual (your browser): a login's captcha solved in a window of the app.
//!
//! The window opens the real `https://www.darkorbit.com/`, where a script run before the page's
//! own replaces it with just the widget (the sitekey and data the server read), so hCaptcha sees
//! the site it's set up for; the solved widget goes to `orbiter-captcha://done?t=<token>`, which
//! is caught here and never loaded. The window is private (no cookies kept) and closes when
//! solved, when the server stops waiting, or by hand, which fails the solve.
//!
//! For an account with a proxy, the window goes through it too: by a relay on
//! 127.0.0.1 (a webview can't give a proxy its password), open as long as the window.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, Mutex};

use orbiter_server::captcha::{self, Challenge, Failure, ManualSolver, Solving};
use orbiter_server::proxy::{self, Relay};
use tauri::{AppHandle, Url, WebviewUrl, WebviewWindow, WebviewWindowBuilder, WindowEvent};
use tokio::sync::oneshot;

pub struct CaptchaWindow(pub AppHandle);

type Answer = Arc<Mutex<Option<oneshot::Sender<Result<String, Failure>>>>>;

impl ManualSolver for CaptchaWindow {
    fn solve(&self, challenge: Challenge) -> Solving {
        let app = self.0.clone();
        Box::pin(async move {
            let (send, answer) = oneshot::channel();
            let send: Answer = Arc::new(Mutex::new(Some(send)));
            let relay = match challenge.proxy.clone() {
                Some(p) => Some(proxy::relay(p).map_err(|e| {
                    Failure::fatal(format!(
                        "the captcha window's proxy relay didn't start: {e}"
                    ))
                })?),
                None => None,
            };
            let window = open(&app, &challenge, relay.as_ref(), &send)
                .map_err(|e| Failure::fatal(format!("the captcha window didn't open: {e}")))?;
            let on_close = Arc::clone(&send);
            window.on_window_event(move |event| {
                if let WindowEvent::Destroyed = event {
                    answer_with(
                        &on_close,
                        Err(Failure::fatal(
                            "The captcha window was closed before the captcha was solved.",
                        )),
                    );
                }
            });
            // Closed however this ends, the server's timeout dropping it included.
            let _close = CloseOnDrop(window);
            answer
                .await
                .unwrap_or_else(|_| Err(Failure::fatal("the captcha window is gone")))
        })
    }
}

fn open(
    app: &AppHandle,
    challenge: &Challenge,
    relay: Option<&Relay>,
    send: &Answer,
) -> Result<WebviewWindow, String> {
    static NEXT: AtomicU32 = AtomicU32::new(0);
    let label = format!("captcha-{}", NEXT.fetch_add(1, Ordering::Relaxed));
    let page: Url = challenge.page_url.parse().map_err(|e| format!("{e}"))?;
    let send = Arc::clone(send);
    let mut builder = WebviewWindowBuilder::new(app, label, WebviewUrl::External(page));
    if let Some(relay) = relay {
        builder = builder.proxy_url(relay.url.parse().map_err(|e| format!("{e}"))?);
    }
    builder
        .title(format!("Captcha · {}", challenge.account))
        .inner_size(520.0, 720.0)
        .center()
        .focused(true)
        .incognito(true)
        .initialization_script(captcha::window_script(challenge))
        .on_navigation(move |url| match captcha::token_of(url.as_str()) {
            Some(token) => {
                answer_with(&send, Ok(token));
                false
            }
            None => url.scheme() != "orbiter-captcha",
        })
        .build()
        .map_err(|e| e.to_string())
}

fn answer_with(send: &Answer, result: Result<String, Failure>) {
    if let Some(send) = send.lock().unwrap().take() {
        let _ = send.send(result);
    }
}

struct CloseOnDrop(WebviewWindow);

impl Drop for CloseOnDrop {
    fn drop(&mut self) {
        let _ = self.0.destroy();
    }
}
