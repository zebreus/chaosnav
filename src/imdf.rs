//! Server-side IMDF importer.
//!
//! Parses the vendored Apple **"Dinoseum"** IMDF venue (the San Jose McEnery
//! Convention Center — a real building; MIT-licensed sample, see
//! `data/imdf/LICENSE.txt`) into the flat [`Venue`] the client renders.
//!
//! IMDF is georeferenced GeoJSON in WGS84. We project every coordinate into a
//! local equirectangular meter-space once, on the server, and pre-build each
//! unit's SVG path string — so the browser does zero geo math and ships no
//! GeoJSON parser. This is MVP build-order slice #1 ("IMDF import + SVG render").
#![cfg(feature = "server")]

use crate::model::{Label, Level, Projection, Unit, Venue};
use serde_json::Value;
use std::collections::HashMap;
use std::fmt::Write;

/// The six IMDF GeoJSON layers chaosnav renders, as raw strings. Parsing is
/// decoupled from *where* the bytes came from so the same parser serves both the
/// embedded sample and a runtime-loaded venue (the admin "Reload map" path).
pub struct Sources {
    pub venue: String,
    pub level: String,
    pub unit: String,
    pub amenity: String,
    pub occupant: String,
    pub anchor: String,
}

// The vendored Apple "Dinoseum" archive, embedded into the server binary at
// compile time. It is NOT referenced through `asset!`, so it is never shipped to
// the web client — and it is the built-in default venue when nothing is configured.
const VENUE: &str = include_str!("../data/imdf/venue.geojson");
const LEVEL: &str = include_str!("../data/imdf/level.geojson");
const UNIT: &str = include_str!("../data/imdf/unit.geojson");
const AMENITY: &str = include_str!("../data/imdf/amenity.geojson");
const OCCUPANT: &str = include_str!("../data/imdf/occupant.geojson");
const ANCHOR: &str = include_str!("../data/imdf/anchor.geojson");

/// The embedded sample as [`Sources`].
pub fn embedded() -> Sources {
    Sources {
        venue: VENUE.into(),
        level: LEVEL.into(),
        unit: UNIT.into(),
        amenity: AMENITY.into(),
        occupant: OCCUPANT.into(),
        anchor: ANCHOR.into(),
    }
}

/// Load an IMDF archive from a directory of `<layer>.geojson` files (the venue
/// authored in QGIS, dropped on the server and pointed at via `CHAOSNAV_IMDF`).
pub fn from_dir(dir: &str) -> std::io::Result<Sources> {
    let read = |name: &str| std::fs::read_to_string(format!("{dir}/{name}.geojson"));
    Ok(Sources {
        venue: read("venue")?,
        level: read("level")?,
        unit: read("unit")?,
        amenity: read("amenity")?,
        occupant: read("occupant")?,
        anchor: read("anchor")?,
    })
}

const R: f64 = 6_378_137.0; // WGS84 mean radius, meters
const D2R: f64 = std::f64::consts::PI / 180.0;

/// Pull the `features` array out of a GeoJSON FeatureCollection string.
fn features(src: &str) -> Vec<Value> {
    serde_json::from_str::<Value>(src)
        .ok()
        .and_then(|v| v.get("features").and_then(Value::as_array).cloned())
        .unwrap_or_default()
}

/// IMDF localized-name field: `{ "en": "Hall 1" }` → `"Hall 1"`.
fn loc(props: &Value, key: &str) -> Option<String> {
    props.get(key)?.get("en")?.as_str().map(str::to_string)
}

fn point(v: &Value) -> Option<(f64, f64)> {
    let c = v.get("coordinates")?.as_array()?;
    Some((c.first()?.as_f64()?, c.get(1)?.as_f64()?))
}

