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
//! What works today (MVP build-order slices 1–4):
//!   1. IMDF import + SVG render of the active level (real building data).
//!   2. Level switcher — only the active floor is rendered.
//!   3. Search over rooms / amenities / businesses; the map flies to the result.
//!   4. Geolocation "you-are-here" dot + accuracy circle; live schedule bound to
//!      real rooms and highlighted on the map.

use dioxus::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;

mod model;
use model::{Unit, Venue};

#[cfg(feature = "server")]
mod imdf;

const FAVICON: Asset = asset!("/assets/favicon.ico");
const MAIN_CSS: Asset = asset!("/assets/main.css");

/// The venue resource, shared with the map layer through context.
type VenueRes = Resource<ServerFnResult<Venue>>;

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

// ---------------------------------------------------------------------------
// Main view: state, sidebar, and the SVG map frame.
// ---------------------------------------------------------------------------

#[component]
fn MapView() -> Element {
    let venue: VenueRes = use_resource(get_venue);
    use_context_provider(|| venue);
    let schedule = use_resource(get_schedule);

    // Active floor (index into venue.levels), highlighted unit, search text.
    let mut active = use_signal(|| 0usize);
    let mut highlight = use_signal(|| None::<String>);
    let mut query = use_signal(String::new);
    // Pan/zoom: `None` = fit whole venue; `Some([x,y,w,h])` = explicit viewBox.
    let mut view = use_signal(|| None::<[f64; 4]>);
    let mut drag = use_signal(|| None::<(f64, f64)>);
    let mut svg_px = use_signal(|| (1000.0_f64, 800.0_f64));
    // Geolocation fix, already projected into venue meter-space, + accuracy (m).
    let mut location = use_signal(|| None::<[f64; 2]>);
    let mut accuracy = use_signal(|| 0.0_f64);
    let mut geo_msg = use_signal(String::new);
    // Schedule rooms resolved to unit ids, highlighted live on the map.
    let mut live = use_signal(HashSet::<String>::new);
    let mut inited = use_signal(|| false);

    // Once the venue loads, default to the ground floor (ordinal 0) and resolve
    // the schedule's room strings to unit ids for the live overlay.
    use_effect(move || {
        let vb = venue.read();
        let Some(Ok(v)) = vb.as_ref() else { return };
        if !inited() {
            let ground = v.levels.iter().position(|l| l.ordinal == 0).unwrap_or(0);
            active.set(ground);
            inited.set(true);
        }
        if let Some(Ok(entries)) = schedule.read().as_ref() {
            let set: HashSet<String> = entries
                .iter()
                .filter_map(|e| find_unit(v, &e.room).map(|(_, u)| u.id.clone()))
                .collect();
            live.set(set);
        }
    });

    let binding = venue.read();
    let v = binding.as_ref().and_then(|r| r.as_ref().ok());

    let viewbox = v.map(|v| view_of(v, view())).unwrap_or([0.0, 0.0, 100.0, 100.0]);
    let viewbox_str = format!("{} {} {} {}", viewbox[0], viewbox[1], viewbox[2], viewbox[3]);
    // Keep label text and marker dots a constant on-screen size regardless of
    // zoom: convert a target pixel size into current user-space units.
    let fpx = (viewbox[2] * 13.0 / svg_px().0.max(1.0)).clamp(0.3, 6.0);
    let rpx = (viewbox[2] * 2.2 / svg_px().0.max(1.0)).clamp(0.05, 2.4);
    let active_level = v.and_then(|v| v.levels.get(active()));
    let hl_id = highlight();
    let live_ids = live.read().clone();

    rsx! {
        header { class: "topbar",
            h1 { "chaosnav" }
            span { class: "tagline",
                if let Some(v) = v { "{v.name}" } else { "live, located event map" }
            }
        }
        main { class: "layout",
            section { class: "map",
                if v.is_some() {
                    svg {
                        class: "floor",
                        view_box: "{viewbox_str}",
                        preserve_aspect_ratio: "xMidYMid meet",
                        onmounted: move |evt| async move {
                            if let Ok(r) = evt.data().get_client_rect().await {
                                svg_px.set((r.size.width, r.size.height));
                            }
                        },
                        onpointerdown: move |evt| {
                            let c = evt.client_coordinates();
                            drag.set(Some((c.x, c.y)));
                        },
                        onpointerup: move |_| drag.set(None),
                        onpointerleave: move |_| drag.set(None),
                        onpointermove: move |evt| {
                            if let (Some((lx, ly)), Some(Ok(vv))) = (drag(), venue.read().as_ref()) {
                                let c = evt.client_coordinates();
                                let cur = view_of(vv, view());
                                let per_px = cur[2] / svg_px().0.max(1.0);
                                let nx = cur[0] - (c.x - lx) * per_px;
                                let ny = cur[1] - (c.y - ly) * per_px;
                                view.set(Some([nx, ny, cur[2], cur[3]]));
                                drag.set(Some((c.x, c.y)));
                            }
                        },
                        LevelLayer { idx: active(), highlight, live }
                        // Labels overlay — markers + highlighted/live room names,
                        // sized to stay constant on screen as the map zooms.
                        if let Some(lvl) = active_level {
                            g { class: "labels",
                                for (i, lab) in lvl.labels.iter().enumerate() {
                                    g {
                                        key: "lab{i}",
                                        class: "marker kind-{lab.kind}",
                                        transform: "translate({lab.pos[0]} {lab.pos[1]})",
                                        circle { class: "marker-dot", r: "{rpx}" }
                                        if lab.kind == "occupant" || lab.kind == "exhibit" {
                                            text {
                                                class: "marker-text",
                                                x: "{rpx * 1.6}",
                                                y: "{fpx * 0.35}",
                                                font_size: "{fpx}",
                                                "{lab.text}"
                                            }
                                        }
                                    }
                                }
                                for u in lvl.units.iter().filter(|u| {
                                    u.name.is_some()
                                        && (hl_id.as_deref() == Some(u.id.as_str()) || live_ids.contains(&u.id))
                                }) {
                                    text {
                                        key: "name{u.id}",
                                        class: if live_ids.contains(&u.id) { "room-name live" } else { "room-name" },
                                        x: "{u.centroid[0]}",
                                        y: "{u.centroid[1]}",
                                        font_size: "{fpx}",
                                        text_anchor: "middle",
                                        "{u.name.clone().unwrap_or_default()}"
                                    }
                                }
                            }
                        }
                        // You-are-here: accuracy circle + dot, drawn floor-blind.
                        if let Some([x, y]) = location() {
                            g { class: "geo",
                                circle { class: "geo-acc", cx: "{x}", cy: "{y}", r: "{accuracy()}" }
                                circle { class: "geo-dot", cx: "{x}", cy: "{y}", r: "2.2" }
                            }
                        }
                    }
                    div { class: "map-controls",
                        button {
                            onclick: move |_| {
                                if let Some(Ok(vv)) = venue.read().as_ref() { zoom(&mut view, vv, 0.7) }
                            },
                            "+"
                        }
                        button {
                            onclick: move |_| {
                                if let Some(Ok(vv)) = venue.read().as_ref() { zoom(&mut view, vv, 1.4) }
                            },
                            "−"
                        }
                        button {
                            onclick: move |_| { view.set(None); highlight.set(None); },
                            "Fit"
                        }
                    }
                } else {
                    p { class: "map-placeholder", "importing venue…" }
                }
            }

            aside { class: "sidebar",
                // ---- Search -----------------------------------------------
                input {
                    class: "search",
                    r#type: "search",
                    placeholder: "Search rooms, restrooms, shops…",
                    value: "{query}",
                    oninput: move |e| query.set(e.value()),
                }
                if let Some(v) = v {
                    if !query().trim().is_empty() {
                        ul { class: "results",
                            for item in search(v, &query()).into_iter().take(12) {
                                li {
                                    class: "result",
                                    onclick: move |_| fly(active, highlight, query, view, item.level, item.id.clone(), item.centroid, item.extent),
                                    span { class: "result-name", "{item.label}" }
                                    span { class: "result-kind", "{item.sub}" }
                                }
                            }
                        }
                    }
                }

                // ---- Floors -----------------------------------------------
                if let Some(v) = v {
                    div { class: "levels",
                        for (i, lvl) in v.levels.iter().enumerate().rev() {
                            button {
                                class: if i == active() { "level on" } else { "level" },
                                onclick: move |_| { active.set(i); highlight.set(None); },
                                span { class: "level-short", "{lvl.short_name}" }
                                span { class: "level-name", "{lvl.name}" }
                            }
                        }
                    }
                }

                // ---- You-are-here -----------------------------------------
                div { class: "locate",
                    button {
                        class: "locate-btn",
                        onclick: move |_| async move {
                            geo_msg.set("locating…".into());
                            match locate().await {
                                Some((lng, lat, acc)) => {
                                    if let Some(Ok(v)) = venue.read().as_ref() {
                                        location.set(Some(v.projection.project(lng, lat)));
                                        accuracy.set(acc);
                                        let p = v.projection.project(lng, lat);
                                        view.set(Some([p[0] - 40.0, p[1] - 40.0, 80.0, 80.0]));
                                        geo_msg.set(format!("located · ±{:.0} m", acc));
                                    }
                                }
                                None => geo_msg.set("location unavailable".into()),
                            }
                        },
                        "📍 Locate me"
                    }
                    button {
                        class: "locate-btn ghost",
                        // Demo: drop the dot at the venue centre (the real building
                        // is in San Jose; a browser elsewhere won't geolocate onto it).
                        onclick: move |_| {
                            location.set(Some([0.0, 0.0]));
                            accuracy.set(22.0);
                            view.set(Some([-45.0, -45.0, 90.0, 90.0]));
                            geo_msg.set("demo location · venue centre".into());
                        },
                        "Demo location"
                    }
                    if !geo_msg().is_empty() {
                        p { class: "geo-msg", "{geo_msg}" }
                    }
                }

                // ---- Live schedule ----------------------------------------
                div { class: "live",
                    h2 { "Now" }
                    match (v, &*schedule.read()) {
                        (Some(v), Some(Ok(entries))) => rsx! {
                            ul { class: "agenda",
                                for entry in entries.iter() {
                                    {
                                        let hit = find_unit(v, &entry.room)
                                            .map(|(li, u)| (li, u.id.clone(), u.centroid, u.extent));
                                        rsx! {
                                            li {
                                                class: "agenda-item",
                                                onclick: move |_| {
                                                    if let Some((li, id, c, ext)) = hit.clone() {
                                                        fly(active, highlight, query, view, li, id, c, ext);
                                                    }
                                                },
                                                div { class: "agenda-when", "{entry.time}" }
                                                div { class: "agenda-main",
                                                    strong { "{entry.title}" }
                                                    span { class: "agenda-meta",
                                                        "{entry.room} · {entry.speaker}"
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                        },
                        (_, Some(Err(_))) => rsx! {
                            p { class: "stale", "couldn't reach the server — retrying" }
                        },
                        _ => rsx! { p { class: "muted", "loading…" } },
                    }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Map layer: the SVG polygons for one floor. Split into its own component so
// panning/zooming (which only changes the parent's viewBox) does NOT rebuild
// the ~290 polygon nodes — this component is memoized on `idx`.
// ---------------------------------------------------------------------------

#[component]
fn LevelLayer(idx: usize, highlight: Signal<Option<String>>, live: Signal<HashSet<String>>) -> Element {
    let venue = use_context::<VenueRes>();
    let binding = venue.read();
    let Some(Ok(v)) = binding.as_ref() else {
        return rsx! {};
    };
    let Some(level) = v.levels.get(idx) else {
        return rsx! {};
    };
    let hl = highlight.read();
    let live = live.read();

    rsx! {
        g { class: "units",
            for u in level.units.iter() {
                path {
                    key: "{u.id}",
                    class: unit_class(u, hl.as_deref(), &live),
                    d: "{u.path}",
                    onclick: {
                        let id = u.id.clone();
                        move |_| highlight.set(Some(id.clone()))
                    },
                    title { "{u.name.clone().unwrap_or_else(|| pretty_cat(&u.category))}" }
                }
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Helpers (compiled for both targets).
// ---------------------------------------------------------------------------

/// Switch to a unit's floor, highlight it, and zoom the map onto it. Takes the
/// (Copy) signals by value so it can be called from any `'static` event handler.
#[allow(clippy::too_many_arguments)]
fn fly(
    mut active: Signal<usize>,
    mut highlight: Signal<Option<String>>,
    mut query: Signal<String>,
    mut view: Signal<Option<[f64; 4]>>,
    level: usize,
    id: String,
    c: [f64; 2],
    extent: f64,
) {
    active.set(level);
    if !id.is_empty() {
        highlight.set(Some(id));
    }
    query.set(String::new());
    // Frame the unit: big halls zoom out, small rooms zoom in.
    let w = (extent * 2.4 + 14.0).max(24.0);
    view.set(Some([c[0] - w / 2.0, c[1] - w / 2.0, w, w]));
}

/// Fitted viewBox for the whole venue, with a small margin.
fn view_of(v: &Venue, view: Option<[f64; 4]>) -> [f64; 4] {
    view.unwrap_or_else(|| {
        let [a, b, c, d] = v.bbox;
        let pad = 12.0;
        [a - pad, b - pad, (c - a) + 2.0 * pad, (d - b) + 2.0 * pad]
    })
}

/// Zoom the current viewBox about its centre (`factor < 1` zooms in).
fn zoom(view: &mut Signal<Option<[f64; 4]>>, v: &Venue, factor: f64) {
    let cur = view_of(v, *view.peek());
    let (cx, cy) = (cur[0] + cur[2] / 2.0, cur[1] + cur[3] / 2.0);
    let (w, h) = (cur[2] * factor, cur[3] * factor);
    view.set(Some([cx - w / 2.0, cy - h / 2.0, w, h]));
}

fn unit_class(u: &Unit, hl: Option<&str>, live: &HashSet<String>) -> String {
    let cat = u.category.replace('.', "-");
    let mut c = format!("unit cat-{cat}");
    if live.contains(&u.id) {
        c.push_str(" live");
    }
    if hl == Some(u.id.as_str()) {
        c.push_str(" hl");
    }
    c
}

fn pretty_cat(category: &str) -> String {
    category.replace(['.', '_'], " ")
}

/// First unit (with its level index) whose name matches `room`.
fn find_unit<'a>(v: &'a Venue, room: &str) -> Option<(usize, &'a Unit)> {
    v.levels
        .iter()
        .enumerate()
        .find_map(|(i, l)| l.units.iter().find(|u| u.name.as_deref() == Some(room)).map(|u| (i, u)))
}

/// One search hit.
struct Hit {
    label: String,
    sub: String,
    level: usize,
    id: String,
    centroid: [f64; 2],
    extent: f64,
}

/// Substring search over named rooms and amenity/business markers.
fn search(v: &Venue, q: &str) -> Vec<Hit> {
    let q = q.trim().to_lowercase();
    let mut hits = Vec::new();
    for (li, level) in v.levels.iter().enumerate() {
        for u in &level.units {
            if let Some(name) = &u.name
                && name.to_lowercase().contains(&q)
            {
                hits.push(Hit {
                    label: name.clone(),
                    sub: format!("{} · {}", pretty_cat(&u.category), level.short_name),
                    level: li,
                    id: u.id.clone(),
                    centroid: u.centroid,
                    extent: u.extent,
                });
            }
        }
        // Markers (restrooms, exhibits, shops) — snap to the nearest named unit
        // for a centroid, else use the marker position directly.
        for lab in &level.labels {
            if lab.text.to_lowercase().contains(&q) || lab.kind.to_lowercase().contains(&q) {
                hits.push(Hit {
                    label: lab.text.clone(),
                    sub: format!("{} · {}", pretty_cat(&lab.kind), level.short_name),
                    level: li,
                    id: String::new(),
                    centroid: lab.pos,
                    extent: 7.0,
                });
            }
        }
    }
    hits
}

// ---------------------------------------------------------------------------
// Geolocation (web only): ask the browser for a fix via a tiny JS eval. On the
// server this never runs. Returns (lng, lat, accuracy_m).
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct GeoMsg {
    lat: Option<f64>,
    lng: Option<f64>,
    acc: Option<f64>,
}

async fn locate() -> Option<(f64, f64, f64)> {
    let mut eval = document::eval(
        r#"
        if (!navigator.geolocation) { dioxus.send({}); }
        else navigator.geolocation.getCurrentPosition(
            p => dioxus.send({ lat: p.coords.latitude, lng: p.coords.longitude, acc: p.coords.accuracy }),
            _ => dioxus.send({}),
            { enableHighAccuracy: true, timeout: 8000 }
        );
        "#,
    );
    let msg: GeoMsg = eval.recv().await.ok()?;
    Some((msg.lng?, msg.lat?, msg.acc.unwrap_or(30.0)))
}

// ---------------------------------------------------------------------------
// Server functions.
// ---------------------------------------------------------------------------

/// Import and return the IMDF venue (parsed + projected on the server).
#[get("/api/venue")]
async fn get_venue() -> ServerFnResult<Venue> {
    Ok(imdf::venue())
}

/// One live schedule entry, bound to a map room by its name.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
struct ScheduleEntry {
    time: String,
    title: String,
    room: String,
    speaker: String,
}

/// Live schedule snapshot. In production this serves the importer's cached
/// state (pretalx/frab → Turso → cached JSON, polled by clients). Stubbed here,
/// but bound to *real* rooms in the venue so the overlay is exercised end to end.
#[get("/api/schedule")]
async fn get_schedule() -> ServerFnResult<Vec<ScheduleEntry>> {
    Ok(vec![
        ScheduleEntry { time: "09:00".into(), title: "Opening Event".into(), room: "HALL 1".into(), speaker: "Orga".into() },
        ScheduleEntry { time: "10:30".into(), title: "Keynote: Indoor Maps".into(), room: "HALL 2".into(), speaker: "A. Cartographer".into() },
        ScheduleEntry { time: "12:00".into(), title: "Rust on the Web".into(), room: "112".into(), speaker: "F. Erris".into() },
        ScheduleEntry { time: "13:30".into(), title: "Lightning Talks".into(), room: "113".into(), speaker: "Various".into() },
        ScheduleEntry { time: "15:00".into(), title: "IMDF Deep Dive".into(), room: "114".into(), speaker: "S. Topo".into() },
        ScheduleEntry { time: "16:30".into(), title: "Closing".into(), room: "HALL 3".into(), speaker: "Orga".into() },
    ])
}
