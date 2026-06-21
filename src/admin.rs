//! The admin layer: a `/admin` route to bind schedule rooms to map features, edit
//! content settings, force a schedule import, and reload the map.
//!
//! This module compiles on **both** targets — the [`Admin`] route component runs in
//! the client, the `#[get]`/`#[post]` server functions run on the server. The real
//! work lives in [`crate::live::ServerState`]; here we only authenticate (an
//! HttpOnly session cookie, checked server-side on every call — client routing is
//! *not* the boundary) and render. The DTOs below cross the wire, so they're plain
//! serializable data shared by both sides.

use dioxus::prelude::*;
use serde::{Deserialize, Serialize};

/// One schedule room and its current binding state, for the admin list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct RoomBinding {
    pub room: String,
    pub unit_id: Option<String>,
    /// `auto` (matched by name) or `manual` (a human bound it).
    pub source: String,
    /// `false` once the room drops out of the feed (kept so it can return).
    pub present: bool,
}

/// A bindable map unit — a named, room-like IMDF feature, with its floor.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct UnitOption {
    pub id: String,
    pub name: String,
    pub category: String,
    pub level: usize,
    pub level_name: String,
}

/// Everything the binding screen needs in one round trip.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct AdminData {
    pub rooms: Vec<RoomBinding>,
    pub units: Vec<UnitOption>,
    /// Content settings as `(key, value, source)` where source ∈ env|default|admin.
    pub settings: Vec<(String, String, String)>,
    pub venue_name: String,
}

/// Outcome of a map reload or import (a nested `Result` is awkward over the wire).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct ActionResult {
    pub ok: bool,
    pub message: String,
}

// --- Cookie helpers (server only) -------------------------------------------

/// The admin session cookie name.
#[cfg(feature = "server")]
const COOKIE: &str = "chaosnav_admin";

/// Read the admin session token from the request's `Cookie` header.
#[cfg(feature = "server")]
async fn request_token() -> String {
    use dioxus::fullstack::http::HeaderMap;
    use dioxus::fullstack::FullstackContext;
    let Ok(headers) = FullstackContext::extract::<HeaderMap, _>().await else {
        return String::new();
    };
    headers
        .get("cookie")
        .and_then(|v| v.to_str().ok())
        .and_then(|raw| {
            raw.split(';').find_map(|kv| {
                let (k, v) = kv.split_once('=')?;
                (k.trim() == COOKIE).then(|| v.trim().to_string())
            })
        })
        .unwrap_or_default()
}

/// Set (or clear, with `None`) the session cookie on the response. `Secure` is on
/// by default (production runs behind TLS); set `CHAOSNAV_INSECURE_COOKIES=1` for
/// plain-HTTP local development.
#[cfg(feature = "server")]
fn set_cookie(token: Option<&str>) {
    use dioxus::fullstack::http::{header::SET_COOKIE, HeaderValue};
    use dioxus::fullstack::FullstackContext;
    let secure = if std::env::var("CHAOSNAV_INSECURE_COOKIES").is_ok() { "" } else { " Secure;" };
    let value = match token {
        Some(t) => format!("{COOKIE}={t}; HttpOnly;{secure} SameSite=Lax; Path=/; Max-Age=2592000"),
        None => format!("{COOKIE}=; HttpOnly;{secure} SameSite=Lax; Path=/; Max-Age=0"),
    };
    if let (Some(ctx), Ok(hv)) = (FullstackContext::current(), HeaderValue::from_str(&value)) {
        ctx.add_response_header(SET_COOKIE, hv);
    }
}

// --- Server functions -------------------------------------------------------

/// Log in with the admin password. On success sets the session cookie and returns
/// `true`. Returns `false` for a wrong password or when admin is unconfigured.
#[post("/api/admin/login")]
pub async fn admin_login(password: String) -> ServerFnResult<bool> {
    match crate::live::state().await.login(&password).await {
        Some(token) => {
            set_cookie(Some(&token));
            Ok(true)
        }
        None => Ok(false),
    }
}

