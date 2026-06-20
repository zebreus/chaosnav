//! chaosnav — a live, located event map.
//!
//! This is a Dioxus 0.7 **fullstack** application. A single crate compiles to two
//! binaries:
//!   * the `web` client (WASM) that renders the map UI in the browser, and
//!   * the `server` (Axum) that renders the initial HTML and hosts the server
//!     functions below.
//!
//! Run it with the Dioxus CLI (`dx`):
//!
//! ```sh
//! dx serve --platform web        # dev server, hot reload
//! dx bundle --platform web -r    # production bundle (server binary + public/)
//! ```

use dioxus::prelude::*;
use serde::{Deserialize, Serialize};

// `asset!` content-hashes these files and makes them available to both builds.
const FAVICON: Asset = asset!("/assets/favicon.ico");
const MAIN_CSS: Asset = asset!("/assets/main.css");

fn main() {
    dioxus::launch(App);
}

/// App routes. Deep-linkable so a pinned POI / level can be shared by URL later.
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

/// One live schedule entry, bound to a map room. In the real system this is
/// produced by the schedule importer (pretalx/frab/Hub) and bound to an IMDF
/// feature via the admin UI. Here it is a stub so the live-content pipeline
/// (server fn → client poll) is wired end to end from day one.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ScheduleEntry {
    room: String,
    title: String,
}

#[component]
fn MapView() -> Element {
    // Live content, polled from the server function.
    let schedule = use_resource(get_schedule);
    // Manual floor selector — the browser Geolocation API can't tell us the floor.
    let mut level = use_signal(|| 0i32);

    rsx! {
        header { class: "topbar",
            h1 { "chaosnav" }
            span { class: "tagline", "live, located event map" }
        }
        main { class: "layout",
            // Placeholder for the SVG map canvas (rendered from IMDF, active level only).
            section { class: "map",
                p { class: "map-placeholder", "map renders here — level {level}" }
            }
            aside { class: "sidebar",
                div { class: "levels",
                    button { onclick: move |_| level += 1, "Level up" }
                    span { class: "level-readout", "L{level}" }
                    button { onclick: move |_| level -= 1, "Level down" }
                }
                div { class: "live",
                    h2 { "Now" }
                    match &*schedule.read() {
                        Some(Ok(entries)) => rsx! {
                            ul {
                                for entry in entries.iter() {
                                    li {
                                        strong { "{entry.room}" }
                                        " — {entry.title}"
                                    }
                                }
                            }
                        },
                        Some(Err(_)) => rsx! {
                            p { class: "stale", "couldn't reach the server — retrying" }
                        },
                        None => rsx! { p { "loading…" } },
                    }
                }
            }
        }
    }
}

/// Live schedule snapshot. In production this serves the importer's cached state
/// (regenerated on each import and CDN-cached for clients to poll). Stubbed here.
#[get("/api/schedule")]
async fn get_schedule() -> ServerFnResult<Vec<ScheduleEntry>> {
    Ok(vec![
        ScheduleEntry { room: "Saal 1".into(), title: "Opening Event".into() },
        ScheduleEntry { room: "Saal Granville".into(), title: "Keynote".into() },
        ScheduleEntry { room: "Saal Zuse".into(), title: "Lightning Talks".into() },
    ])
}
