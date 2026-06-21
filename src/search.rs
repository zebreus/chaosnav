//! Substring search over the venue's named units and POI markers (core value #1).

use crate::model::{Unit, Venue};
use crate::viewport::pretty_cat;

/// One search hit: what to show in the result list and where to fly.
pub struct Hit {
    pub label: String,
    pub sub: String,
    pub level: usize,
    /// Unit id to highlight, or empty for a bare marker (no polygon to highlight).
    pub id: String,
    pub centroid: [f64; 2],
    pub extent: f64,
}

/// Substring search over named rooms and amenity/business markers.
pub fn search(v: &Venue, q: &str) -> Vec<Hit> {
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
        // Markers (restrooms, exhibits, shops): match on text or kind, fly to the
        // marker position directly (no polygon, so no highlight).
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

/// First unit (with its level index) whose name matches `room` exactly — used to
/// bind a schedule room string to its map feature.
pub fn find_unit<'a>(v: &'a Venue, room: &str) -> Option<(usize, &'a Unit)> {
    v.levels
        .iter()
        .enumerate()
        .find_map(|(i, l)| l.units.iter().find(|u| u.name.as_deref() == Some(room)).map(|u| (i, u)))
}
