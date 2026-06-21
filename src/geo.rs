//! Browser geolocation (web only): one `navigator.geolocation` fix via a tiny JS
//! eval. On the server this never runs. Returns `(lng, lat, accuracy_m)`.
//!
//! The fix is in WGS84 lng/lat; the caller plots it through the venue projection
//! so it lands in the same meter-space as the map — no calibration step.

use dioxus::prelude::*;
use serde::Deserialize;

#[derive(Deserialize)]
struct GeoMsg {
    lat: Option<f64>,
    lng: Option<f64>,
    acc: Option<f64>,
}

/// Ask the browser for a single position fix. `None` if geolocation is missing,
/// denied, or times out.
pub async fn locate() -> Option<(f64, f64, f64)> {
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
