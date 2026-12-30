// The phone's page and the relay behind it, in one small server without dependencies:
//
//   node phone/relay.mjs            PORT=8080, HOST=0.0.0.0, TRUST_PROXY=1 behind a proxy
//
// It has to be reached over https (a browser seals links only there; localhost works for
// trying). It keeps sealed texts for 12 hours in memory and can't read them. The three calls
// are those of ntfy, so an ntfy server of one's own does the relay's part as well.
import { randomBytes } from 'node:crypto';
import { readFile } from 'node:fs/promises';
import { createServer } from 'node:http';
import { fileURLToPath } from 'node:url';

const KEEP_MS = 12 * 3600 * 1000;
const MAX_TEXT = 4096;
const MAX_IN_BOX = 200;
const MAX_BOXES = 20_000;
const MAX_LISTENERS = 20;
const POSTS_A_MINUTE = 60;

const TYPES = { html: 'text/html; charset=utf-8', js: 'text/javascript; charset=utf-8', css: 'text/css; charset=utf-8', png: 'image/png', webmanifest: 'application/manifest+json' };
const FILES = ['index.html', 'app.js', 'seal.js', 'texts.js', 'sw.js', 'style.css', 'manifest.webmanifest', 'icon-256.png', 'icon-512.png', 'apple-touch-icon.png'];
const BOX = /^\/(adm[0-9a-f]{32})(?:\/(json|sse))?$/;

export function createRelay({ trustProxy = false } = {}) {
  /** Mailbox → `{texts: [{id, time, event, message}], listeners: Set}`. */
  const boxes = new Map();
  const posts = new Map();

  const fresh = (b) => {
    const oldest = Date.now() - KEEP_MS;
    while (b.texts.length && b.texts[0].time * 1000 < oldest) b.texts.shift();
    return b.texts;
  };
  const tidy = setInterval(() => {
    posts.clear();
    for (const [name, b] of boxes) if (!fresh(b).length && !b.listeners.size) boxes.delete(name);
  }, 60_000);
  // Proxies close a line that is quiet for a minute.
  const alive = setInterval(() => {
    for (const b of boxes.values()) for (const l of b.listeners) l.alive();
  }, 30_000);

  const boxOf = (name) => {
    let b = boxes.get(name);
    if (!b && boxes.size < MAX_BOXES) boxes.set(name, (b = { texts: [], listeners: new Set() }));
    return b;
  };

  const server = createServer(async (req, res) => {
    const url = new URL(req.url, 'http://x');
    const answer = (status, body = '', headers = {}) => {
      res.writeHead(status, { 'access-control-allow-origin': '*', 'x-content-type-options': 'nosniff', ...headers });
      res.end(body);
    };
    const [, name, way] = BOX.exec(url.pathname) ?? [];

    if (name && !way && req.method === 'POST') {
      const from = (trustProxy && req.headers['x-forwarded-for']?.split(',').pop().trim()) || req.socket.remoteAddress;
      const n = (posts.get(from) ?? 0) + 1;
      posts.set(from, n);
      if (n > POSTS_A_MINUTE) return answer(429, 'too many');
      let text = '';
      req.setEncoding('utf8');
      for await (const part of req) {
        text += part;
        if (text.length > MAX_TEXT) return answer(413, 'too long');
      }
      if (!/^[\w-]+$/.test(text)) return answer(400, 'not sealed');
      const b = boxOf(name);
      if (!b) return answer(503, 'full');
      const one = { id: randomBytes(9).toString('base64url'), time: Math.floor(Date.now() / 1000), event: 'message', message: text };
      b.texts.push(one);
      if (b.texts.length > MAX_IN_BOX) b.texts.shift();
      for (const l of b.listeners) l.send(one);
      return answer(200, JSON.stringify(one), { 'content-type': 'application/json' });
    }

    if (name && way && req.method === 'GET') {
      const b = boxOf(name);
      if (!b || b.listeners.size >= MAX_LISTENERS) return answer(503, 'full');
      const sse = way === 'sse';
      const line = (v) => (sse ? `data: ${JSON.stringify(v)}\n\n` : `${JSON.stringify(v)}\n`);
      const listener = { send: (v) => res.write(line(v)), alive: () => res.write(sse ? ': alive\n\n' : line({ event: 'keepalive' })) };
      res.writeHead(200, { 'content-type': sse ? 'text/event-stream' : 'application/x-ndjson', 'cache-control': 'no-store', 'x-accel-buffering': 'no', 'access-control-allow-origin': '*' });
      listener.alive();
      const texts = fresh(b);
      // After the one named, or everything when that one is gone.
      const at = texts.findIndex((x) => x.id === url.searchParams.get('since'));
      for (const x of texts.slice(at + 1)) listener.send(x);
      b.listeners.add(listener);
      res.on('close', () => b.listeners.delete(listener));
      return;
    }

    // Shared from another app before the page's worker was there to take it.
    if (req.method === 'POST' && url.pathname === '/share') return answer(303, '', { location: './' });
    const file = url.pathname === '/' ? 'index.html' : url.pathname.slice(1);
    if (req.method !== 'GET' && req.method !== 'HEAD') return answer(405);
    if (!FILES.includes(file)) return answer(404, 'not found');
    const body = await readFile(new URL(file, import.meta.url));
    return answer(200, body, { 'content-type': TYPES[file.split('.').pop()], 'cache-control': 'no-cache', 'referrer-policy': 'no-referrer' });
  });
  server.on('close', () => {
    clearInterval(tidy);
    clearInterval(alive);
  });
  return server;
}

if (process.argv[1] === fileURLToPath(import.meta.url)) {
  const port = Number(process.env.PORT ?? 8080);
  const host = process.env.HOST ?? '0.0.0.0';
  createRelay({ trustProxy: process.env.TRUST_PROXY === '1' }).listen(port, host, () => console.log(`ADM phone page and relay on ${host}:${port}`));
}
