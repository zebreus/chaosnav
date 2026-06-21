# chaosnav

A web-based, offline-capable **interactive indoor event map**. Attendees search the
venue, see live schedule/status overlaid on rooms, and get an approximate
"you-are-here" dot. Built clean-room in Rust/Dioxus, deployed as one isolated
instance per event.

Inspired by [c3nav](https://github.com/c3nav/c3nav), but deliberately scoped much
smaller: we cut c3nav's three hardest subsystems — turn-by-turn routing, the
vector map editor, and native WiFi-scan positioning — and bet on a modern web
stack, the [Apple IMDF](https://register.apple.com/resources/imdf/) standard, and
live schedule data instead.

> **Not** a navigation app. There is no routing, no map editor, no native app, and
> no WiFi-scan positioning. It's a *live, searchable, located map* — closer to a
> smart venue directory than to c3nav.

> **Status: all six MVP slices shipped.** It runs against a *real* building —
> Apple's MIT-licensed **"Dinoseum"** IMDF sample (the San Jose McEnery Convention
> Center, 4 levels, 289 units), vendored under [`data/imdf/`](data/imdf/). The app
> **imports the IMDF, projects it, and renders the active level as SVG**; lets you
> **switch floors**, **search** rooms / restrooms / shops and **fly to** them across
> floors, and shows a **you-are-here dot + accuracy circle** (browser Geolocation,
> with a demo fallback). A **frab schedule importer** writes a cached snapshot to
> **embedded Turso** and re-polls in the background; the snapshot's rooms are
> resolved to map units through an **admin binding console** (`/admin`), overlaid
> **live** on the map with a **stale badge** when the feed is down. A **service
> worker** makes the map installable and available offline. With no feed configured
> it serves a built-in sample agenda, so a bare `CHAOSNAV_IMDF` deploy just works.
> Still ahead (see the [roadmap](#roadmap-to-the-first-real-event)): a self-traced
> venue, a real frab feed, and the nginx/ACME deploy for the first live event.

## Core value (the whole product)

1. **Search & find** — one search box over IMDF amenities/units *and* schedule
   entities (talks, speakers, rooms-by-current-session). The map jumps to and
   highlights the result.
2. **Live dynamic content** — schedule and room status pulled from the event's own
   APIs, bound to map rooms, shown live (with a "stale" badge when offline).
3. **You-are-here dot** — the browser Geolocation API, plotted directly onto the
   georeferenced IMDF. Floor is chosen manually.

## Map interaction

How the map should feel to control — a behavioural contract, not an aspiration.

- **Panning.** You press anywhere on the map and the point under your cursor stays
  welded to it as you move — the map follows your hand exactly, one-to-one, at any
  zoom level. The gesture is continuous: it keeps tracking even if your cursor wanders
  past the edge of the map, and ends only when you release. A drag is purely a drag —
  it never selects or changes anything underneath.
- **Clicking.** A clean click — press and release with no real travel — selects and
  highlights the room under the pointer. Click and drag are told apart by whether the
  pointer actually moved, so an intended click always selects and an intended drag
  never does; there's no ambiguous middle.
- **Zooming.** Scrolling or pinching zooms *toward the cursor*: the spot under your
  pointer is the fixed point, so you can scroll into a specific room and it grows in
  place rather than sliding away. Zoom is smooth and proportional to the size of the
  gesture — a gentle nudge nudges, a firm motion moves more — and it's calibrated per
  input so each device feels natural in its own right: a mouse wheel, a trackpad
  two-finger scroll, and a trackpad pinch all feel right, even though each reports
  motion differently. These gestures act only on the map, never the browser page.
- **Buttons.** The +, −, and Fit controls sit in the corner of the map, always visible
  and reachable at any window size. + and − step the zoom in and out about the centre;
  Fit frames the whole venue. They behave just like wheel zoom, only centre-anchored.
- **You can't get lost.** The view is always anchored to the building. You can never
  pull out so far the venue shrinks to a speck — the most zoomed-out you can go is the
  whole venue framed — and you can never dive in past roughly a single room's worth of
  detail. The map can't be pushed off-screen: there's always venue under you. When you
  reach a limit, the map simply holds there — pushing further does nothing, no drift,
  no creep — and Fit is always the one-tap way back to the whole venue. Every gesture
  leaves you somewhere still oriented on the building.
- **The frame itself.** The map fills its whole area with no wasted margins, and screen
  distance maps to map distance the same in every direction, so a given drag or zoom
  feels identical horizontally and vertically. Room labels and location markers hold a
  constant on-screen size as you zoom, staying legible whether you're looking at the
  entire venue or a single closet.
- **Overall feel.** Direct, predictable, and safe: the map goes exactly where you push
  it, zooms exactly where you point, behaves the same way every time, stops cleanly at
  its limits, and never strands you away from the building — with grab/grabbing cursor
  feedback making it obvious the surface is draggable.

## Map-first layout (no sidebar)

There is no sidebar. The map is **full-bleed** and its controls float as overlays —
one design for every screen size. (Earlier builds packed search, the floor switcher,
the locate buttons and the schedule into a fixed 19 rem sidebar, which ate half a
phone screen; that's gone.)

- **Top app-bar.** A slim bar holds the **search field** (always visible). On wider
  screens it also shows `chaosnav · <current floor>` on the left; on a phone that title
  hides so search takes the full width — so the floor's full name then appears only in
  the bar (desktop), not on mobile. Results render as a **dropdown under the field**,
  scrollable and height-capped, live as you type; tapping one flies to + highlights the
  hit and collapses the dropdown.
- **Floor switcher — bottom-left.** A compact vertical pill of **short codes only**
  (`C Outdoor`, `C`, `P`, `LL`), active floor highlighted. Full names are dropped from
  the control to keep it thumb-sized.
- **Locate — bottom-right.** A **locate** button (⌖) with a **demo-location** button
  below it (demo is a sample-venue crutch, kept for now), stacked above the existing
  **zoom cluster** (`+ / − / Fit`). Geolocation status ("locating…", "located · ±22 m",
  "unavailable") shows as a **transient toast**, not a permanent line.
- **Schedule — a right-hand drawer.** A **📅 trigger** floats top-right carrying a
  **"live" badge** when a session is on now. It opens a panel that **slides in from the
  right** (`min(20rem, 100%)` — full-width on phones, a side panel on desktop) over a
  dimming scrim; dismiss with ✕ or a scrim tap. **Tapping a session closes the drawer
  and flies to + highlights** that room.
- **The live layer stays glanceable** even with the drawer shut: live rooms keep their
  **green highlight on the map** at all times, and the trigger badge signals there's
  something on.

It's a **presentation-only** layer — `ui.rs` (the `MapView` shell) and `main.css`. The
data model, server functions, geolocation, search and viewport math are untouched.

## How it works

```
Event schedule API ──(scheduled importer, server fn)──► Turso ──► regenerate cached JSON ──► CDN
                                                          ▲                                    │
                                  Admin (single login) ───┘ room↔POI bindings          poll ~60s
                                  sets IMDF path/URL + reload                                  │
                                                                                             ▼
IMDF (static GeoJSON, georeferenced) ──► service worker cache ──► Dioxus/WASM PWA ◄───────────┘
                                                                   │ render: SVG VDOM, active level only
                                                                   │ blue dot: navigator.geolocation
                                                                   │ floor: manual switcher
                                                                   │ search: IMDF amenities + schedule
```

- **Map data** is imported as **Apple IMDF** (georeferenced GeoJSON). There is no
  in-app editor; the IMDF is authored externally (we trace it in QGIS — see the
  [roadmap](#roadmap-to-the-first-real-event)) and loaded at runtime from a configured
  path or URL, with an admin "Reload map" button.
- **Live content** is pulled from existing event schedule systems
  (pretalx/frab `schedule.json`, CCC Hub, sched.com, or generic iCal). A scheduled
  importer writes to Turso and regenerates a CDN-cached JSON snapshot that clients
  poll roughly every 60s.
- **Room binding** — schedule rooms are just strings/IDs with no inherent link to a
  map feature. An **admin mapping UI** lets an organizer bind each schedule room to
  its IMDF feature (one-time setup per event).
- **Positioning** uses the browser Geolocation API only. Because IMDF is
  georeferenced in real WGS84 lat/lng, the geolocation coordinate plots directly
  onto the map with no calibration step. This also means **iOS is supported**,
  which c3nav's native WiFi-scan app never was.

## Tech stack

| Area            | Choice                                                       |
| --------------- | ------------------------------------------------------------ |
| Frontend        | **Dioxus** (Rust → WASM), mobile-first PWA                    |
| Renderer        | Custom — **SVG via the Dioxus VDOM**                          |
| Backend         | **Dioxus fullstack** (SSR + server functions, Axum)          |
| Persistence     | Embedded **Turso** (pure-Rust SQLite)                        |
| Map format      | **Apple IMDF** (georeferenced GeoJSON)                        |
| Content source  | Event schedule APIs (pretalx/frab/Hub/sched/iCal)            |
| Live delivery   | Poll a CDN-cached JSON snapshot (~1 min staleness)           |
| Offline         | Service worker — map + search fully offline; live layer online w/ stale badge |
| Tenancy         | One isolated instance per event (subdomain-style)            |
| Config          | Env (secrets/infra) + Turso (event content, admin-editable, env-seeded) |
| Admin auth      | Single password / password-command via env var               |

## Design decisions

Every decision below was resolved deliberately; the rationale matters as much as
the choice.

- **Clean-room, modern stack.** Not a fork of c3nav (which is Django/Python). We
  rebuild the feature set we want in Rust/Dioxus.
- **No routing.** c3nav's headline feature, cut. We're a map + directory, not a
  navigator.
- **No map editor.** Import-only via IMDF. The editor is c3nav's largest subsystem;
  we offload authoring to external IMDF tools.
- **Web-only, Geolocation-only positioning.** No native app. Accepts an approximate,
  floor-blind dot in exchange for working everywhere (incl. iOS) with zero install.
- **One instance per event.** Total data isolation, trivial data model, easy
  spin-up/tear-down. Enables embedded Turso.
- **Poll a cached JSON.** CDN-cacheable, survives a full congress's worth of clients
  for nearly free, ~1 min staleness is fine for schedules.

## Known constraints (designed around, not afterthoughts)

- **Geolocation indoors is fuzzy (~15–50 m) and gives no floor.** The UI always
  renders an *accuracy circle*, never a precise dot, and the floor is selected
  manually. We don't overpromise precision in copy.
- ⬜ **SVG-in-VDOM has a node-count ceiling on low-end phones** (exactly the devices a
  crowded venue brings). The cheap mitigations ship from day one — render **only the
  active level** (its outline, section washes, unit polygons and fixtures), and
  project/round geometry on import — and they're enough on desktop. The heavier ones
  (viewport culling, further geometry simplification) are held back as
  **measurement-driven**: add them only if a real mid-range phone actually stutters on
  the traced venue (see [Biggest open risk](#biggest-open-risk)). This is still the
  project's main performance risk.
- **Room binding is manual, per event.** Accepted as the only reliable approach;
  it's one-time organizer setup.

## Project layout

```
chaosnav/
├── Cargo.toml            # single-crate Dioxus 0.7 fullstack app (web + server features)
├── src/
│   ├── main.rs           # entry point, router, App shell + root-scoped sw.js/manifest
│   ├── ui.rs             # the map view + memoized per-floor polygon layer
│   ├── viewport.rs       # pure viewBox/zoom/fly + unit-class helpers (no rsx, no I/O)
│   ├── search.rs         # substring search over units + POI markers
│   ├── geo.rs            # browser geolocation (web only)
│   ├── api.rs            # public #[get] server functions (venue + schedule snapshot)
│   ├── admin.rs          # /admin console + its auth-gated server functions
│   ├── model.rs          # shared types (Venue/Level/Unit/Label/Snapshot) + projection
│   ├── imdf.rs           # server-only IMDF importer (GeoJSON → projected SVG paths)
│   ├── db.rs             # server-only Turso persistence (settings/bindings/sessions)
│   └── live.rs           # server-only runtime: venue state + frab schedule importer
├── assets/               # main.css, favicon, sw.js + manifest (PWA offline layer)
├── data/imdf/            # vendored Apple "Dinoseum" IMDF sample (embedded via include_str!)
├── flake.nix             # fenix + crane; packages, devShell, NixOS module, VM test
└── nix/
    ├── package.nix       # builds the dx bundle (server binary + public/) via crane
    ├── module.nix        # hardened systemd service (NixOS module)
    └── vm-smoke-test.nix # boots a VM and probes the HTTP endpoints
```

⬜ The importer ([`src/imdf.rs`](src/imdf.rs)) runs only on the server: it parses the
GeoJSON, projects every coordinate into a local equirectangular meter-space, and
pre-builds the SVG `path` for each level outline, unit, section and fixture (plus the
projected marker points) — so the WASM client ships no GeoJSON parser and does no geo
math. The client plots the live Geolocation fix into the same meter-space using the
projection parameters sent with the venue.

It is a **single-crate Dioxus fullstack** app (the recommended 0.7 layout): one crate
compiles to a `web` client (WASM) and a `server` (Axum). Platform code is gated behind
the `web` / `server` Cargo features, which `dx` selects per build.

## Development

Prerequisites: **Nix with flakes enabled**. Everything else (the Rust toolchain with
the `wasm32` target, `dioxus-cli`, `wasm-opt`) comes from the dev shell.

```sh
nix develop                      # enter the dev shell (rustc + dx + tooling)
dx serve --platform web          # run with hot reload at http://localhost:8080
dx build  --platform web         # debug build → target/dx/chaosnav/debug/web/
dx bundle --platform web -r      # release bundle (server binary + public/)
```

Because this is a fullstack crate with no default platform feature, raw `cargo`
invocations (and rust-analyzer) need a feature selected, e.g.
`cargo check --features server` or `--features web`. Building/running through `dx`
selects the right feature per platform automatically.

Build the production server bundle reproducibly with Nix, and run the checks:

```sh
nix build .#default              # → ./result/{server, public/}
nix run   .#default              # run the built server directly
nix flake check                  # clippy + boots the NixOS VM smoke test (Linux)
nix fmt                          # format the Nix files
```

Deploy on NixOS via the flake's module:

```nix
# flake inputs: chaosnav.url = "github:you/chaosnav";
{
  imports = [ chaosnav.nixosModules.default ];
  services.chaosnav = {
    enable = true;
    openFirewall = true;
    settings.PORT = 8080;        # free-form env vars are passed to the server
  };
}
```

> **wasm-bindgen pin.** `wasm-bindgen` does not follow semver, and `dx` refuses to
> bundle the WASM unless the `wasm-bindgen` *crate* version exactly matches the
> `wasm-bindgen-cli` that `dx` runs. The nixpkgs `dioxus-cli` bundles **0.2.118**, so
> `Cargo.toml` pins `wasm-bindgen = "=0.2.118"`. When bumping Dioxus, bump this pin to
> whatever the packaged `dx` ships, and run `cargo update -p wasm-bindgen --precise <v>`.

## MVP build order (tracer-bullet slices)

1. ✅ **IMDF import + SVG render of one level** (static, no live data) — proves the
   renderer, the riskiest piece. *Done: real building, ~290 units, projected on import.*
2. ✅ **Level switcher + search over IMDF amenities** — core value #1. *Done:
   4 floors, only the active level renders; search spans rooms + amenities + shops
   and flies to the result across floors.*
3. ✅ **Geolocation blue dot + accuracy circle** — core value #3. *Done: browser
   Geolocation via a JS eval, plotted through the venue projection, with a demo
   fallback (the sample venue is in San Jose).*
4. ✅ **Schedule importer → Turso → cached JSON → poll → overlay on rooms.** *Done:
   a failure-tolerant frab/pretalx `schedule.json` importer ([`live.rs`](src/live.rs))
   resolves each room to a map unit via the bindings, publishes a cached snapshot
   (persisted to Turso + held in memory) with a `generated_at` stamp, and a
   background task re-polls every `poll_secs`. Clients poll the snapshot and show a
   stale badge when it ages out; on a feed failure the last-good snapshot is kept.
   Falls back to a built-in sample agenda when no feed is configured.*
5. ✅ **Admin login + binding UI** — *Done: a `/admin` route gated by an
   `ADMIN_SECRET` session cookie (Turso `sessions`, constant-time compare, checked
   server-side per call). The binding screen lists every schedule room with a
   per-floor `<optgroup>` dropdown of room-like units; bindings auto-seed by
   normalized name match and a manual bind is sacred (survives re-import and map
   reload). Content settings are editable live, with "Import now" and a validated
   "Reload map" atomic swap.*
6. ✅ **Service worker / PWA offline + stale badges** — *Done: a root-scoped service
   worker ([`sw.js`](assets/sw.js)) caches the app shell + IMDF so the map and search
   work offline (network-first for the live APIs, cache fallback), plus a web manifest
   for install. The live layer shows a stale badge when the snapshot ages out.*

## Roadmap to the first real event

The target for the next phase is **shipping to one real, smaller/regional CCC-style
event**. That flips the priority order: the real-data path moves to the front and the
vendored Dinoseum sample is demoted to a dev fixture. The decisions below were
resolved deliberately; they *refine* the design above where a real deployment forced
specifics (env-driven config, runtime IMDF loading, the frab feed, nginx/ACME).

> **What's already built (against the sample venue).** The backend the slices above
> describe is implemented: env-reconciled content settings with a `source` of
> env/default/admin, runtime IMDF loading + the validated "Reload map" swap, the
> embedded-Turso store, the failure-tolerant frab importer with auto/manual bindings
> that re-heal across re-imports, the admin console, and the PWA service worker. What
> remains below is the **real-world** work: tracing an actual venue, pointing the
> importer at a live frab feed, the talk/speaker search index, and the nginx/ACME
> production deploy — plus hardening `imdf.rs` for IMDF the Apple sample never exercises.

### Map data — trace it ourselves ⬜

- The venue almost certainly has no published IMDF, so we **trace it ourselves from
  the floor plan**, **georeferenced** in real WGS84 (this is what keeps the
  you-are-here dot anchored — a non-georeferenced schematic would break it).
- Toolchain: **QGIS** to georeference the floor-plan raster and digitize features,
  **Apple's IMDF Sandbox** to validate the archive.
- ⬜ Ingest stays **strict IMDF as the single path** (preserving the standards bet), so
  we **harden `imdf.rs`** for real-world variety the Apple sample never exercised:
  `MultiPolygon` geometry, missing `display_point` (fall back to a computed centroid),
  a broader category set, and tolerance for malformed input. The geometry/category
  half of this is shared with — and tracked under — [IMDF feature coverage & semantic
  display](#imdf-feature-coverage-and-semantic-display).
- ⬜ **Map scope is "essential"** to bound the volunteer tracing effort: level outlines,
  categorized unit polygons (room / restroom / stairs / …), amenity points (toilets,
  food, info, exits, first-aid), room-name labels — and now **sections** (assemblies /
  villages) and **fixtures** (stages), which the renderer learns to draw in [IMDF
  feature coverage & semantic display](#imdf-feature-coverage-and-semantic-display).
  **Doors/openings and details stay out** (units are filled with no walls and routing
  is cut, so doors cut nothing; details are ornament).

### IMDF feature coverage and semantic display ⬜

⬜ Today the renderer draws only **unit polygons** plus **amenity/occupant markers** and
ignores the rest of the IMDF feature set — so rooms float on a flat background, the
~70-value unit-category enum collapses to a handful of fills, and amenities are bare
colored dots. This phase **broadens rendering to the structural and zoning layers** and
makes the displayed map **semantically correct** — driven by what an attendee navigates
by, not the airport-shaped spec. (Deliberately out of scope at the end.)

- **Test data — "Dinoseum-as-CCC".** Most of these layers aren't in the Apple sample, so
  we author an **enriched fixture**: the real San Jose geometry *as if it were hosting a
  Congress* — assemblies/villages as `section`s, stages as `fixture`s, a `MultiPolygon`
  unit, richer amenities — **validated through Apple's IMDF Sandbox** before vendoring.
  It becomes the dev bed, the regression fixture, and a better demo than an empty
  convention center.
- **Model — typed layers, raw semantics.** `model.rs` gains explicit per-`Level` fields —
  `outline`, `sections: Vec<Section>`, `fixtures: Vec<Fixture>` — beside the existing
  `units`/`labels`. The raw IMDF `category`/`restriction` strings stay on the features
  **verbatim**; the visual *buckets* are a pure presentation function (where `unit_class`
  already lives), so search and binding keep operating on real categories.
- **Render stack** (back to front): level outline (floor slab) ‹ section washes ‹ unit
  polygons ‹ fixtures ‹ markers (glyphs) ‹ labels ‹ you-are-here dot.
- **Structural outlines.** Parse `level` geometry into `Level.outline` and draw it as the
  floor slab beneath everything. The venue `bbox` — what **Fit** frames and the pan/zoom
  **clamp** anchors to — becomes `union(all level outlines, all units)`, so Fit frames the
  *true* floor and nothing drawn can sit outside the pannable region (honoring the
  "always venue under you" contract). **Prerequisite: `MultiPolygon` support** — outlines
  and sections are routinely MultiPolygon, and the current path builder bails on anything
  but a plain `Polygon`.
- **Unit categories — functional buckets.** Map the ~70-value enum into **~6-8 buckets**
  at the view layer — public room, circulation, vertical (stairs/elevator/escalator/ramp),
  restroom, food, back-of-house, void/structure, outdoor — with `restriction`
  (`employeesonly`/…) as an **orthogonal muted/hatched modifier** on any bucket.
  Presentation-only; the model keeps the raw category.
- **Amenities & kiosks — glyph markers.** Replace color-only dots with a **bespoke ~25
  inline-SVG `<symbol>` set** (`<defs>`/`<use>`), `currentColor`-themeable, one per
  attendee-relevant kind (restroom, elevator, escalator, ATM, food, water, info,
  first-aid, exit, wifi, smoking, parking, kiosk…), with a **generic-dot fallback** so the
  set lands incrementally. **Kiosks** flow through the same marker pipeline
  (`kind='kiosk.*'`; a polygon kiosk reduces to a centroid marker), as does any
  polygon-geometry amenity. **Occupants/exhibits keep text labels** — a business name
  isn't a glyph.
- **Sections — zones.** The headline CCC layer: assemblies/villages drawn as a
  **translucent tinted wash beneath the units** (overlaps blend) with a floating zone
  label. Sections **enter the search index** ("find the Rust assembly"); the **label is
  the click target** (the wash stays non-interactive, so room selection underneath is
  untouched) and selecting one **flies to and frames the whole zone**. Each `Section`
  carries its own bbox; colors come from a fixed palette by stable hash (IMDF sections
  carry no color).
- **Fixtures — role-split.** Bucketed from `category` like units: `stage` → accent fill,
  **named, searchable, label-click fly/frame** (a stage is a real destination);
  `wall`/`obstruction` → solid/hatched, inert, drawn above units;
  `furniture`/`vegetation`/`water`/`desk` → muted, inert. `Fixture` carries
  `name`/`centroid`/`extent` for the stage case.

**Build order** (dependency-sorted):

1. **Importer hardening** — `MultiPolygon` + centroid fallback for missing
   `display_point`. Unblocks every geometric layer below.
2. **The enriched fixture** — author + Sandbox-validate + vendor the Dinoseum-CCC archive;
   make it the dev default.
3. **Structural outlines** + `bbox = union(outlines, units)` (touches the viewport
   clamp/Fit math).
4. **Unit category buckets + `restriction` modifier** (pure CSS/view).
5. **Amenity/kiosk glyph markers** — dot fallback first, glyphs added incrementally.
6. **Sections** — `Section` type, parse, wash + label, search index, label-click fly/frame.
7. **Fixtures** — `Fixture` type, parse, role-split render, stage interactivity.

**Out of scope for this phase:** `opening`s/doors (filled units have no walls and routing
is cut, so doors cut nothing), `detail`s (ornament), `geofence`, `address`, and the
`accessibility` field (a positioning/routing concern we don't surface). The separate
`building`/`venue` envelopes are skipped as redundant for a single-venue event —
per-level outlines suffice.

### Live layer — frab → Turso → now/next

- Build the **full importer + embedded Turso** (persistence, the binding store, and
  history justify the database over a bare in-memory cache).
- The importer speaks the **frab-format `schedule.json`** — the de-facto CCC schedule
  standard, also emitted by pretalx and aggregated by the CCC Hub — so one adapter
  covers whatever backend the orga runs. It must be **failure-tolerant**: if the feed
  is down, keep serving the last good snapshot and mark it stale.
- Surface **"Now & Next" per room only**: each bound room shows its current/next
  session, plus a "happening now" list in the [schedule drawer](#map-first-layout-no-sidebar).
  **Search stays rooms + amenities** for now
  (no talk/speaker index yet). Clients **poll a cached snapshot (~60 s)** that carries
  a `generated_at` timestamp for the stale badge.
- **Time is event-local:** "now" is computed in the event's timezone (from the feed),
  with a debug/time-override so it can be demoed outside the event window.

### Binding & admin

- **Auth is a single password, or a password *command*, supplied via env var**
  (`ADMIN_SECRET`; the command form keeps the secret out of the process
  environment). Login does a **constant-time compare** — a long, random secret is
  the whole defence, so the docs require one; there's no rate-limiting in v1. On
  success the server mints a random token in a **Turso `sessions` table** and sets
  it as an HttpOnly/Secure cookie; every admin server function checks it per
  request, so sessions are revocable server-side. This makes the admin layer
  **depend on the Turso slice landing first**.
- **The admin UI is a `/admin` route in the same crate**, gated entirely by the
  server-fn auth check (client routing is not the boundary). It renders **no map** —
  see the binding UI below — so the attendee map renderer is untouched.
- **Bindings auto-seed by normalized name match** on each import and persist in
  Turso as `bindings(room, unit_id, source, present)`, where `source` is
  `auto | manual`. **Auto-matching only ever fills rooms with no binding and never
  overwrites a manual one** — a hand-binding may deliberately contradict the name
  (`HALL 1` → a unit named *Main Stage*), and that intent is sacred.
- **The binding UI is a list, not a map gesture:** every schedule room name with a
  dropdown beside it of **named, room-like IMDF units, grouped by floor**
  (`<optgroup>` per level, `Name — category` labels, value = unit id). Walkways,
  elevators and unnamed units are filtered out, which keeps the list to the handful
  of real rooms an organizer would bind — and makes hardening `imdf.rs`'s category
  mapping (so session rooms land in a room-like category) load-bearing.
- **Schedule import runs on a background timer every `poll_secs`, plus a manual
  "Import now"** for setup. Each import upserts the distinct room set: new rooms get
  an auto-bind attempt; rooms that vanish from the feed keep their row but are
  flagged **absent** (collapsed below the active rooms — they may return, and
  deleting would lose manual work).
- **A map re-import re-heals bindings rather than dropping them:** a manual binding
  whose unit survives is kept untouched; a manual binding whose unit vanished
  becomes **broken** for a human to re-resolve (never silently re-matched by name);
  an auto binding whose unit vanished is re-matched or falls back to **unmatched**.
  The admin UI surfaces the broken/unmatched queue. The **"Reload map"** action
  itself is described under [Configuration](#configuration-provisioning--deploy).

### Configuration, provisioning & deploy

- **Config splits on one principle — *env sets where the process lives, the admin
  sets what the event is*.** Env vars hold only secrets and infrastructure
  (`ADMIN_SECRET`, `PORT`, `DB_PATH`, `HOST`) and are immutable without a restart.
  Everything else — the IMDF source, the schedule feed URL, `poll_secs`, the
  timezone, the time-override — is *content*, stored in Turso and editable live from
  the admin UI.
- **Content settings reconcile from env on every boot, until an admin takes them
  over.** At startup each content key is reconciled: if no human has set it, its row
  is (re)written from the current env var (`CHAOSNAV_IMDF`, `CHAOSNAV_SCHEDULE_URL`,
  …), or from a built-in default if no env var is set. So an env var stays
  authoritative across restarts — change it and redeploy and the new value takes
  effect — **for as long as the field is still env-owned**. The moment an admin edits
  a field in the UI its `source` flips to `admin`, which *detaches* it from the env
  var: from then on the DB wins and reconciliation leaves it alone.
- **Every settings row records its `source` — `env`, `default`, or `admin`** (the
  same idea as `bindings.source`: *did a human set this, or did the system?*). The
  admin UI badges each field by this ownership state — *from env* means "still tracks
  the env var on restart", *set here* means "admin-owned, env ignored". If an
  env-owned field's env var is later removed, reconciliation falls back to the
  built-in default rather than freezing the last value.
- **The frontend never waits on an admin.** Because every content key always
  resolves — to its env value, an admin override, or a built-in default (the dev
  Dinoseum venue) — the map works on a bare `CHAOSNAV_IMDF` deploy with no admin
  interaction at all. The first-run **setup screen** is a *non-blocking* nudge to
  review/confirm env-or-default content, never a gate; only a genuinely unresolvable
  IMDF source shows the "not configured yet" state.
- The venue IMDF (from the reconciled source above, a path *or* URL — not
  `include_str!`) is parsed at boot and held as **hot-swappable in-memory state**
  (`Arc<Venue>`). The admin **"Reload map"** button re-imports into a *new* venue off
  to the side, validates it (`≥ 1 level && ≥ 1 unit`), and only then **atomically
  swaps** it in; on any failure it keeps serving the old venue and reports the error,
  so attendees never see a half-broken map mid-event. (The schedule importer follows
  the same keep-last-good-on-failure rule, marking the snapshot stale.)
- Deploy on **NixOS + nginx + ACME**. **The operator owns the certificate** (standard
  `services.nginx` + `enableACME`); chaosnav serves plain HTTP and offers a module
  convenience that wires up `virtualHosts.<hostName>` (with `enableACME` / `forceSSL`)
  when a host name is set. **Valid TLS is mandatory** — the browser Geolocation API
  only runs in a secure context, so without a real cert the you-are-here dot is dead.
- **Full PWA:** a service worker caches the app shell, the IMDF, and the last schedule
  snapshot; the live layer shows a **stale badge** when polls fail; installable to the
  home screen.

### Build sequence

The traced IMDF is a slow, external **long pole**; the backend is a parallel track.

1. **Kick off the QGIS trace immediately** (runs in the background).
2. **Thinnest vertical slice to a live HTTPS URL**, against the sample venue:
   env-var config → runtime IMDF loading → importer hardening → frab import →
   now/next → auto-bind-by-name → nginx vhost. This deliberately **surfaces the
   integration risks early** (TLS / secure-context geolocation, real frab-feed quirks).
3. **Admin UI** — auth, manual binding, map reload.
4. **PWA** — offline shell + IMDF + snapshot, stale badge.
5. **Swap in the real traced IMDF**, then the real-phone perf check below.

## Biggest open risk

The custom SVG renderer is the whole bet. The slice-1 spike is **done** and renders a
real Apple sample venue (~290 SVG polygons per level, only the active level mounted)
smoothly on a desktop browser, with the full [map interaction](#map-interaction)
model (cursor-anchored pan/zoom, click-to-select, fly-to). The remaining risk is the
**low-end phone** in a crowded venue — that measurement is still owed. If it doesn't
hold, the pre-agreed fallback is `wgpu` or interop to
[MapLibre GL JS](https://maplibre.org/) — a decision driven by that measurement, not
by argument. Mitigations already in place: active-level-only rendering, import-time
geometry projection/rounding, and non-scaling strokes.

## Test data & attribution

The vendored map is Apple's **"Dinoseum"** IMDF sample — the San Jose McEnery
Convention Center — distributed under the MIT license (© 2019 Apple Inc.). See
[`data/imdf/LICENSE.txt`](data/imdf/LICENSE.txt). It is a complete IMDF archive
(venue, building, 4 levels, 289 units, amenities, occupants, anchors) and stands in
for an organizer-supplied bundle until the upload path exists.

⬜ A hand-authored **enriched variant** — the same geometry as if the venue were hosting
a Congress, with `section`s, `fixture`s and richer amenities — is planned as the dev /
regression fixture and demo venue (see [IMDF feature coverage & semantic
display](#imdf-feature-coverage-and-semantic-display)).

---

**⬜ — planned.** A ⬜ on a heading or paragraph marks content that describes work not yet
(fully) implemented. Remove the marker once everything in that paragraph is built.
