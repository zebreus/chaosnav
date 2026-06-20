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

## How it works

```
Event schedule API ──(scheduled importer, server fn)──► Turso ──► regenerate cached JSON ──► CDN
                                                          ▲                                    │
                                  Admin (single login) ───┘ room↔POI bindings          poll ~60s
                                  uploads IMDF zip                                            │
                                                                                             ▼
IMDF (static GeoJSON, georeferenced) ──► service worker cache ──► Dioxus/WASM PWA ◄───────────┘
                                                                   │ render: SVG VDOM, active level only
                                                                   │ blue dot: navigator.geolocation
                                                                   │ floor: manual switcher
                                                                   │ search: IMDF amenities + schedule
```

- **Map data** is imported as **Apple IMDF** (georeferenced GeoJSON). There is no
  in-app editor; organizers author externally and upload an IMDF bundle.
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
| Admin auth      | Single configured admin credential                           |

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
  crowded venue brings). Mitigations are mandatory from day one, not later
  optimizations: render **only the active level**, simplify IMDF geometry on import,
  and viewport-cull. This is the project's main performance risk.
- **Room binding is manual, per event.** Accepted as the only reliable approach;
  it's one-time organizer setup.

## Project layout

```
chaosnav/
├── Cargo.toml            # single-crate Dioxus 0.7 fullstack app (web + server features)
├── src/
│   ├── main.rs           # router, UI components, map rendering, #[get] server functions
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

## Biggest open risk

The custom SVG renderer is the whole bet. The slice-1 spike is **done** and renders a
real Apple sample venue (~290 SVG polygons per level, only the active level mounted)
smoothly on a desktop browser, with pan, zoom, and fly-to. The remaining risk is the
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