/// Parse an IMDF archive into a render-ready [`Venue`].
pub fn parse(s: &Sources) -> Venue {
    let venue_feats = features(&s.venue);
    let vprops = venue_feats.first().map(|f| f["properties"].clone());
    let name = vprops
        .as_ref()
        .and_then(|p| loc(p, "name"))
        .unwrap_or_else(|| "Venue".to_string());

    // Projection origin = the venue's display point.
    let (lng0, lat0) = vprops
        .as_ref()
        .and_then(|p| p.get("display_point").and_then(point))
        .unwrap_or((0.0, 0.0));
    let proj = Projection {
        lng0,
        lat0,
        mx: R * (lat0 * D2R).cos() * D2R,
        my: R * D2R,
    };
    let project = |lng: f64, lat: f64| -> [f64; 2] { proj.project(lng, lat) };

    let mut bbox = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];

    // --- Levels (sorted bottom to top) ---------------------------------------
    let mut levels: Vec<Level> = features(&s.level)
        .iter()
        .map(|f| Level {
            id: f["id"].as_str().unwrap_or_default().to_string(),
            ordinal: f["properties"]["ordinal"].as_i64().unwrap_or(0) as i32,
            name: loc(&f["properties"], "name").unwrap_or_default(),
            short_name: loc(&f["properties"], "short_name").unwrap_or_default(),
            units: Vec::new(),
            labels: Vec::new(),
        })
        .collect();
    levels.sort_by(|a, b| a.ordinal.cmp(&b.ordinal).then(a.name.cmp(&b.name)));
    let level_idx: HashMap<String, usize> =
        levels.iter().enumerate().map(|(i, l)| (l.id.clone(), i)).collect();

    // --- Units ---------------------------------------------------------------
    // Also index unit → level so amenities/occupants can find their floor.
    let mut unit_level: HashMap<String, String> = HashMap::new();
    for f in features(&s.unit) {
        let props = &f["properties"];
        let level_id = props["level_id"].as_str().unwrap_or_default().to_string();
        let uid = f["id"].as_str().unwrap_or_default().to_string();
        unit_level.insert(uid.clone(), level_id.clone());

        let Some(&li) = level_idx.get(&level_id) else { continue };
        let (path, local) = polygon_path(&f["geometry"], &project, &mut bbox);
        if path.is_empty() {
            continue;
        }
        let extent = 0.5 * (local[2] - local[0]).max(local[3] - local[1]);
        let centroid = props
            .get("display_point")
            .and_then(point)
            .map(|(x, y)| project(x, y))
            .unwrap_or([(local[0] + local[2]) / 2.0, (local[1] + local[3]) / 2.0]);
        levels[li].units.push(Unit {
            id: uid,
            category: props["category"].as_str().unwrap_or("unspecified").to_string(),
            name: loc(props, "name"),
            path,
            centroid,
            extent,
        });
    }

    // --- Anchors (point → unit) ---------------------------------------------
    let mut anchor_unit: HashMap<String, String> = HashMap::new();
    let mut anchor_pos: HashMap<String, (f64, f64)> = HashMap::new();
    for f in features(&s.anchor) {
        let aid = f["id"].as_str().unwrap_or_default().to_string();
        if let Some(u) = f["properties"]["unit_id"].as_str() {
            anchor_unit.insert(aid.clone(), u.to_string());
        }
        if let Some(p) = point(&f["geometry"]) {
            anchor_pos.insert(aid, p);
        }
    }

    let push_label = |levels: &mut [Level], level_id: &str, label: Label| {
        if let Some(&li) = level_idx.get(level_id) {
            levels[li].labels.push(label);
        }
    };

    // --- Amenities (restrooms, elevators, exhibits, …) -----------------------
    for f in features(&s.amenity) {
        let props = &f["properties"];
        let Some((x, y)) = point(&f["geometry"]) else { continue };
        let unit = props["unit_ids"]
            .as_array()
            .and_then(|a| a.first())
            .and_then(Value::as_str)
            .unwrap_or_default();
        let Some(level_id) = unit_level.get(unit).cloned() else { continue };
        let kind = props["category"].as_str().unwrap_or("amenity").to_string();
        let text = loc(props, "name").unwrap_or_else(|| pretty(&kind));
        push_label(&mut levels, &level_id, Label { text, kind, pos: project(x, y) });
    }

    // --- Occupants (businesses: Jurassic Table, Dinoshop) --------------------
    for f in features(&s.occupant) {
        let props = &f["properties"];
        let anchor = props["anchor_id"].as_str().unwrap_or_default();
        let Some(unit) = anchor_unit.get(anchor) else { continue };
        let Some(level_id) = unit_level.get(unit).cloned() else { continue };
        let (x, y) = props
            .get("display_point")
            .and_then(point)
            .or_else(|| anchor_pos.get(anchor).copied())
            .unwrap_or((lng0, lat0));
        let text = loc(props, "name").unwrap_or_else(|| "Shop".to_string());
        push_label(
            &mut levels,
            &level_id,
            Label { text, kind: "occupant".to_string(), pos: project(x, y) },
        );
    }

    if !bbox[0].is_finite() {
        bbox = [0.0, 0.0, 100.0, 100.0];
    }
    Venue { name, projection: proj, bbox, levels }
}

/// Build an SVG path `d` for a GeoJSON Polygon (exterior ring + any holes),
/// projecting and rounding to centimeters. Grows the venue `bbox` and returns
/// the unit's own local bbox `[min_x, min_y, max_x, max_y]`.
fn polygon_path(
    geom: &Value,
    project: &impl Fn(f64, f64) -> [f64; 2],
    bbox: &mut [f64; 4],
) -> (String, [f64; 4]) {
    let mut local = [f64::INFINITY, f64::INFINITY, f64::NEG_INFINITY, f64::NEG_INFINITY];
    if geom["type"].as_str() != Some("Polygon") {
        return (String::new(), [0.0; 4]);
    }
    let Some(rings) = geom["coordinates"].as_array() else { return (String::new(), [0.0; 4]) };
    let mut d = String::new();
    for ring in rings {
        let Some(pts) = ring.as_array() else { continue };
        for (i, pt) in pts.iter().enumerate() {
            let (Some(lng), Some(lat)) = (
                pt.get(0).and_then(Value::as_f64),
                pt.get(1).and_then(Value::as_f64),
            ) else {
                continue;
            };
            let [x, y] = project(lng, lat);
            for (slot, val) in [(0, x), (1, y), (2, x), (3, y)] {
                if slot < 2 {
                    bbox[slot] = bbox[slot].min(val);
                    local[slot] = local[slot].min(val);
                } else {
                    bbox[slot] = bbox[slot].max(val);
                    local[slot] = local[slot].max(val);
                }
            }
            let _ = write!(d, "{}{:.2} {:.2} ", if i == 0 { 'M' } else { 'L' }, x, y);
        }
        d.push_str("Z ");
    }
    if !local[0].is_finite() {
        local = [0.0; 4];
    }
    (d, local)
}

/// `restroom.female` → `Restroom female`, for a default marker label.
fn pretty(category: &str) -> String {
    let mut s = category.replace(['.', '_'], " ");
    if let Some(c) = s.get_mut(0..1) {
        c.make_ascii_uppercase();
    }
    s
}
