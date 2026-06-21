//! Turso (pure-Rust SQLite) persistence — server feature only.
//!
//! One isolated instance per event means a tiny, embedded database: four small
//! tables holding the *content* of the event (admin-editable settings, the
//! room↔unit bindings, the live schedule snapshot) plus admin sessions. The
//! attendee-facing map/search/geo never touch this — it backs the admin layer and
//! the live importer ([`crate::live`]).
//!
//! Accessors take a borrowed [`Connection`]; [`crate::live::ServerState`] owns the
//! single connection (behind a mutex) and serialises access. SQL stays plain
//! SQLite — numbered placeholders and `INSERT OR REPLACE` upserts — so it runs the
//! same on Turso today and on any SQLite tomorrow.
#![cfg(feature = "server")]

use turso::{Connection, Value};

/// Schema, applied idempotently at startup. `source` columns record *who* set a
/// row — `env`/`default`/`auto` (the system) vs `admin`/`manual` (a human) — so
/// reconciliation and auto-binding never clobber a deliberate human choice.
pub const SCHEMA: &str = "
    CREATE TABLE IF NOT EXISTS settings (
        key    TEXT PRIMARY KEY,
        value  TEXT NOT NULL,
        source TEXT NOT NULL
    );
    CREATE TABLE IF NOT EXISTS bindings (
        room    TEXT PRIMARY KEY,
        unit_id TEXT,
        source  TEXT NOT NULL,
        present INTEGER NOT NULL DEFAULT 1
    );
    CREATE TABLE IF NOT EXISTS sessions (
        token   TEXT PRIMARY KEY,
        created INTEGER NOT NULL
    );
    CREATE TABLE IF NOT EXISTS snapshot (
        id   INTEGER PRIMARY KEY,
        json TEXT NOT NULL
    );
";

pub async fn migrate(conn: &Connection) -> turso::Result<()> {
    conn.execute_batch(SCHEMA).await
}

fn text(v: Value) -> Option<String> {
    match v {
        Value::Text(s) => Some(s),
        _ => None,
    }
}

fn t(s: impl Into<String>) -> Value {
    Value::Text(s.into())
}

// --- Settings ---------------------------------------------------------------

/// `(value, source)` for a settings key, if present.
pub async fn get_setting(conn: &Connection, key: &str) -> Option<(String, String)> {
    let mut rows = conn
        .query("SELECT value, source FROM settings WHERE key = ?", (t(key),))
        .await
        .ok()?;
    let row = rows.next().await.ok()??;
    Some((text(row.get_value(0).ok()?)?, text(row.get_value(1).ok()?)?))
}

pub async fn set_setting(conn: &Connection, key: &str, value: &str, source: &str) -> turso::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO settings(key, value, source) VALUES(?, ?, ?)",
        (t(key), t(value), t(source)),
    )
    .await?;
    Ok(())
}

/// Every setting as `(key, value, source)` — for the admin settings panel.
pub async fn all_settings(conn: &Connection) -> Vec<(String, String, String)> {
    let mut out = Vec::new();
    if let Ok(mut rows) = conn.query("SELECT key, value, source FROM settings ORDER BY key", ()).await {
        while let Ok(Some(row)) = rows.next().await {
            if let (Some(k), Some(v), Some(s)) = (
                row.get_value(0).ok().and_then(text),
                row.get_value(1).ok().and_then(text),
                row.get_value(2).ok().and_then(text),
            ) {
                out.push((k, v, s));
            }
        }
    }
    out
}

// --- Bindings ---------------------------------------------------------------

/// A schedule room and how it maps to the map: `unit_id` (may be unbound), whether
/// a human or the system set it, and whether it's still in the current feed.
#[derive(Clone, Debug)]
pub struct Binding {
    pub room: String,
    pub unit_id: Option<String>,
    pub source: String,
    pub present: bool,
}

pub async fn get_binding(conn: &Connection, room: &str) -> Option<Binding> {
    let mut rows = conn
        .query("SELECT room, unit_id, source, present FROM bindings WHERE room = ?", (t(room),))
        .await
        .ok()?;
    let row = rows.next().await.ok()??;
    Some(Binding {
        room: text(row.get_value(0).ok()?)?,
        unit_id: text(row.get_value(1).ok()?),
        source: text(row.get_value(2).ok()?)?,
        present: !matches!(row.get_value(3), Ok(Value::Integer(0))),
    })
}

