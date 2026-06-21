//! Server runtime: the hot-swappable venue, the live schedule importer, and the
//! lazily-initialised global state that ties them to the Turso database.
//!
//! Everything here is server-only. The flow mirrors the README's "How it works":
//! a background task polls the configured frab `schedule.json` (or serves a
//! built-in sample when none is set), reconciles room↔unit bindings, resolves each
//! entry to a map feature, and publishes a [`Snapshot`] — persisted to Turso as
//! last-good and cached in memory. Failures keep the last good snapshot, which the
//! client then renders with a *stale* badge. The admin layer ([`crate::admin`])
//! drives the same state: editing settings, hand-binding rooms, forcing an import,
//! and atomically swapping in a re-imported map.
#![cfg(feature = "server")]

use crate::admin::{AdminData, RoomBinding, UnitOption};
use crate::db;
use crate::imdf;
use crate::model::{ScheduleEntry, Snapshot, Venue};
use serde_json::Value;
use std::sync::{Arc, RwLock};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::sync::{Mutex, MutexGuard, OnceCell};
use turso::Connection;

const DEFAULT_POLL_SECS: u64 = 60;
/// Content settings reconciled from env on boot: `(key, env var, built-in default)`.
const SETTINGS: [(&str, &str, &str); 3] = [
    ("imdf_source", "CHAOSNAV_IMDF", "embedded"),
    ("schedule_url", "CHAOSNAV_SCHEDULE_URL", ""),
    ("poll_secs", "CHAOSNAV_POLL_SECS", "60"),
];

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

/// The whole server's mutable state. One DB connection (serialised behind a mutex),
/// plus the two things attendees read every request — the venue and the schedule
/// snapshot — held in `RwLock<Arc<…>>` so a reader clones an `Arc` cheaply and the
/// admin can swap either atomically without blocking readers.
pub struct ServerState {
    _db: turso::Database,
    conn: Mutex<Connection>,
    venue: RwLock<Arc<Venue>>,
    snapshot: RwLock<Arc<Snapshot>>,
}

static STATE: OnceCell<Arc<ServerState>> = OnceCell::const_new();

/// The shared server state, initialised on first use (open DB, reconcile settings
/// from env, import the venue, publish a snapshot, and start the poll task).
pub async fn state() -> Arc<ServerState> {
    STATE.get_or_init(ServerState::init).await.clone()
}

impl ServerState {
    async fn init() -> Arc<ServerState> {
        let path = std::env::var("CHAOSNAV_DB")
            .or_else(|_| std::env::var("DB_PATH"))
            .unwrap_or_else(|_| "chaosnav.db".into());
        let database = turso::Builder::new_local(&path)
            .build()
            .await
            .expect("open Turso database");
        let conn = database.connect().expect("connect Turso database");
        db::migrate(&conn).await.expect("apply schema");
        reconcile_settings(&conn).await;

        let venue = load_venue(&conn).await;
        let snapshot = initial_snapshot(&conn, &venue).await;

        let st = Arc::new(ServerState {
            _db: database,
            conn: Mutex::new(conn),
            venue: RwLock::new(Arc::new(venue)),
            snapshot: RwLock::new(Arc::new(snapshot)),
        });

        // Background importer: refresh immediately, then every `poll_secs`.
        let bg = st.clone();
        tokio::spawn(async move {
            loop {
                bg.import_once().await;
                let secs = bg.poll_secs().await;
                tokio::time::sleep(Duration::from_secs(secs.max(5))).await;
            }
        });
        st
    }

    pub fn venue(&self) -> Arc<Venue> {
        self.venue.read().unwrap().clone()
    }

    pub fn snapshot(&self) -> Arc<Snapshot> {
        self.snapshot.read().unwrap().clone()
    }

