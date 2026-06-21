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

> **Status: working tracer bullet.** MVP slices 1–4 are implemented and run
> against a *real* building — Apple's MIT-licensed **"Dinoseum"** IMDF sample
> (the San Jose McEnery Convention Center, 4 levels, 289 units), vendored under
> [`data/imdf/`](data/imdf/). Today the app **imports the IMDF, projects it, and
> renders the active level as SVG**; lets you **switch floors**, **search** rooms /
> restrooms / shops and **fly to** them across floors, shows a **you-are-here dot +
> accuracy circle** (browser Geolocation, with a demo fallback), and overlays a
> **live schedule bound to real rooms**. Still on the [plan](#mvp-build-order-tracer-bullet-slices):
> Turso persistence, a real schedule importer, the admin binding UI, and the
> service-worker offline layer (slices 4b–6). The schedule is currently a stubbed
> server function bound to real room IDs.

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

## Planned: map-first layout (no sidebar)

The current build packs search, the floor switcher, the locate buttons and the live
schedule into a fixed **19 rem sidebar** beside the map. That's fine on a desktop but
unwieldy on a phone, where it permanently eats half the screen. The plan is to drop the
sidebar entirely and go **map-first**: a full-bleed map with its controls floating as
overlays — one design for every screen size, and *less* UI code than the split layout
it replaces.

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

This is a **presentation-only** change — `ui.rs` (the `MapView` shell) and `main.css`
(the layout). The data model, server functions, geolocation, search and viewport math
are untouched.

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
| Config          | Env-var driven (12-factor); IMDF loaded from a path/URL at runtime |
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
- **SVG-in-VDOM has a node-count ceiling on low-end phones** (exactly the devices a
  crowded venue brings). The cheap mitigations ship from day one — render **only the
  active level**, and project/round geometry on import — and they're enough on
  desktop. The heavier ones (viewport culling, further geometry simplification) are
  held back as **measurement-driven**: add them only if a real mid-range phone
  actually stutters on the traced venue (see [Biggest open risk](#biggest-open-risk)).
  This is still the project's main performance risk.
- **Room binding is manual, per event.** Accepted as the only reliable approach;
  it's one-time organizer setup.

## Project layout

```
chaosnav/
├── Cargo.toml            # single-crate Dioxus 0.7 fullstack app (web + server features)
├── src/
│   ├── main.rs           # entry point, router, App shell, module wiring
│   ├── ui.rs             # the map view + memoized per-floor polygon layer
│   ├── viewport.rs       # pure viewBox/zoom/fly + unit-class helpers (no rsx, no I/O)
│   ├── search.rs         # substring search over units + POI markers
│   ├── geo.rs            # browser geolocation (web only)
│   ├── api.rs            # #[get] server functions (the client/server boundary)
│   ├── model.rs          # shared types (Venue/Level/Unit/Label) + the projection
│   └── imdf.rs           # server-only IMDF importer (GeoJSON → projected SVG paths)
├── assets/               # main.css, favicon (content-hashed by the asset! macro)
├── data/imdf/            # vendored Apple "Dinoseum" IMDF sample (embedded via include_str!)
├── flake.nix             # fenix + crane; packages, devShell, NixOS module, VM test
└── nix/
    ├── package.nix       # builds the dx bundle (server binary + public/) via crane
    ├── module.nix        # hardened systemd service (NixOS module)
    └── vm-smoke-test.nix # boots a VM and probes the HTTP endpoints
```

The importer ([`src/imdf.rs`](src/imdf.rs)) runs only on the server: it parses the
embedded GeoJSON, projects every coordinate into a local equirectangular
meter-space, and pre-builds each unit's SVG `path` — so the WASM client ships no
GeoJSON parser and does no geo math. The client plots the live Geolocation fix
into the same meter-space using the projection parameters sent with the venue.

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
4. 🟡 **Schedule importer → Turso → cached JSON → poll → overlay on rooms.** *The
   overlay + room binding are done (live rooms highlighted, clickable); the importer
   and Turso are still stubbed by a server function returning real room IDs.*
5. ⬜ **Admin login + binding UI** — replaces the hardcoded bindings.
6. ⬜ **Service worker / PWA offline + stale badges** — hardens for the venue.

## Roadmap to the first real event

The target for the next phase is **shipping to one real, smaller/regional CCC-style
event**. That flips the priority order: the real-data path moves to the front and the
vendored Dinoseum sample is demoted to a dev fixture. The decisions below were
resolved deliberately; they *refine* the design above where a real deployment forced
specifics (env-driven config, runtime IMDF loading, the frab feed, nginx/ACME).

### Map data — trace it ourselves

- The venue almost certainly has no published IMDF, so we **trace it ourselves from
  the floor plan**, **georeferenced** in real WGS84 (this is what keeps the
  you-are-here dot anchored — a non-georeferenced schematic would break it).
- Toolchain: **QGIS** to georeference the floor-plan raster and digitize features,
  **Apple's IMDF Sandbox** to validate the archive.
- Ingest stays **strict IMDF as the single path** (preserving the standards bet and
  the renderer as-is), so we **harden `imdf.rs`** for real-world variety the Apple
  sample never exercised: `MultiPolygon` geometry, missing `display_point` (fall back
  to a computed centroid), a broader category set, and tolerance for malformed input.
- **Map scope is "essential"** to bound the volunteer tracing effort: level outlines,
  categorized unit polygons (room / hall / restroom / stairs / …), amenity points
  (toilets, food, info, exits, first-aid), and room-name labels. Doors/openings,
  fixtures, and sections are **out** for v1.

### Live layer — frab → Turso → now/next

- Build the **full importer + embedded Turso** (persistence, the binding store, and
  history justify the database over a bare in-memory cache).
- The importer speaks the **frab-format `schedule.json`** — the de-facto CCC schedule
  standard, also emitted by pretalx and aggregated by the CCC Hub — so one adapter
  covers whatever backend the orga runs. It must be **failure-tolerant**: if the feed
  is down, keep serving the last good snapshot and mark it stale.
- Surface **"Now & Next" per room only**: each bound room shows its current/next
  session, plus a "happening now" list in the [schedule drawer](#planned-map-first-layout-no-sidebar).
  **Search stays rooms + amenities** for now
  (no talk/speaker index yet). Clients **poll a cached snapshot (~60 s)** that carries
  a `generated_at` timestamp for the stale badge.
- **Time is event-local:** "now" is computed in the event's timezone (from the feed),
  with a debug/time-override so it can be demoed outside the event window.

### Binding & admin

- **Auto-seed bindings by normalized name match** on each import; persist in Turso.
  An **admin UI** resolves the unmatched/ambiguous rooms by hand (pick a room → click
  its unit on the map) and can override any binding.
- **Admin auth = a single password, or a password *command*, supplied via env var**
  (the command form keeps the secret out of the process environment). The admin UI
  also exposes a **"Reload map"** button.

### Configuration, provisioning & deploy

- **All configuration is env-var driven (12-factor).** No per-event rebuilds: one
  generic binary, configured by environment.
- The venue **IMDF is loaded at runtime from an env-var path *or* URL** (not
  `include_str!`), parsed once at boot and held as **hot-swappable in-memory state**
  so the admin "Reload map" button can replace it without a restart. The embedded
  Dinoseum sample remains only as a dev fallback.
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
