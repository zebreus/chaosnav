//! Shared data model — compiled into BOTH the server and the WASM client.
//!
//! The server parses georeferenced IMDF (see [`crate::imdf`]) into these flat,
//! already-projected structures and ships them to the client, which only has to
//! draw SVG. Keeping the projection parameters here lets the client plot the live
//! Geolocation coordinate into the same meter-space without any geo math of its own.

use serde::{Deserialize, Serialize};

/// A local equirectangular projection: WGS84 lng/lat → meters east/south of the
/// venue origin. SVG's y-axis points down, so we negate latitude (north = up).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Projection {
    pub lng0: f64,
    pub lat0: f64,
    /// meters per degree of longitude at this latitude
    pub mx: f64,
    /// meters per degree of latitude
    pub my: f64,
}

impl Projection {
    /// Project a WGS84 coordinate into the venue's flat meter-space.
    pub fn project(&self, lng: f64, lat: f64) -> [f64; 2] {
        [(lng - self.lng0) * self.mx, -(lat - self.lat0) * self.my]
    }
}

/// One imported venue, ready to render. Levels are sorted bottom-to-top.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Venue {
    pub name: String,
    pub projection: Projection,
    /// `[min_x, min_y, max_x, max_y]` over every unit, in projected meters.
    pub bbox: [f64; 4],
    pub levels: Vec<Level>,
}

/// One floor of the venue.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Level {
    pub id: String,
    pub ordinal: i32,
    pub name: String,
    pub short_name: String,
    pub units: Vec<Unit>,
    pub labels: Vec<Label>,
}

/// A single room / walkway / fixture: an SVG polygon plus metadata.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Unit {
    pub id: String,
    /// IMDF category, e.g. `room`, `restroom.female`, `elevator`, `walkway`.
    pub category: String,
    pub name: Option<String>,
    /// Pre-built SVG path `d` (exterior ring + holes), in projected meters.
    pub path: String,
    pub centroid: [f64; 2],
    /// Half of the unit's larger bounding-box dimension, in meters — used to
    /// frame the unit when the map flies to it (a hall zooms out, a closet in).
    pub extent: f64,
}

/// A point of interest drawn as a labelled marker (amenity or business).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Label {
    pub text: String,
    /// `restroom`, `elevator`, `escalator`, `stairs`, `exhibit`, `occupant`, …
    pub kind: String,
    pub pos: [f64; 2],
}

/// One live schedule entry. The server resolves `room` (a free-form feed string)
/// to a map feature via the admin bindings, so the client gets `unit_id` ready to
/// highlight and fly to — no name-matching on the client.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ScheduleEntry {
    /// Start time as `HH:MM` (event-local), used to pick the current/next session.
    pub time: String,
    pub title: String,
    /// The schedule's own room string (what the organizer bound).
    pub room: String,
    pub speaker: String,
    /// The bound IMDF unit id, if this room resolved to a map feature.
    pub unit_id: Option<String>,
}

/// The live schedule snapshot the client polls. The importer writes it to Turso and
/// caches it in memory; `generated_at` lets the client (and the offline service
/// worker) show a *stale* badge when the data is older than the polling cadence.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Snapshot {
    pub entries: Vec<ScheduleEntry>,
    /// Unix-epoch milliseconds when this snapshot was last refreshed from source.
    pub generated_at: u64,
    /// The server's polling cadence, so the client can size its stale threshold.
    pub poll_secs: u64,
}
