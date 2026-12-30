// node --test phone/test.mjs
import assert from 'node:assert/strict';
import { test } from 'node:test';
import { TEXTS } from './texts.js';
import { linkIn, open, seal, toB64, topic } from './seal.js';

const key = toB64(new Uint8Array(32).fill(7));

test('what the page seals, the app opens (the same text is in phone.rs)', async () => {
  const sealed = await seal(key, 'link', { id: '1', url: 'https://ç.example/ü' }, new Uint8Array(12).fill(1));
  assert.equal(await topic(key, 'link'), 'adma88c0bb288512208bd08219adbc83178');
  assert.equal(sealed, 'AQEBAQEBAQEBAQEBDcPg07KFzj_z-P5UAltSC4qTYIBo5AE8d_LkTAPMV9ay3m2fX6-n_aR1GIonEwN0-1F9Oa-nP7o');
  assert.deepEqual(await open(key, 'link', sealed), { id: '1', url: 'https://ç.example/ü' });
  await assert.rejects(open(key, 'answer', sealed));
});

test('the link in a shared text', () => {
  assert.equal(linkIn('Şuna bak! https://youtu.be/abc?si=1.'), 'https://youtu.be/abc?si=1');
  assert.equal(linkIn('(https://x.y/a)'), 'https://x.y/a');
  assert.equal(linkIn('https://en.wikipedia.org/wiki/A_(b)'), 'https://en.wikipedia.org/wiki/A_(b)');
  assert.equal(linkIn('no link'), '');
});

test('every language has every text', () => {
  const keys = Object.keys(TEXTS.en).sort();
  assert.equal(Object.keys(TEXTS).length, 18);
  for (const [lang, t] of Object.entries(TEXTS)) {
    assert.deepEqual(Object.keys(t).sort(), keys, lang);
    for (const k of keys) assert.equal(t[k].includes('{name}'), TEXTS.en[k].includes('{name}'), `${lang}.${k}`);
  }
});

test('the relay keeps a sealed text for whoever listens later', async () => {
  const { createRelay } = await import('./relay.mjs');
  const server = createRelay();
  await new Promise((r) => server.listen(0, '127.0.0.1', r));
  const base = `http://127.0.0.1:${server.address().port}`;
  try {
    const box = await topic(key, 'link');
    const put = (text) => fetch(`${base}/${box}`, { method: 'POST', body: text });
    assert.equal((await put('one')).status, 200);
    const first = await (await put('two')).json();
    assert.equal((await put('hello there')).status, 400);
    assert.equal((await put('x'.repeat(5000))).status, 413);
    assert.equal((await fetch(`${base}/relay.mjs`)).status, 404);
    assert.equal((await fetch(`${base}/`)).status, 200);
    const read = async (since, want) => {
      const stop = new AbortController();
      const r = await fetch(`${base}/${box}/json?since=${since}`, { signal: stop.signal });
      let text = '';
      for await (const part of r.body) {
        text += new TextDecoder().decode(part);
        const got = text.trim().split('\n').map((l) => JSON.parse(l)).filter((l) => l.event === 'message').map((l) => l.message);
        if (got.length === want.length) {
          assert.deepEqual(got, want);
          break;
        }
      }
      stop.abort();
    };
    await read('all', ['one', 'two']);
    const later = read(first.id, ['three']);
    await new Promise((r) => setTimeout(r, 100));
    await put('three');
    await later;
  } finally {
    server.closeAllConnections();
    server.close();
  }
});
