//! The client view: the map frame ([`MapView`]) and the per-floor polygon layer
//! ([`LevelLayer`]).
//!
//! `MapView` owns all interaction state (active floor, highlight, search text,
//! pan/zoom viewBox, geolocation fix, the live-room set) and provides the venue
//! [`Resource`] through context. `LevelLayer` is split out and memoized on `idx`
//! so panning/zooming — which only changes the parent's viewBox — does not
//! rebuild the ~290 polygon nodes of the active floor.

use dioxus::html::geometry::WheelDelta;
use dioxus::html::{Modifiers, ModifiersInteraction};
use dioxus::prelude::*;
use serde::Deserialize;
use std::collections::HashSet;

/// One wall-clock tick from the browser (see the `use_future` in [`MapView`]).
#[derive(Deserialize)]
struct Tick {
    ms: f64,
    hm: String,
}

use crate::api::{get_schedule, get_venue};
use crate::geo::locate;
use crate::model::Venue;
use crate::search::search;
use crate::viewport::{clamp_view, fit_aspect, fly, pretty_cat, unit_class, view_of, zoom, zoom_limits};

/// Locate a unit by id anywhere in the venue: `(level index, centroid, extent)`,
/// for flying to a schedule room the server already resolved to a unit.
fn unit_loc(v: &Venue, id: &str) -> Option<(usize, [f64; 2], f64)> {
    v.levels
        .iter()
        .enumerate()
        .find_map(|(li, l)| l.units.iter().find(|u| u.id == id).map(|u| (li, u.centroid, u.extent)))
}

/// Index of the session that's on *now*: the latest entry whose `HH:MM` start is at
/// or before the current local time. `None` before the first session of the day.
fn current_session(times: &[String], now_hm: &str) -> Option<usize> {
    times.iter().enumerate().rfind(|(_, t)| t.as_str() <= now_hm).map(|(i, _)| i)
}

/// The venue resource, shared with the map layer through context.
pub type VenueRes = Resource<ServerFnResult<Venue>>;

/// The map SVG's live size and viewport origin `(w, h, x, y)`, read straight from
/// the DOM. Dioxus's `get_client_rect` is async — too late for the wheel/pointer
/// event in flight — so we measure synchronously here and the cached values never
/// go stale (after a window resize, mobile rotation, URL-bar show/hide, …).
#[cfg(feature = "web")]
fn map_rect() -> Option<(f64, f64, f64, f64)> {
    let el = web_sys::window()?
        .document()?
        .query_selector("svg.floor")
        .ok()??;
    let r = el.get_bounding_client_rect();
    Some((r.width(), r.height(), r.left(), r.top()))
}

#[cfg(not(feature = "web"))]
fn map_rect() -> Option<(f64, f64, f64, f64)> {
    None
}

/// Clear a status message after a few seconds so it reads as a transient toast —
/// but only if nothing newer has replaced it in the meantime.
fn dismiss_toast(mut msg: Signal<String>) {
    let current = msg.peek().clone();
    spawn(async move {
        let mut ev = document::eval("setTimeout(() => dioxus.send(0), 3000)");
        let _ = ev.recv::<f64>().await;
        if *msg.peek() == current {
            msg.set(String::new());
        }
    });
}

