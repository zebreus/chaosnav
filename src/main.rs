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
//!   - [`db`]       — server-only Turso persistence (settings/bindings/sessions).
//!   - [`live`]     — server-only runtime: venue state + schedule importer.
//!   - [`api`]      — public server functions (the client/server boundary).
//!   - [`admin`]    — the `/admin` console + its server functions.
//!   - [`ui`]       — the map view + per-floor polygon layer.
//!   - [`viewport`] — pure viewBox/zoom/fly + unit-class helpers.
//!   - [`search`]   — substring search over units and POI markers.
//!   - [`geo`]      — browser geolocation (web only).
//!
//! All six MVP slices ship: IMDF import + SVG render, level switching,
//! search-and-fly across floors, a geolocation you-are-here dot, a Turso-backed
//! live schedule (frab importer → cached snapshot → poll → stale badge), the admin
//! binding console, and a service-worker PWA offline layer.

use dioxus::prelude::*;
use serde::{Deserialize, Serialize};

mod api;
mod geo;
mod model;
mod search;
mod ui;
mod viewport;

#[cfg(feature = "server")]
mod db;
#[cfg(feature = "server")]
mod imdf;
#[cfg(feature = "server")]
mod live;

mod admin;

use admin::Admin;
use ui::MapView;

const FAVICON: Asset = asset!("/assets/favicon.ico");
const MAIN_CSS: Asset = asset!("/assets/main.css");

// The PWA service worker and manifest are served at the site *root* (not under the
// hashed `/assets/` path) so the worker's scope covers the whole app and can make
// the map work offline. Embedded into the server binary and served by `main`.
#[cfg(feature = "server")]
const SW_JS: &str = include_str!("../assets/sw.js");
#[cfg(feature = "server")]
const MANIFEST: &str = include_str!("../assets/manifest.webmanifest");

/// Web (wasm) entry: hydrate the client.
#[cfg(not(feature = "server"))]
fn main() {
    dioxus::launch(App);
}

/// Server entry: the standard Dioxus router, plus root-scoped `/sw.js` and the web
/// manifest so the PWA service worker can control the whole origin.
#[cfg(feature = "server")]
fn main() {
    use dioxus::server::axum::{http::header, response::IntoResponse, routing::get, Router};
    dioxus::server::serve(|| async {
        let app: Router = dioxus::server::router(App)
            .route(
                "/sw.js",
                get(|| async {
                    ([(header::CONTENT_TYPE, "text/javascript")], SW_JS).into_response()
                }),
            )
            .route(
                "/manifest.webmanifest",
                get(|| async {
                    ([(header::CONTENT_TYPE, "application/manifest+json")], MANIFEST).into_response()
                }),
            );
        Ok(app)
    });
}

#[derive(Clone, Routable, Debug, PartialEq, Serialize, Deserialize)]
enum Route {
    #[route("/")]
    MapView {},
    /// Organizer console: room↔unit bindings, content settings, map reload.
    #[route("/admin")]
    Admin {},
}

#[component]
fn App() -> Element {
    // Register the service worker (web only; a no-op on the server render). This is
    // what makes the app installable and the map available offline.
    use_future(|| async {
        let _ = document::eval(
            "if ('serviceWorker' in navigator) { navigator.serviceWorker.register('/sw.js').catch(() => {}); }",
        );
    });

    rsx! {
        document::Link { rel: "icon", href: FAVICON }
        document::Link { rel: "manifest", href: "/manifest.webmanifest" }
        document::Meta { name: "theme-color", content: "#0e1116" }
        document::Stylesheet { href: MAIN_CSS }
        Router::<Route> {}
    }
}