pub async fn all_bindings(conn: &Connection) -> Vec<Binding> {
    let mut out = Vec::new();
    if let Ok(mut rows) = conn
        .query("SELECT room, unit_id, source, present FROM bindings ORDER BY present DESC, room", ())
        .await
    {
        while let Ok(Some(row)) = rows.next().await {
            if let Some(room) = row.get_value(0).ok().and_then(text) {
                out.push(Binding {
                    room,
                    unit_id: row.get_value(1).ok().and_then(text),
                    source: row.get_value(2).ok().and_then(text).unwrap_or_else(|| "auto".into()),
                    present: !matches!(row.get_value(3), Ok(Value::Integer(0))),
                });
            }
        }
    }
    out
}

pub async fn upsert_binding(
    conn: &Connection,
    room: &str,
    unit_id: Option<&str>,
    source: &str,
    present: bool,
) -> turso::Result<()> {
    let unit = unit_id.map(t).unwrap_or(Value::Null);
    conn.execute(
        "INSERT OR REPLACE INTO bindings(room, unit_id, source, present) VALUES(?, ?, ?, ?)",
        (t(room), unit, t(source), Value::Integer(present as i64)),
    )
    .await?;
    Ok(())
}

// --- Admin sessions ---------------------------------------------------------

pub async fn create_session(conn: &Connection, token: &str, created: i64) -> turso::Result<()> {
    conn.execute(
        "INSERT OR REPLACE INTO sessions(token, created) VALUES(?, ?)",
        (t(token), Value::Integer(created)),
    )
    .await?;
    Ok(())
}

pub async fn session_exists(conn: &Connection, token: &str) -> bool {
    let Ok(mut rows) = conn.query("SELECT 1 FROM sessions WHERE token = ?", (t(token),)).await else {
        return false;
    };
    matches!(rows.next().await, Ok(Some(_)))
}

pub async fn delete_session(conn: &Connection, token: &str) -> turso::Result<()> {
    conn.execute("DELETE FROM sessions WHERE token = ?", (t(token),)).await?;
    Ok(())
}

// --- Schedule snapshot (single row) -----------------------------------------

pub async fn save_snapshot(conn: &Connection, json: &str) -> turso::Result<()> {
    conn.execute("INSERT OR REPLACE INTO snapshot(id, json) VALUES(0, ?)", (t(json),)).await?;
    Ok(())
}

pub async fn load_snapshot(conn: &Connection) -> Option<String> {
    let mut rows = conn.query("SELECT json FROM snapshot WHERE id = 0", ()).await.ok()?;
    let row = rows.next().await.ok()??;
    text(row.get_value(0).ok()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    // Exercises the actual SQL against a real Turso db: schema, upserts, the
    // null-binding case, settings overwrite, and snapshot round-trip.
    #[tokio::test]
    async fn round_trips() {
        let path = format!("/tmp/chaosnav-dbtest-{}.db", std::process::id());
        let _ = std::fs::remove_file(&path);
        let db = turso::Builder::new_local(&path).build().await.unwrap();
        let conn = db.connect().unwrap();
        migrate(&conn).await.unwrap();

        set_setting(&conn, "poll_secs", "60", "default").await.unwrap();
        set_setting(&conn, "poll_secs", "30", "admin").await.unwrap(); // overwrite
        assert_eq!(get_setting(&conn, "poll_secs").await, Some(("30".into(), "admin".into())));
        assert_eq!(all_settings(&conn).await.len(), 1);

        upsert_binding(&conn, "112", Some("u-112"), "auto", true).await.unwrap();
        upsert_binding(&conn, "HALL 1", None, "auto", true).await.unwrap();
        upsert_binding(&conn, "112", Some("u-main-stage"), "manual", true).await.unwrap();
        let b = get_binding(&conn, "112").await.unwrap();
        assert_eq!(b.unit_id.as_deref(), Some("u-main-stage"));
        assert_eq!(b.source, "manual");
        assert!(get_binding(&conn, "HALL 1").await.unwrap().unit_id.is_none());
        assert_eq!(all_bindings(&conn).await.len(), 2);

        assert!(!session_exists(&conn, "tok").await);
        create_session(&conn, "tok", 123).await.unwrap();
        assert!(session_exists(&conn, "tok").await);
        delete_session(&conn, "tok").await.unwrap();
        assert!(!session_exists(&conn, "tok").await);

        assert!(load_snapshot(&conn).await.is_none());
        save_snapshot(&conn, "{\"a\":1}").await.unwrap();
        save_snapshot(&conn, "{\"a\":2}").await.unwrap();
        assert_eq!(load_snapshot(&conn).await.as_deref(), Some("{\"a\":2}"));

        let _ = std::fs::remove_file(&path);
    }
}
