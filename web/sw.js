// Service worker: the Web IDE without a network, once seen with one.
//
// Network first: online, the page and the module always come from the
// server (with the browser's HTTP cache), so the page never mixes an old
// app.js with a new module; each answer is kept. Offline, the kept ones are
// served. Only the IDE's own files are handled: files opened with ?url= are
// not kept.

const CACHE = 'kaitai-rs-ide';
const FILES = [
  './',
  'app.js',
  'worker.js',
  'agents.js',
  'kaitai_wasm.wasm.gz',
  'manifest.webmanifest',
  'fonts/jetbrains-mono-latin-400-normal.woff2',
  'fonts/jetbrains-mono-latin-700-normal.woff2',
  'img/landscape.png',
  'img/icon.svg',
  'img/icon-192.png',
  'img/icon-512.png',
];
const urls = new Set(FILES.map((f) => new URL(f, self.registration.scope).href));
// The page under its other names.
const page = new URL('./', self.registration.scope).href;
urls.add(new URL('index.html', page).href);

self.addEventListener('install', (e) => {
  // Each on its own: one missing (kaitai_wasm.wasm.gz before web/build.sh)
  // does not prevent the others.
  e.waitUntil(
    caches
      .open(CACHE)
      .then((c) => Promise.all(FILES.map((f) => c.add(f).catch(() => {}))))
      .then(() => self.skipWaiting()),
  );
});

self.addEventListener('activate', (e) => e.waitUntil(self.clients.claim()));

self.addEventListener('fetch', (e) => {
  const req = e.request;
  if (req.method !== 'GET') return;
  const url = new URL(req.url);
  url.search = '';
  url.hash = '';
  const navigation = req.mode === 'navigate' && url.href.startsWith(page);
  const key = navigation || url.href === new URL('index.html', page).href ? page : url.href;
  if (!navigation && !urls.has(key)) return;
  e.respondWith(
    (async () => {
      const cache = await caches.open(CACHE);
      try {
        const res = await fetch(req);
        if (res.ok) await cache.put(key, res.clone());
        return res;
      } catch (err) {
        const kept = await cache.match(key);
        if (kept) return kept;
        throw err;
      }
    })(),
  );
});