    async fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().await
    }

    async fn poll_secs(&self) -> u64 {
        let conn = self.conn().await;
        poll_secs_of(&conn).await
    }

    /// One importer pass: read the configured feed (or the sample), reconcile and
    /// resolve bindings, and publish a fresh snapshot. On a feed failure it returns
    /// early, leaving the last-good snapshot in place (so the client shows it stale).
    pub async fn import_once(&self) {
        // Read config under the lock, then release it for the (slow) network fetch.
        let (url, poll) = {
            let conn = self.conn().await;
            let url = setting(&conn, "schedule_url").await.unwrap_or_default();
            (url, poll_secs_of(&conn).await)
        };

        let raw = if url.trim().is_empty() {
            sample_entries()
        } else {
            match fetch_frab(&url).await {
                Some(r) => r,
                None => return, // keep last good → stale
            }
        };

        let venue = self.venue();
        let conn = self.conn().await;
        reconcile_bindings(&conn, &venue, &raw).await;
        let entries = resolve(&conn, raw).await;
        let snap = Snapshot { entries, generated_at: now_ms(), poll_secs: poll };
        if let Ok(json) = serde_json::to_string(&snap) {
            let _ = db::save_snapshot(&conn, &json).await;
        }
        drop(conn);
        *self.snapshot.write().unwrap() = Arc::new(snap);
    }

    // --- Admin-facing operations (auth checked by the caller) ----------------

    /// Verify a password against `ADMIN_SECRET[_COMMAND]` and, on success, mint and
    /// store a session token. `None` if admin is unconfigured or the password is wrong.
    pub async fn login(&self, password: &str) -> Option<String> {
        let secret = admin_secret()?;
        if !ct_eq(password.as_bytes(), secret.as_bytes()) {
            return None;
        }
        let token = gen_token();
        let conn = self.conn().await;
        db::create_session(&conn, &token, now_ms() as i64).await.ok()?;
        Some(token)
    }

    pub async fn logout(&self, token: &str) {
        let conn = self.conn().await;
        let _ = db::delete_session(&conn, token).await;
    }

    pub async fn is_admin(&self, token: &str) -> bool {
        if token.is_empty() {
            return false;
        }
        let conn = self.conn().await;
        db::session_exists(&conn, token).await
    }

    /// The admin binding screen: every schedule room with its current binding,
    /// the room-like unit options (grouped by floor), and the content settings.
    pub async fn admin_data(&self) -> AdminData {
        let venue = self.venue();
        let conn = self.conn().await;
        let rooms = db::all_bindings(&conn)
            .await
            .into_iter()
            .map(|b| RoomBinding {
                room: b.room,
                unit_id: b.unit_id,
                source: b.source,
                present: b.present,
            })
            .collect();
        let settings = db::all_settings(&conn).await;
        drop(conn);

        let mut units = Vec::new();
        for (li, level) in venue.levels.iter().enumerate() {
            for u in &level.units {
                if let (Some(name), true) = (&u.name, is_room_like(&u.category)) {
                    units.push(UnitOption {
                        id: u.id.clone(),
                        name: name.clone(),
                        category: u.category.clone(),
                        level: li,
                        level_name: level.name.clone(),
                    });
                }
            }
        }
        AdminData { rooms, units, settings, venue_name: venue.name.clone() }
    }

    /// Hand-bind a room to a unit (or clear it). Marks the binding `manual` so the
    /// auto-matcher never overwrites it, then republishes the snapshot.
    pub async fn set_binding(&self, room: &str, unit_id: Option<String>) {
        {
            let conn = self.conn().await;
            let _ = db::upsert_binding(&conn, room, unit_id.as_deref(), "manual", true).await;
        }
        self.import_once().await;
    }

    /// Edit a content setting (admin-owned from now on), then re-import so the
    /// change (feed URL, cadence) takes effect immediately.
    pub async fn set_setting(&self, key: &str, value: &str) {
        {
            let conn = self.conn().await;
            let _ = db::set_setting(&conn, key, value, "admin").await;
        }
        self.import_once().await;
    }

    /// Re-import the venue from the configured source into a *new* venue, validate
    /// it, and only then swap it in (README: never serve a half-broken map). On
    /// success returns the new unit count; on failure keeps the old map.
    pub async fn reload_map(&self) -> Result<usize, String> {
        let src = {
            let conn = self.conn().await;
            setting(&conn, "imdf_source").await.unwrap_or_else(|| "embedded".into())
        };
        let venue = load_from_source(&src)?;
        let count: usize = venue.levels.iter().map(|l| l.units.len()).sum();
        *self.venue.write().unwrap() = Arc::new(venue);
        // Re-heal bindings against the new geometry and republish.
        self.import_once().await;
        Ok(count)
    }
}