/// Log out: drop the server session and clear the cookie.
#[post("/api/admin/logout")]
pub async fn admin_logout() -> ServerFnResult<()> {
    let token = request_token().await;
    crate::live::state().await.logout(&token).await;
    set_cookie(None);
    Ok(())
}

/// The binding screen data — `None` when the caller isn't an authenticated admin
/// (the client then shows the login form).
#[get("/api/admin/data")]
pub async fn admin_data() -> ServerFnResult<Option<AdminData>> {
    let st = crate::live::state().await;
    if !st.is_admin(&request_token().await).await {
        return Ok(None);
    }
    Ok(Some(st.admin_data().await))
}

/// Bind a room to a unit (empty `unit_id` clears it). Marks the binding manual.
#[post("/api/admin/bind")]
pub async fn admin_bind(room: String, unit_id: Option<String>) -> ServerFnResult<bool> {
    let st = crate::live::state().await;
    if !st.is_admin(&request_token().await).await {
        return Ok(false);
    }
    st.set_binding(&room, unit_id.filter(|s| !s.is_empty())).await;
    Ok(true)
}

/// Edit a content setting (becomes admin-owned). Triggers a re-import.
#[post("/api/admin/setting")]
pub async fn admin_set_setting(key: String, value: String) -> ServerFnResult<bool> {
    let st = crate::live::state().await;
    if !st.is_admin(&request_token().await).await {
        return Ok(false);
    }
    st.set_setting(&key, &value).await;
    Ok(true)
}

/// Force an immediate schedule import.
#[post("/api/admin/import")]
pub async fn admin_import() -> ServerFnResult<ActionResult> {
    let st = crate::live::state().await;
    if !st.is_admin(&request_token().await).await {
        return Ok(ActionResult { ok: false, message: "not authorized".into() });
    }
    st.import_once().await;
    Ok(ActionResult { ok: true, message: "schedule imported".into() })
}

/// Re-import the venue from its configured source and atomically swap it in.
#[post("/api/admin/reload")]
pub async fn admin_reload() -> ServerFnResult<ActionResult> {
    let st = crate::live::state().await;
    if !st.is_admin(&request_token().await).await {
        return Ok(ActionResult { ok: false, message: "not authorized".into() });
    }
    Ok(match st.reload_map().await {
        Ok(n) => ActionResult { ok: true, message: format!("map reloaded · {n} units") },
        Err(e) => ActionResult { ok: false, message: format!("reload failed · {e}") },
    })
}

// --- The /admin route -------------------------------------------------------

/// The admin console. Fetches [`admin_data`]; shows the login form when
/// unauthenticated, otherwise the settings + room-binding UI.
#[component]
pub fn Admin() -> Element {
    let mut data = use_resource(admin_data);

    rsx! {
        main { class: "admin",
            match &*data.read() {
                None => rsx! { p { class: "admin-status", "loading…" } },
                Some(Err(_)) => rsx! { p { class: "admin-status", "couldn't reach the server" } },
                Some(Ok(None)) => rsx! { Login { on_done: move |_| data.restart() } },
                Some(Ok(Some(d))) => rsx! {
                    Console { data: d.clone(), reload: EventHandler::new(move |_| data.restart()) }
                },
            }
        }
    }
}

/// The password gate.
#[component]
fn Login(on_done: EventHandler<()>) -> Element {
    let mut password = use_signal(String::new);
    let mut error = use_signal(|| false);

    let submit = move |_| {
        let pw = password();
        async move {
            error.set(false);
            if let Ok(true) = admin_login(pw).await {
                on_done.call(());
            } else {
                error.set(true);
            }
        }
    };

    rsx! {
        div { class: "login",
            h1 { "chaosnav admin" }
            p { class: "muted", "Enter the admin secret to manage bindings and content." }
            input {
                class: "search",
                r#type: "password",
                placeholder: "admin secret",
                value: "{password}",
                oninput: move |e| password.set(e.value()),
            }
            button { class: "btn primary", onclick: submit, "Sign in" }
            if error() {
                p { class: "err", "Wrong secret, or admin isn't configured (set ADMIN_SECRET)." }
            }
        }
    }
}

