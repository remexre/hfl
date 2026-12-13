// Network-first for the app shell, so a deploy shows up on the next launch; the cache is only an
// offline fallback. The API is never cached.
const CACHE = "hfl-shell";

self.addEventListener("install", () => self.skipWaiting());
self.addEventListener("activate", (e) => e.waitUntil(self.clients.claim()));

self.addEventListener("fetch", (e) => {
  const req = e.request;
  const url = new URL(req.url);
  if (req.method !== "GET" || url.origin !== location.origin || url.pathname.startsWith("/api/")) return;
  e.respondWith(
    (async () => {
      try {
        const res = await fetch(req);
        if (res.ok) {
          const copy = res.clone();
          e.waitUntil(caches.open(CACHE).then((c) => c.put(req, copy)));
        }
        return res;
      } catch (err) {
        const hit = await caches.match(req);
        // SPA routes fall back to the cached shell
        const shell = req.mode === "navigate" ? await caches.match(new URL("./", self.registration.scope)) : undefined;
        if (hit || shell) return hit ?? shell;
        throw err;
      }
    })(),
  );
});