// --- Settings ---------------------------------------------------------------

async fn setting(conn: &Connection, key: &str) -> Option<String> {
    db::get_setting(conn, key).await.map(|(v, _)| v)
}

async fn poll_secs_of(conn: &Connection) -> u64 {
    setting(conn, "poll_secs").await.and_then(|v| v.parse().ok()).unwrap_or(DEFAULT_POLL_SECS)
}

/// Reconcile each content key from env on boot: env value wins (`source=env`),
/// else the built-in default (`source=default`) — but an admin-owned row is left
/// untouched (it has detached from the env var). A removed env var falls back to
/// the default rather than freezing the last value.
async fn reconcile_settings(conn: &Connection) {
    for (key, envvar, default) in SETTINGS {
        if db::get_setting(conn, key).await.map(|(_, s)| s) == Some("admin".into()) {
            continue;
        }
        match std::env::var(envvar) {
            Ok(v) => {
                let _ = db::set_setting(conn, key, &v, "env").await;
            }
            Err(_) => {
                let _ = db::set_setting(conn, key, default, "default").await;
            }
        }
    }
}

// --- Venue loading ----------------------------------------------------------

async fn load_venue(conn: &Connection) -> Venue {
    let src = setting(conn, "imdf_source").await.unwrap_or_else(|| "embedded".into());
    load_from_source(&src).unwrap_or_else(|_| imdf::parse(&imdf::embedded()))
}

/// Parse a venue from `embedded` or a directory path, validating it has geometry.
fn load_from_source(src: &str) -> Result<Venue, String> {
    let sources = if src.is_empty() || src == "embedded" {
        imdf::embedded()
    } else {
        imdf::from_dir(src).map_err(|e| format!("read {src}: {e}"))?
    };
    let v = imdf::parse(&sources);
    let units: usize = v.levels.iter().map(|l| l.units.len()).sum();
    if v.levels.is_empty() || units == 0 {
        return Err("imported venue has no levels or units".into());
    }
    Ok(v)
}

// --- Schedule import --------------------------------------------------------

/// A schedule entry before binding resolution.
struct Raw {
    time: String,
    title: String,
    room: String,
    speaker: String,
}

/// Fetch a frab/pretalx `schedule.json` and parse it. `None` on any network or
/// parse failure — the caller then keeps the last-good snapshot.
async fn fetch_frab(url: &str) -> Option<Vec<Raw>> {
    let body = reqwest::Client::new()
        .get(url)
        .timeout(Duration::from_secs(15))
        .send()
        .await
        .ok()?
        .text()
        .await
        .ok()?;
    parse_frab(&body)
}

/// Parse the frab format: `schedule.conference.days[].rooms` is a map of room name
/// to a list of events (`title`, `start`, `persons[].public_name`). Failure-tolerant.
fn parse_frab(json: &str) -> Option<Vec<Raw>> {
    let v: Value = serde_json::from_str(json).ok()?;
    let days = v.get("schedule")?.get("conference")?.get("days")?.as_array()?;
    let mut out = Vec::new();
    for day in days {
        let Some(rooms) = day.get("rooms").and_then(Value::as_object) else { continue };
        for (room_name, events) in rooms {
            for e in events.as_array().into_iter().flatten() {
                let title = e.get("title").and_then(Value::as_str).unwrap_or_default().to_string();
                if title.is_empty() {
                    continue;
                }
                let time = hhmm(e.get("start").and_then(Value::as_str).unwrap_or_default());
                let room = e
                    .get("room")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .unwrap_or_else(|| room_name.clone());
                let speaker = e
                    .get("persons")
                    .and_then(Value::as_array)
                    .map(|a| {
                        a.iter()
                            .filter_map(|p| {
                                p.get("public_name").or_else(|| p.get("name")).and_then(Value::as_str)
                            })
                            .collect::<Vec<_>>()
                            .join(", ")
                    })
                    .unwrap_or_default();
                out.push(Raw { time, title, room, speaker });
            }
        }
    }
    out.sort_by(|a, b| a.time.cmp(&b.time));
    Some(out)
}

