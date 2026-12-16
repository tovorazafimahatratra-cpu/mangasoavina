// Service worker minimal (phase 1) : met en cache les fichiers statiques pour
// accélérer le chargement sur réseau mobile. Les pages et données ne sont
// jamais mises en cache (données personnelles) ; le hors-ligne du
// recensement arrive en phase 2.
const CACHE = "mangasoavina-statique-v3";
const STATIQUES = ["/static/app.css", "/static/app.js", "/static/htmx-2.0.11.min.js", "/static/logo-192.png"];

self.addEventListener("install", (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(STATIQUES)));
  self.skipWaiting();
});

self.addEventListener("activate", (e) => {
  e.waitUntil(
    caches.keys().then((cles) => Promise.all(cles.filter((c) => c !== CACHE).map((c) => caches.delete(c))))
  );
  self.clients.claim();
});

self.addEventListener("fetch", (e) => {
  const url = new URL(e.request.url);
  if (e.request.method !== "GET" || url.origin !== location.origin || !url.pathname.startsWith("/static/")) {
    return;
  }
  e.respondWith(caches.match(e.request).then((r) => r || fetch(e.request)));
});