#[component]
pub fn MapView() -> Element {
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
    // Did the current press actually pan? If so, the pointer-up must not be
    // treated as a click that selects whatever room is under the cursor.
    let mut panned = use_signal(|| false);
    let mut svg_px = use_signal(|| (1000.0_f64, 800.0_f64));
    // The SVG's top-left in viewport pixels, so a wheel event's client
    // coordinate can be turned into a position *within* the map regardless of
    // which child element happens to be under the pointer.
    let mut svg_org = use_signal(|| (0.0_f64, 0.0_f64));
    // Geolocation fix, already projected into venue meter-space, + accuracy (m).
    let mut location = use_signal(|| None::<[f64; 2]>);
    let mut accuracy = use_signal(|| 0.0_f64);
    let mut geo_msg = use_signal(String::new);
    // Schedule rooms resolved to unit ids, highlighted live on the map.
    let mut live = use_signal(HashSet::<String>::new);
    let mut inited = use_signal(|| false);
    // Whether the schedule drawer is open.
    let mut drawer = use_signal(|| false);
    // Whether the search field is focused — the results dropdown only shows then,
    // so it dismisses when you click away instead of hanging over the map.
    let mut searchfocus = use_signal(|| false);
    // A 1 Hz wall clock from the browser: epoch millis (for the stale check) and
    // local `HH:MM` (for "what's on now"). Both 0/empty until the first tick.
    let mut clock_ms = use_signal(|| 0u64);
    let mut clock_hm = use_signal(String::new);
    use_future(move || async move {
        let mut ev = document::eval(
            "const tick = () => dioxus.send({ms: Date.now(), hm: new Date().toTimeString().slice(0,5)});
             tick(); setInterval(tick, 1000);",
        );
        while let Ok(t) = ev.recv::<Tick>().await {
            clock_ms.set(t.ms as u64);
            clock_hm.set(t.hm);
        }
    });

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
        if let Some(Ok(snap)) = schedule.read().as_ref() {
            // The server already resolved each room to a unit via the admin
            // bindings; bound rooms stay highlighted on the map at all times.
            let set: HashSet<String> = snap.entries.iter().filter_map(|e| e.unit_id.clone()).collect();
            live.set(set);
        }
    });

    let binding = venue.read();
    let v = binding.as_ref().and_then(|r| r.as_ref().ok());

    // Match the viewBox to the viewport's aspect ratio so `meet` never
    // letterboxes — then 1 screen pixel is the same number of user-space units
    // on both axes (`per_px`), which keeps drag-to-pan glued to the cursor.
    let aspect = (svg_px().0 / svg_px().1.max(1.0)).max(0.01);
    let viewbox = v
        .map(|v| clamp_view(v, fit_aspect(view_of(v, view()), aspect), aspect))
        .unwrap_or([0.0, 0.0, 100.0, 100.0]);
    let viewbox_str = format!("{} {} {} {}", viewbox[0], viewbox[1], viewbox[2], viewbox[3]);
    let per_px = viewbox[2] / svg_px().0.max(1.0);
    // Keep label text and marker dots a constant on-screen size regardless of zoom.
    let fpx = (per_px * 13.0).clamp(0.3, 6.0);
    let rpx = (per_px * 2.2).clamp(0.05, 2.4);
    let active_level = v.and_then(|v| v.levels.get(active()));
    let hl_id = highlight();
    let live_ids = live.read().clone();

    // Schedule-derived state: which session is on now (drives the live badge and
    // the drawer highlight), and whether the snapshot has gone stale (older than
    // twice the server's poll cadence — e.g. the feed is down, or we're offline).
    let sbind = schedule.read();
    let snap = sbind.as_ref().and_then(|r| r.as_ref().ok());
    let now_hm = clock_hm();
    let cur_idx = snap.and_then(|s| {
        let times: Vec<String> = s.entries.iter().map(|e| e.time.clone()).collect();
        current_session(&times, &now_hm)
    });
    let stale = snap
        .map(|s| {
            let ms = clock_ms();
            let threshold = (s.poll_secs.max(60) * 2 * 1000).max(120_000);
            ms > 0 && s.generated_at > 0 && ms.saturating_sub(s.generated_at) > threshold
        })
        .unwrap_or(false);

    rsx! {
        header { class: "appbar",
            div { class: "brand",
                h1 { "chaosnav" }
                if let Some(lvl) = active_level {
                    span { class: "floorname", "{lvl.name}" }
                }
            }
            div { class: "searchwrap",
                input {
                    class: "search",
                    r#type: "search",
                    placeholder: "Search rooms, restrooms, shops…",
                    value: "{query}",
                    oninput: move |e| query.set(e.value()),
                    onfocus: move |_| searchfocus.set(true),
                    onblur: move |_| searchfocus.set(false),
                }
                if let Some(v) = v {
                    if searchfocus() && !query().trim().is_empty() {
                        ul {
                            class: "results",
                            // Keep the field focused when a result is clicked, so the
                            // blur doesn't hide the list before the click registers.
                            onmousedown: move |e| e.prevent_default(),
                            for item in search(v, &query()).into_iter().take(12) {
                                li {
                                    class: "result",
                                    onclick: move |_| fly(active, highlight, query, view, item.level, item.id.clone(), item.centroid, item.extent),
                                    span { class: "result-name", "{item.label}" }
                                    span { class: "result-kind", "{item.sub}" }
                                }
                            }
                            if search(v, &query()).is_empty() {
                                li { class: "result empty", "no matches" }
                            }
                        }
                    }
                }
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
                                svg_org.set((r.origin.x, r.origin.y));
                            }
                            // Two native listeners Dioxus can't express from rsx: a non-passive
                            // `wheel` (so pinch/scroll zoom the map, not the page) and pointer
                            // capture on press (so a drag keeps panning when the cursor leaves).
                            let _ = document::eval(
                                r#"const s = document.querySelector('svg.floor');
                                   if (s && !s.dataset.mapinit) {
                                       s.dataset.mapinit = '1';
                                       s.addEventListener('wheel', e => e.preventDefault(), { passive: false });
                                       s.addEventListener('pointerdown', e => { try { s.setPointerCapture(e.pointerId); } catch (_) {} });
                                   }"#,
                            );
                        },
                        onpointerdown: move |evt| {
                            let c = evt.client_coordinates();
                            drag.set(Some((c.x, c.y)));
                            panned.set(false);
                            // Refresh geometry at gesture start so the drag tracks 1:1 even
                            // after a resize (the move handler then reads the fresh values).
                            if let Some((w, h, ox, oy)) = map_rect() {
                                svg_px.set((w, h));
                                svg_org.set((ox, oy));
                            }
                        },
                        onpointerup: move |_| drag.set(None),
                        onpointermove: move |evt| {
                            if let (Some((lx, ly)), Some(Ok(vv))) = (drag(), venue.read().as_ref()) {
                                let c = evt.client_coordinates();
                                let (dx, dy) = (c.x - lx, c.y - ly);
                                // Past a few pixels this is a pan, not a click —
                                // remember so pointer-up doesn't select a room.
                                if dx.abs() + dy.abs() > 2.0 {
                                    panned.set(true);
                                }
                                let cur = fit_aspect(view_of(vv, view()), aspect);
                                let per_px = cur[2] / svg_px().0.max(1.0);
                                let next = [cur[0] - dx * per_px, cur[1] - dy * per_px, cur[2], cur[3]];
                                view.set(Some(clamp_view(vv, next, aspect)));
                                drag.set(Some((c.x, c.y)));
                            }
                        },
                        // Mouse-wheel / trackpad zoom anchored at the cursor: the
                        // point under the pointer stays put. Scroll down zooms out.
                        onwheel: move |evt| {
                            if let Some(Ok(vv)) = venue.read().as_ref() {
                                // Re-measure synchronously so anchoring uses the live geometry
                                // even right after a resize/rotation (the cached signals can be
                                // stale); refresh them too so the next render matches.
                                let (w, h, ox, oy) = map_rect()
                                    .unwrap_or((svg_px().0, svg_px().1, svg_org().0, svg_org().1));
                                svg_px.set((w, h));
                                svg_org.set((ox, oy));
                                let aspect = (w / h.max(1.0)).max(0.01);
                                let cur = fit_aspect(view_of(vv, view()), aspect);
                                // Pointer position within the map (no letterbox → linear).
                                let c = evt.client_coordinates();
                                let ux = cur[0] + ((c.x - ox) / w.max(1.0)) * cur[2];
                                let uy = cur[1] + ((c.y - oy) / h.max(1.0)) * cur[3];
                                // Normalise the scroll amount to pixels (trackpads report
                                // pixels, mice often lines/pages) and map it to a
                                // *proportional* zoom factor: total zoom tracks the size of
                                // the gesture, not the number of wheel events it fires. A
                                // gentle trackpad swipe or pinch nudges; a mouse notch steps.
                                let dy = match evt.delta() {
                                    WheelDelta::Pixels(v) => v.y,
                                    WheelDelta::Lines(v) => v.y * 33.0,
                                    WheelDelta::Pages(v) => v.y * 1000.0,
                                };
                                if dy == 0.0 {
                                    return;
                                }
                                // A trackpad pinch arrives as ctrl+wheel with much smaller
                                // deltas than a two-finger scroll, so it gets its own, higher
                                // sensitivity (6x) to feel normal; plain scroll stays gentle.
                                let k = if evt.modifiers().contains(Modifiers::CONTROL) {
                                    0.0096
                                } else {
                                    0.0016
                                };
                                let f = (dy * k).exp().clamp(0.5, 2.0);
                                // Clamp the factor to the zoom range *before* anchoring, so at
                                // a limit f collapses to 1.0 — no zoom and, crucially, no pan
                                // toward the cursor (which a width-only clamp would leak).
                                let (min_w, max_w) = zoom_limits(vv, aspect);
                                let f = ((cur[2] * f).clamp(min_w, max_w)) / cur[2];
                                let next = [
                                    ux - (ux - cur[0]) * f,
                                    uy - (uy - cur[1]) * f,
                                    cur[2] * f,
                                    cur[3] * f,
                                ];
                                view.set(Some(clamp_view(vv, next, aspect)));
                            }
                        },
                        LevelLayer { idx: active(), highlight, live, panned }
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
                    // ---- Floor switcher (bottom-left, codes only) ---------
                    div { class: "floors",
                        for (i, lvl) in v.unwrap().levels.iter().enumerate().rev() {
                            button {
                                class: if i == active() { "floor-btn on" } else { "floor-btn" },
                                title: "{lvl.name}",
                                onclick: move |_| { active.set(i); highlight.set(None); },
                                "{lvl.short_name}"
                            }
                        }
                    }
                    // ---- Locate + demo + zoom (bottom-right rail) ---------
                    div { class: "rail",
                        button {
                            class: "ctl",
                            title: "Locate me",
                            onclick: move |_| async move {
                                geo_msg.set("locating…".into());
                                match locate().await {
                                    Some((lng, lat, acc)) => {
                                        if let Some(Ok(v)) = venue.read().as_ref() {
                                            let p = v.projection.project(lng, lat);
                                            location.set(Some(p));
                                            accuracy.set(acc);
                                            view.set(Some([p[0] - 40.0, p[1] - 40.0, 80.0, 80.0]));
                                            geo_msg.set(format!("located · ±{:.0} m", acc));
                                        }
                                    }
                                    None => geo_msg.set("location unavailable".into()),
                                }
                                dismiss_toast(geo_msg);
                            },
                            "📍"
                        }
                        button {
                            class: "ctl",
                            title: "Demo location",
                            // The sample venue is in San Jose; a browser elsewhere
                            // won't geolocate onto it, so drop a dot at its centre.
                            onclick: move |_| {
                                location.set(Some([0.0, 0.0]));
                                accuracy.set(22.0);
                                view.set(Some([-45.0, -45.0, 90.0, 90.0]));
                                geo_msg.set("demo location · venue centre".into());
                                dismiss_toast(geo_msg);
                            },
                            "🧪"
                        }
                        button {
                            class: "ctl",
                            title: "Zoom in",
                            onclick: move |_| {
                                if let Some(Ok(vv)) = venue.read().as_ref() { zoom(&mut view, vv, aspect, 0.7) }
                            },
                            "+"
                        }
                        button {
                            class: "ctl",
                            title: "Zoom out",
                            onclick: move |_| {
                                if let Some(Ok(vv)) = venue.read().as_ref() { zoom(&mut view, vv, aspect, 1.4) }
                            },
                            "−"
                        }
                        button {
                            class: "ctl",
                            title: "Fit venue",
                            onclick: move |_| { view.set(None); highlight.set(None); },
                            "Fit"
                        }
                    }
                    // ---- Schedule trigger (top-right) + live badge --------
                    button {
                        class: "sched-trigger",
                        title: if stale { "Schedule (offline — showing last update)" } else { "Schedule" },
                        onclick: move |_| drawer.set(true),
                        "📅"
                        // Green badge while a session is on now; amber when the
                        // live data has gone stale (feed down or we're offline).
                        if stale {
                            span { class: "live-badge stale" }
                        } else if cur_idx.is_some() {
                            span { class: "live-badge" }
                        }
                    }
                    // ---- Geolocation status toast -------------------------
                    if !geo_msg().is_empty() {
                        div { class: "toast", "{geo_msg}" }
                    }
                } else {
                    p { class: "map-placeholder", "importing venue…" }
                }

                // ---- Schedule drawer (slides in from the right) -----------
                if drawer() {
                    div { class: "scrim", onclick: move |_| drawer.set(false) }
                    aside { class: "drawer",
                        div { class: "drawer-head",
                            h2 { "Schedule" }
                            button {
                                class: "drawer-close",
                                title: "Close",
                                onclick: move |_| drawer.set(false),
                                "✕"
                            }
                        }
                        if stale {
                            p { class: "stale", "⚠ showing the last update — live data is offline" }
                        }
                        match (v, snap) {
                            (Some(v), Some(s)) => rsx! {
                                ul { class: "agenda",
                                    for (i, entry) in s.entries.iter().enumerate() {
                                        {
                                            // The server resolved the room to a unit; fly there by id.
                                            let hit = entry.unit_id.as_deref().and_then(|id| {
                                                unit_loc(v, id).map(|(li, c, ext)| (li, id.to_string(), c, ext))
                                            });
                                            let on_now = cur_idx == Some(i);
                                            rsx! {
                                                li {
                                                    class: if on_now { "agenda-item now" } else { "agenda-item" },
                                                    onclick: move |_| {
                                                        if let Some((li, id, c, ext)) = hit.clone() {
                                                            fly(active, highlight, query, view, li, id, c, ext);
                                                        }
                                                        drawer.set(false);
                                                    },
                                                    div { class: "agenda-when",
                                                        "{entry.time}"
                                                        if on_now {
                                                            span { class: "now-dot", title: "on now" }
                                                        }
                                                    }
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
                            _ => match &*schedule.read() {
                                Some(Err(_)) => rsx! { p { class: "stale", "couldn't reach the server — retrying" } },
                                _ => rsx! { p { class: "muted", "loading…" } },
                            },
                        }
                    }
                }
            }
        }
    }
}

/// The SVG polygons for one floor. Memoized on `idx`: panning/zooming changes
/// only the parent's viewBox, so this does not rebuild the ~290 polygon nodes.
#[component]
fn LevelLayer(
    idx: usize,
    highlight: Signal<Option<String>>,
    live: Signal<HashSet<String>>,
    panned: Signal<bool>,
) -> Element {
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
                        move |_| {
                            // Swallow the click that ends a drag-pan.
                            if panned() {
                                return;
                            }
                            highlight.set(Some(id.clone()));
                        }
                    },
                    title { "{u.name.clone().unwrap_or_else(|| pretty_cat(&u.category))}" }
                }
            }
        }
    }
}