/// `2026-06-21T11:00:00+02:00` or `11:00` → `11:00`.
fn hhmm(start: &str) -> String {
    match start.find('T') {
        Some(i) => start.get(i + 1..i + 6).unwrap_or_default().to_string(),
        None => start.get(0..5).unwrap_or(start).to_string(),
    }
}

/// The built-in sample agenda — served when no feed is configured, so the app is
/// alive on a bare deploy. Rooms `112/113/114` match real Dinoseum units by name.
fn sample_entries() -> Vec<Raw> {
    let rows = [
        ("09:00", "Opening Event", "HALL 1", "Orga"),
        ("10:30", "Keynote: Indoor Maps", "HALL 2", "A. Cartographer"),
        ("12:00", "Rust on the Web", "112", "F. Erris"),
        ("13:30", "Lightning Talks", "113", "Various"),
        ("15:00", "IMDF Deep Dive", "114", "S. Topo"),
        ("16:30", "Closing", "HALL 3", "Orga"),
    ];
    rows.iter()
        .map(|(t, ti, r, s)| Raw { time: (*t).into(), title: (*ti).into(), room: (*r).into(), speaker: (*s).into() })
        .collect()
}

// --- Binding reconciliation -------------------------------------------------

/// `Hall 1` / `hall-1` / `HALL  1` → `hall1`, for tolerant name matching.
fn normalize(s: &str) -> String {
    s.chars().filter(|c| c.is_alphanumeric()).flat_map(char::to_lowercase).collect()
}

/// Units a session could plausibly be held in — named, and not circulation or
/// back-of-house. Drives both auto-matching and the admin dropdown.
pub fn is_room_like(category: &str) -> bool {
    const SKIP: [&str; 8] =
        ["walkway", "elevator", "escalator", "stairs", "steps", "opentobelow", "nonpublic", "parking"];
    !SKIP.iter().any(|p| category.starts_with(p))
}

/// First room-like unit whose name normalizes to the room's, if any.
fn auto_match(venue: &Venue, room: &str) -> Option<String> {
    let key = normalize(room);
    if key.is_empty() {
        return None;
    }
    venue
        .levels
        .iter()
        .flat_map(|l| &l.units)
        .find(|u| {
            is_room_like(&u.category) && u.name.as_deref().map(|n| normalize(n) == key).unwrap_or(false)
        })
        .map(|u| u.id.clone())
}

/// Bring the bindings table in line with the current feed: rooms that vanished are
/// flagged absent (kept, may return); current rooms are present, and any auto/unset
/// binding is (re)filled by name — never overwriting a `manual` choice.
async fn reconcile_bindings(conn: &Connection, venue: &Venue, raw: &[Raw]) {
    let rooms: std::collections::BTreeSet<&str> = raw.iter().map(|r| r.room.as_str()).collect();
    for b in db::all_bindings(conn).await {
        if b.present && !rooms.contains(b.room.as_str()) {
            let _ = db::upsert_binding(conn, &b.room, b.unit_id.as_deref(), &b.source, false).await;
        }
    }
    for room in &rooms {
        match db::get_binding(conn, room).await {
            Some(b) => {
                let unit = if b.source != "manual" {
                    // Auto bindings re-heal against the live geometry each import.
                    auto_match(venue, room).or(b.unit_id)
                } else {
                    b.unit_id
                };
                let source = if b.source == "manual" { "manual" } else { "auto" };
                let _ = db::upsert_binding(conn, room, unit.as_deref(), source, true).await;
            }
            None => {
                let unit = auto_match(venue, room);
                let _ = db::upsert_binding(conn, room, unit.as_deref(), "auto", true).await;
            }
        }
    }
}

/// Attach each raw entry's resolved unit id (from its binding).
async fn resolve(conn: &Connection, raw: Vec<Raw>) -> Vec<ScheduleEntry> {
    let mut out = Vec::with_capacity(raw.len());
    for r in raw {
        let unit_id = db::get_binding(conn, &r.room).await.and_then(|b| b.unit_id);
        out.push(ScheduleEntry { time: r.time, title: r.title, room: r.room, speaker: r.speaker, unit_id });
    }
    out
}

