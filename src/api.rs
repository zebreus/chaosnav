//! Server functions — the client/server boundary.
//!
//! Each `#[get]` compiles to an Axum handler on the server and a fetch stub on
//! the WASM client, so the same call site works on both targets.

use crate::model::Venue;
use dioxus::prelude::*;
use serde::{Deserialize, Serialize};

/// Import and return the IMDF venue (parsed + projected on the server).
#[get("/api/venue")]
pub async fn get_venue() -> ServerFnResult<Venue> {
    Ok(crate::imdf::venue())
}

/// One live schedule entry, bound to a map room by its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScheduleEntry {
    pub time: String,
    pub title: String,
    pub room: String,
    pub speaker: String,
}

/// Live schedule snapshot. In production this serves the importer's cached state
/// (pretalx/frab → Turso → cached JSON, polled by clients). Stubbed here, but
/// bound to *real* rooms in the venue so the overlay is exercised end to end.
#[get("/api/schedule")]
pub async fn get_schedule() -> ServerFnResult<Vec<ScheduleEntry>> {
    Ok(vec![
        ScheduleEntry { time: "09:00".into(), title: "Opening Event".into(), room: "HALL 1".into(), speaker: "Orga".into() },
        ScheduleEntry { time: "10:30".into(), title: "Keynote: Indoor Maps".into(), room: "HALL 2".into(), speaker: "A. Cartographer".into() },
        ScheduleEntry { time: "12:00".into(), title: "Rust on the Web".into(), room: "112".into(), speaker: "F. Erris".into() },
        ScheduleEntry { time: "13:30".into(), title: "Lightning Talks".into(), room: "113".into(), speaker: "Various".into() },
        ScheduleEntry { time: "15:00".into(), title: "IMDF Deep Dive".into(), room: "114".into(), speaker: "S. Topo".into() },
        ScheduleEntry { time: "16:30".into(), title: "Closing".into(), room: "HALL 3".into(), speaker: "Orga".into() },
    ])
}
