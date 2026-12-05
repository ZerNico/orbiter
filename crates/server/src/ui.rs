//! Serves the built web UI (`apps/web/dist`). Release builds carry it inside the binary; debug
//! builds read it from disk, so `cargo run` serves whatever `pnpm -C apps/web build` last made.
//!
//! Never behind the session: the page itself is public, only the API needs a login.

use axum::body::Body;
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{StatusCode, Uri};
use axum::response::{IntoResponse, Response};
use rust_embed::RustEmbed;

#[derive(RustEmbed)]
#[folder = "../../apps/web/dist"]
#[allow_missing = true]
struct Dist;

pub async fn serve(uri: Uri) -> Response {
    let path = uri.path().trim_start_matches('/');
    if path.starts_with("api/") {
        return StatusCode::NOT_FOUND.into_response();
    }
    if let Some(response) = file(path) {
        return response;
    }
    // Anything else is a page of the app, which the UI's router shows.
    file("index.html").unwrap_or_else(|| {
        let hint = "The UI isn't built. Run `pnpm -C apps/web build`, or use `pnpm dev`.";
        (StatusCode::NOT_FOUND, hint).into_response()
    })
}

fn file(path: &str) -> Option<Response> {
    let file = Dist::get(path)?;
    // Vite puts a hash in every asset's name, so those never change; index.html does.
    let cache = if path.starts_with("assets/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-cache"
    };
    let response = Response::builder()
        .header(CONTENT_TYPE, file.metadata.mimetype())
        .header(CACHE_CONTROL, cache)
        .body(Body::from(file.data))
        .expect("the headers are valid");
    Some(response)
}