/// Build the first snapshot at boot: the persisted last-good if present, else a
/// freshly-resolved sample so the app has data before the importer's first pass.
async fn initial_snapshot(conn: &Connection, venue: &Venue) -> Snapshot {
    if let Some(json) = db::load_snapshot(conn).await
        && let Ok(s) = serde_json::from_str::<Snapshot>(&json)
    {
        return s;
    }
    let raw = sample_entries();
    reconcile_bindings(conn, venue, &raw).await;
    let entries = resolve(conn, raw).await;
    Snapshot { entries, generated_at: now_ms(), poll_secs: poll_secs_of(conn).await }
}

// --- Admin auth helpers -----------------------------------------------------

/// The admin secret from `ADMIN_SECRET_COMMAND` (run it, take stdout) or
/// `ADMIN_SECRET` (literal). `None` ⇒ admin disabled.
fn admin_secret() -> Option<String> {
    if let Ok(cmd) = std::env::var("ADMIN_SECRET_COMMAND") {
        let out = std::process::Command::new("sh").arg("-c").arg(&cmd).output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        return (!s.is_empty()).then_some(s);
    }
    std::env::var("ADMIN_SECRET").ok().filter(|s| !s.is_empty())
}

/// Constant-time byte compare (length may differ; the secret's entropy is the
/// defence, per the README — no rate limiting in v1).
fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

fn gen_token() -> String {
    let mut b = [0u8; 32];
    let _ = getrandom::getrandom(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_frab_schedule() {
        let json = r#"{ "schedule": { "conference": { "title": "C", "days": [
            { "rooms": {
                "112": [ {"title": "Talk A", "start": "2026-06-21T11:00:00+00:00",
                          "persons": [{"public_name": "Ada"}], "room": "112"} ],
                "Saal Zeta": [ {"title": "Talk B", "start": "12:30",
                                "persons": [{"name": "Bob"}, {"public_name": "Cy"}]} ]
            } }
        ] } } }"#;
        let mut got = parse_frab(json).expect("parses");
        got.sort_by(|a, b| a.time.cmp(&b.time));
        assert_eq!(got.len(), 2);
        assert_eq!(got[0].time, "11:00");
        assert_eq!(got[0].title, "Talk A");
        assert_eq!(got[0].room, "112");
        assert_eq!(got[0].speaker, "Ada");
        // Falls back to the room-map key, joins persons (name|public_name).
        assert_eq!(got[1].time, "12:30");
        assert_eq!(got[1].room, "Saal Zeta");
        assert_eq!(got[1].speaker, "Bob, Cy");
    }

    #[test]
    fn malformed_feed_is_rejected_not_panicked() {
        assert!(parse_frab("not json").is_none());
        assert!(parse_frab("{}").is_none());
        // Valid JSON, wrong shape → no days → None (caller keeps last good).
        assert!(parse_frab(r#"{"schedule":{"conference":{}}}"#).is_none());
    }

    #[test]
    fn normalize_is_tolerant() {
        assert_eq!(normalize("HALL  1"), "hall1");
        assert_eq!(normalize("Hall-1"), "hall1");
        assert_eq!(normalize(" 112 "), "112");
    }

    // End-to-end network path: serve a frab body over a real socket and fetch it,
    // exercising reqwest + parse together (no external tools).
    #[tokio::test]
    async fn fetches_and_parses_over_http() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let body = r#"{"schedule":{"conference":{"days":[{"rooms":{
            "113":[{"title":"Networked Talk","start":"2026-06-21T09:30:00+00:00","persons":[{"public_name":"Zed"}],"room":"113"}]
        }}]}}}"#;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 1024];
            let _ = sock.read(&mut buf).await;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            let _ = sock.write_all(resp.as_bytes()).await;
            let _ = sock.flush().await;
        });

        let got = fetch_frab(&format!("http://{addr}/schedule.json")).await.expect("fetched + parsed");
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].title, "Networked Talk");
        assert_eq!(got[0].room, "113");
        assert_eq!(got[0].time, "09:30");

        // An unreachable URL fails cleanly (the importer would keep last-good).
        assert!(fetch_frab("http://127.0.0.1:1/nope").await.is_none());
    }
}
