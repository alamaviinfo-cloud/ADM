// Keeps the page on the phone, and takes what other apps share: the shared text is answered here
// and goes on behind the "#", so it never reaches the server the page came from.
const CACHE = 'adm-phone-1';
const FILES = ['./', 'style.css', 'app.js', 'seal.js', 'texts.js', 'manifest.webmanifest', 'icon-256.png'];

self.addEventListener('install', (e) => {
  e.waitUntil(caches.open(CACHE).then((c) => c.addAll(FILES)).then(() => self.skipWaiting()));
});
self.addEventListener('activate', (e) => {
  e.waitUntil(
    caches
      .keys()
      .then((all) => Promise.all(all.filter((k) => k !== CACHE).map((k) => caches.delete(k))))
      .then(() => self.clients.claim()),
  );
});

async function shared(request) {
  const form = await request.formData();
  const text = ['url', 'text', 'title'].map((k) => form.get(k) ?? '').join('\n');
  return Response.redirect(new URL(`./#share=${encodeURIComponent(text)}`, self.registration.scope), 303);
}

self.addEventListener('fetch', (e) => {
  const url = new URL(e.request.url);
  if (url.origin !== location.origin) return;
  if (e.request.method === 'POST' && url.pathname.endsWith('/share')) {
    e.respondWith(shared(e.request));
    return;
  }
  if (e.request.method !== 'GET') return;
  // The newest page when there is internet, the kept one when not.
  e.respondWith(
    fetch(e.request)
      .then((r) => {
        if (r.ok) {
          const copy = r.clone();
          e.waitUntil(caches.open(CACHE).then((c) => c.put(e.request, copy)));
        }
        return r;
      })
      .catch(() => caches.match(e.request, { ignoreSearch: true })),
  );
});
