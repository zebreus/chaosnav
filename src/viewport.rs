//! Pure viewport + presentation helpers — no rsx, no I/O.
//!
//! These translate between the venue's projected meter-space and the SVG
//! `viewBox`, and derive a unit's CSS classes. The viewBox is held in a `Signal`
//! that these take **by value** (signals are `Copy`) so they can be called from
//! any `'static` Dioxus event handler.

use crate::model::{Unit, Venue};
use dioxus::prelude::*;
use std::collections::HashSet;

/// Switch to a unit's floor, highlight it, clear the search box, and zoom the
/// map onto it. Frames the unit by its `extent`: big halls zoom out, closets in.
#[allow(clippy::too_many_arguments)]
pub fn fly(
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
    let w = (extent * 2.4 + 14.0).max(24.0);
    view.set(Some([c[0] - w / 2.0, c[1] - w / 2.0, w, w]));
}

/// Expand a viewBox to a target width/height aspect ratio without cropping
/// (grow the deficient dimension, keep the centre). The SVG renders with
/// `xMidYMid meet`, so a viewBox matching the viewport's aspect ratio renders
/// with *no* letterboxing — and then screen pixels map uniformly to user-space
/// units on both axes, which is what makes drag-to-pan track the cursor exactly
/// and zoom-to-cursor land on the right point.
pub fn fit_aspect(b: [f64; 4], aspect: f64) -> [f64; 4] {
    let [x, y, w, h] = b;
    if w / h < aspect {
        let nw = h * aspect;
        [x - (nw - w) / 2.0, y, nw, h]
    } else {
        let nh = w / aspect;
        [x, y - (nh - h) / 2.0, w, nh]
    }
}

/// Resolve the active viewBox: an explicit pan/zoom box, or the whole venue
/// fitted with a small margin when `view` is `None`.
pub fn view_of(v: &Venue, view: Option<[f64; 4]>) -> [f64; 4] {
    view.unwrap_or_else(|| {
        let [a, b, c, d] = v.bbox;
        let pad = 12.0;
        [a - pad, b - pad, (c - a) + 2.0 * pad, (d - b) + 2.0 * pad]
    })
}

/// Zoom the current viewBox about its centre (`factor < 1` zooms in). Takes the
/// viewport `aspect` so the stored box stays letterbox-free like the rendered one.
pub fn zoom(view: &mut Signal<Option<[f64; 4]>>, v: &Venue, aspect: f64, factor: f64) {
    let cur = fit_aspect(view_of(v, *view.peek()), aspect);
    let (cx, cy) = (cur[0] + cur[2] / 2.0, cur[1] + cur[3] / 2.0);
    let (w, h) = (cur[2] * factor, cur[3] * factor);
    view.set(Some([cx - w / 2.0, cy - h / 2.0, w, h]));
}

/// CSS classes for a unit polygon: `unit cat-<category>` plus `live`/`hl` state.
pub fn unit_class(u: &Unit, hl: Option<&str>, live: &HashSet<String>) -> String {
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

/// `restroom.female` → `restroom female`, for a fallback title/sublabel.
pub fn pretty_cat(category: &str) -> String {
    category.replace(['.', '_'], " ")
}
