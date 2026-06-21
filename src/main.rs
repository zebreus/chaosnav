//! chaosnav — a live, located event map.
//!
//! Dioxus 0.7 **fullstack** app: one crate → a `web` client (WASM) that renders
//! the map and a `server` (Axum) that imports the IMDF venue and serves it.
//!
//! ```sh
//! dx serve  --platform web        # dev server, hot reload
//! dx bundle --platform web -r     # production bundle (server binary + public/)
//! ```
//!
//! Module map:
//!   - [`model`]    — shared, already-projected data types + the projection.
//!   - [`imdf`]     — server-only IMDF importer (GeoJSON → projected SVG paths).
//!   - [`api`]      — server functions (the client/server boundary).
//!   - [`ui`]       — the map view + per-floor polygon layer.
//!   - [`viewport`] — pure viewBox/zoom/fly + unit-class helpers.
//!   - [`search`]   — substring search over units and POI markers.
//!   - [`geo`]      — browser geolocation (web only).
//!
//! What works today (MVP build-order slices 1–4): IMDF import + SVG render of the
//! active level, level switching, search-and-fly-to across floors, a geolocation
//! you-are-here dot + accuracy circle, and a live schedule bound to real rooms.

use dioxus::prelude::*;
use serde::{Deserialize, Serialize};

mod api;
mod geo;
mod model;
mod search;
mod ui;
mod viewport;

#[cfg(feature = "server")]
mod imdf;

use ui::MapView;

const FAVICON: Asset = asset!("/assets/favicon.ico");
const MAIN_CSS: Asset = asset!("/assets/main.css");

fn main() {
    dioxus::launch(App);
}

#[derive(Clone, Routable, Debug, PartialEq, Serialize, Deserialize)]
enum Route {
    #[route("/")]
    MapView {},
}

#[component]
fn App() -> Element {
    rsx! {
        document::Link { rel: "icon", href: FAVICON }
        document::Stylesheet { href: MAIN_CSS }
        Router::<Route> {}
    }
}
