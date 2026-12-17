//! `/api/ws`: after login, everything goes over this socket. The client sends calls; the
//! server answers each by id and pushes the settings as they change and the accounts as the
//! topics it subscribed to ([`Feed`]). Each socket has its own feed, gone with it.

use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket};
use axum::extract::{State, WebSocketUpgrade};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use tokio::sync::broadcast::error::RecvError;

use crate::api::{ApiError, Call, ClientMsg, PROTOCOL, Reply, ServerMsg};
use crate::feed::{FLUSH_EVERY, Feed};
use crate::fleet::Subscription;
use crate::{App, Authed};

/// Reverse proxies close sockets that stay quiet (nginx after 60s).
const PING_EVERY: Duration = Duration::from_secs(30);
const MAX_MESSAGE: usize = 1 << 20;

pub async fn upgrade(
    _: Authed,
    State(app): State<Arc<App>>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Response {
    // Browsers allow cross-origin WebSockets, so check that the page is ours.
    if !same_origin(&headers) {
        return StatusCode::FORBIDDEN.into_response();
    }
    ws.max_message_size(MAX_MESSAGE)
        .on_upgrade(move |socket| session(app, socket))
}

/// The `Origin` (if any; non-browser clients send none) names the host the request was sent to.
fn same_origin(headers: &HeaderMap) -> bool {
    let Some(origin) = headers.get(header::ORIGIN).and_then(|o| o.to_str().ok()) else {
        return true;
    };
    let origin_host = origin.split_once("://").map_or(origin, |(_, host)| host);
    headers
        .get(header::HOST)
        .is_some_and(|host| host == origin_host)
}

async fn session(app: Arc<App>, mut socket: WebSocket) {
    let Subscription {
        snapshot,
        accounts,
        mut events,
    } = app.fleet.subscribe();
    let mut feed = Feed::new(accounts);
    if send(&mut socket, &ServerMsg::Hello { protocol: PROTOCOL })
        .await
        .is_err()
        || send(
            &mut socket,
            &ServerMsg::Fleet {
                event: Box::new(snapshot),
            },
        )
        .await
        .is_err()
    {
        return;
    }
    let mut ping = tokio::time::interval(PING_EVERY);
    // What waited for its turn goes out at the latest this much after it.
    let mut flush = tokio::time::interval(FLUSH_EVERY);
    flush.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
    loop {
        let result = tokio::select! {
            message = socket.recv() => match message {
                Some(Ok(Message::Text(text))) => handle(&app, &mut socket, &mut feed, &text).await,
                Some(Ok(_)) => Ok(()),
                Some(Err(_)) | None => return,
            },
            event = events.recv() => match event {
                Ok(event) => send_all(&mut socket, feed.event(event, Instant::now())).await,
                // Too far behind: what was missed is gone, so on from the state now, the settings
                // again and the topics as patches of what this socket was sent.
                Err(RecvError::Lagged(missed)) => {
                    tracing::debug!("a UI fell {missed} updates behind");
                    let Subscription { snapshot, accounts, events: now } = app.fleet.subscribe();
                    events = now;
                    feed.resync(accounts);
                    send(&mut socket, &ServerMsg::Fleet { event: Box::new(snapshot) }).await
                }
                Err(RecvError::Closed) => return,
            },
            _ = ping.tick() => socket.send(Message::Ping(Default::default())).await,
            _ = flush.tick() => send_all(&mut socket, feed.flush(Instant::now())).await,
        };
        if result.is_err() {
            return;
        }
    }
}

async fn handle(
    app: &App,
    socket: &mut WebSocket,
    feed: &mut Feed,
    text: &str,
) -> Result<(), axum::Error> {
    let (id, call) = match serde_json::from_str::<ClientMsg>(text) {
        Ok(ClientMsg::Call { id, call }) => (id, call),
        // Answer the call's id if there is one, so the UI doesn't wait on it forever; 0 if not.
        Err(e) => {
            tracing::warn!("bad message from the UI: {e}");
            let id = serde_json::from_str::<serde_json::Value>(text)
                .ok()
                .and_then(|v| v["id"].as_u64())
                .and_then(|id| u32::try_from(id).ok())
                .unwrap_or(0);
            let error = ApiError::new(format!("Bad message: {e}"));
            return send(socket, &ServerMsg::Error { id, error }).await;
        }
    };
    let fleet = &app.fleet;
    let result = match call {
        Call::Subscribe { topics } => {
            send_all(socket, feed.subscribe(topics, Instant::now())).await?;
            Ok(Reply::Subscribe {})
        }
        // Over the network, so awaited here (15 s at most), not under the fleet's lock.
        Call::TestCaptchaKey { api_key, api_url } => fleet.test_captcha_key(api_key, api_url).await,
        Call::NanaDownload {} => fleet.nana_download().await,
        Call::TestProxy { id, proxy } => fleet.test_proxy(id, proxy).await,
        // Sealing and opening a backup take a moment: not under the fleet's lock.
        Call::ExportAccounts { password } => fleet.export_accounts(password).await,
        Call::ReadBackup { file, password } => fleet.read_backup(file, password).await,
        Call::ImportAccounts {
            file,
            password,
            groups,
        } => (fleet.import_accounts(file, password, &groups)).await,
        // Asks the website for each account (2 min at most), not under the fleet's lock.
        Call::RedeemVoucherAll { code } => fleet.redeem_voucher_all(&code).await,
        // Waits for the game's answers (12 s at most), not under the fleet's lock.
        Call::ApplyToClan { profile } => fleet.apply_to_clan(&profile).await,
        // Asks the website (45 s at most), not under the fleet's lock.
        Call::RefreshPlayerName { profile, player } => {
            fleet.refresh_player_name(&profile, player).await
        }
        call => fleet.call(call),
    };
    let reply = match result {
        Ok(reply) => ServerMsg::Reply { id, reply },
        Err(error) => ServerMsg::Error { id, error },
    };
    send(socket, &reply).await
}

async fn send_all(socket: &mut WebSocket, messages: Vec<ServerMsg>) -> Result<(), axum::Error> {
    for message in &messages {
        send(socket, message).await?;
    }
    Ok(())
}

async fn send(socket: &mut WebSocket, message: &ServerMsg) -> Result<(), axum::Error> {
    let json = serde_json::to_string(message).expect("API types always serialize");
    socket.send(Message::Text(json.into())).await
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn headers(origin: Option<&'static str>, host: &'static str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert(header::HOST, HeaderValue::from_static(host));
        if let Some(origin) = origin {
            headers.insert(header::ORIGIN, HeaderValue::from_static(origin));
        }
        headers
    }

    #[test]
    fn origin_must_match_host() {
        assert!(same_origin(&headers(
            Some("http://localhost:5174"),
            "localhost:5174"
        )));
        assert!(same_origin(&headers(None, "127.0.0.1:7419")));
        assert!(!same_origin(&headers(
            Some("https://evil.example"),
            "127.0.0.1:7419"
        )));
        assert!(!same_origin(&headers(
            Some("http://127.0.0.1:5174"),
            "127.0.0.1:7419"
        )));
    }
}