/// The authenticated console: content settings, map actions, and the room→unit
/// binding list.
#[component]
fn Console(data: AdminData, reload: EventHandler<()>) -> Element {
    let mut note = use_signal(String::new);

    // Distinct floors (in level order) for the dropdown's <optgroup>s.
    let mut floors: Vec<(usize, String)> =
        data.units.iter().map(|u| (u.level, u.level_name.clone())).collect();
    floors.sort();
    floors.dedup();

    rsx! {
        header { class: "admin-bar",
            h1 { "chaosnav admin" }
            span { class: "muted", "{data.venue_name}" }
            div { class: "spacer" }
            a { class: "btn", href: "/", "← map" }
            button {
                class: "btn",
                onclick: move |_| async move {
                    let _ = admin_logout().await;
                    reload.call(());
                },
                "Sign out"
            }
        }

        if !note().is_empty() {
            p { class: "admin-note", "{note}" }
        }

        section { class: "admin-section",
            h2 { "Content" }
            table { class: "settings",
                for (key, value, source) in data.settings.clone() {
                    SettingRow { name: key, value, source, on_save: reload }
                }
            }
            div { class: "actions",
                button {
                    class: "btn",
                    onclick: move |_| async move {
                        let r = admin_import().await.unwrap_or(ActionResult { ok: false, message: "failed".into() });
                        note.set(r.message);
                    },
                    "Import schedule now"
                }
                button {
                    class: "btn",
                    onclick: move |_| async move {
                        let r = admin_reload().await.unwrap_or(ActionResult { ok: false, message: "failed".into() });
                        note.set(r.message);
                        reload.call(());
                    },
                    "Reload map"
                }
            }
        }

        section { class: "admin-section",
            h2 { "Room bindings" }
            p { class: "muted", "Map each schedule room to the IMDF unit it's held in." }
            ul { class: "bindings",
                for room in data.rooms.clone() {
                    li { class: "binding",
                        div { class: "binding-room",
                            strong { "{room.room}" }
                            if !room.present {
                                span { class: "tag absent", "absent" }
                            }
                            span { class: "tag {room.source}", "{room.source}" }
                        }
                        select {
                            class: "binding-select",
                            value: room.unit_id.clone().unwrap_or_default(),
                            onchange: {
                                let room_name = room.room.clone();
                                move |e: Event<FormData>| {
                                    let room_name = room_name.clone();
                                    let v = e.value();
                                    async move {
                                        let _ = admin_bind(room_name, Some(v)).await;
                                        reload.call(());
                                    }
                                }
                            },
                            option { value: "", "— unbound —" }
                            for (lvl, lvl_name) in floors.clone() {
                                optgroup { label: "{lvl_name}",
                                    for u in data.units.iter().filter(|u| u.level == lvl) {
                                        option {
                                            value: "{u.id}",
                                            selected: room.unit_id.as_deref() == Some(u.id.as_str()),
                                            "{u.name} — {u.category}"
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}

/// One editable settings row (`schedule_url`, `poll_secs`, `imdf_source`, …).
#[component]
fn SettingRow(name: String, value: String, source: String, on_save: EventHandler<()>) -> Element {
    let mut draft = use_signal(|| value.clone());
    let key_for_save = name.clone();
    rsx! {
        tr {
            td { class: "setting-key", "{name}" }
            td {
                input {
                    class: "search",
                    value: "{draft}",
                    oninput: move |e| draft.set(e.value()),
                }
            }
            td { span { class: "tag {source}", "{source}" } }
            td {
                button {
                    class: "btn",
                    onclick: move |_| {
                        let k = key_for_save.clone();
                        let v = draft();
                        async move {
                            let _ = admin_set_setting(k, v).await;
                            on_save.call(());
                        }
                    },
                    "Save"
                }
            }
        }
    }
}
