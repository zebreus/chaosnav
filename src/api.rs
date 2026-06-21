//! Public server functions — the attendee-facing client/server boundary.
//!
//! Each `#[get]` compiles to an Axum handler on the server and a fetch stub on the
//! WASM client. Both read from [`crate::live`]'s shared state: the hot-swappable
//! venue and the cached schedule [`Snapshot`] the importer keeps fresh.

use crate::model::{Snapshot, Venue};
use dioxus::prelude::*;

/// The active venue (parsed + projected on the server, hot-swappable by the admin).
#[get("/api/venue")]
pub async fn get_venue() -> ServerFnResult<Venue> {
    Ok((*crate::live::state().await.venue()).clone())
}

/// The live schedule snapshot: rooms already resolved to map units via the admin
/// bindings, plus a `generated_at` stamp so the client can show a stale badge.
#[get("/api/schedule")]
pub async fn get_schedule() -> ServerFnResult<Snapshot> {
    Ok((*crate::live::state().await.snapshot()).clone())
}
