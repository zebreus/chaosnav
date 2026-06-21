// chaosnav service worker — offline app shell + last-known live data.
//
// Strategy (README slice 6): the map and search must work fully offline; the live
// schedule works online and shows a stale badge otherwise.
//   - App shell + hashed wasm/js/css assets: cache-first, populated at runtime as
//     they're fetched (the filenames are content-hashed, so we can't precache them
//     by name — caching on first online visit is what makes later visits offline).
//   - /api/venue: network-first, fall back to the cached venue (map works offline).
//   - /api/schedule: network-first, fall back to the cached snapshot — whose old
//     `generated_at` then drives the client's stale badge.
//   - POST (admin server functions): never cached.
const CACHE = "chaosnav-v1";

self.addEventListener("install", (e) => self.skipWaiting());

self.addEventListener("activate", (e) => {
  e.waitUntil(
    (async () => {
      const keys = await caches.keys();
      await Promise.all(keys.filter((k) => k !== CACHE).map((k) => caches.delete(k)));
      await self.clients.claim();
    })()
  );
});

async function networkFirst(req) {
  const cache = await caches.open(CACHE);
  try {
    const res = await fetch(req);
    if (res && res.ok) cache.put(req, res.clone());
    return res;
  } catch (_) {
    const hit = await cache.match(req);
    if (hit) return hit;
    throw _;
  }
}

async function cacheFirst(req) {
  const cache = await caches.open(CACHE);
  const hit = await cache.match(req);
  if (hit) {
    // Refresh in the background for next time.
    fetch(req).then((res) => res && res.ok && cache.put(req, res.clone())).catch(() => {});
    return hit;
  }
  const res = await fetch(req);
  if (res && res.ok) cache.put(req, res.clone());
  return res;
}

self.addEventListener("fetch", (e) => {
  const req = e.request;
  if (req.method !== "GET") return; // let POSTs (server fns) hit the network
  const url = new URL(req.url);
  if (url.origin !== self.location.origin) return;

  if (url.pathname.startsWith("/api/")) {
    e.respondWith(networkFirst(req));
  } else {
    e.respondWith(cacheFirst(req));
  }
});
