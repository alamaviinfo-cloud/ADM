// The page in a real browser: sharing from another app, and no internet.
// From `extension/` (it has Playwright): node ../phone/e2e.mjs
import assert from 'node:assert/strict';
import { createRequire } from 'node:module';
import { createRelay } from './relay.mjs';
import { open, seal, toB64, topic } from './seal.js';

const { chromium } = createRequire(new URL('../extension/package.json', import.meta.url))('playwright');
const server = createRelay();
await new Promise((r) => server.listen(0, '127.0.0.1', r));
const base = `http://localhost:${server.address().port}`;
const key = toB64(crypto.getRandomValues(new Uint8Array(32)));
const browser = await chromium.launch({ executablePath: process.env.ADM_E2E_CHROME_PATH });
try {
  const context = await browser.newContext({ viewport: { width: 390, height: 844 }, locale: 'tr-TR' });
  const page = await context.newPage();
  const errors = [];
  page.on('console', (m) => m.type() === 'error' && errors.push(m.text()));
  await page.goto(`${base}/#k=${key}&n=Ev`);
  await page.waitForFunction(async () => (await navigator.serviceWorker.ready).active?.state === 'activated');
  await page.reload();
  assert.equal(new URL(page.url()).hash, '', 'the key left the address');
  assert.deepEqual(errors, []);

  // What Android does when another app shares to the page.
  const asked = [];
  server.prependListener('request', (r) => asked.push(`${r.method} ${r.url}`));
  // (From a page without this one's policy, which lets no form go anywhere.)
  await page.goto(`${base}/style.css`);
  await page.evaluate(() => {
    const f = Object.assign(document.createElement('form'), { method: 'POST', action: '/share', enctype: 'multipart/form-data' });
    f.append(Object.assign(document.createElement('input'), { name: 'text', value: 'Şuna bak https://example.com/a?b=1' }));
    document.body.append(f);
    HTMLFormElement.prototype.submit.call(f);
  }).catch(() => {});
  await page.locator('.row').waitFor({ timeout: 5000 }).catch(() => {});
  const shared = await page.evaluate(() => JSON.parse(localStorage.getItem('adm.links') ?? '[]'));
  assert.equal(shared[0]?.url, 'https://example.com/a?b=1', asked.join('\n'));
  assert.ok(!asked.some((a) => a.includes('/share')), 'the shared text never reached the server');

  // The computer's answer.
  await fetch(`${base}/${await topic(key, 'answer')}`, { method: 'POST', body: await seal(key, 'answer', { id: shared[0].id, state: 'done', title: 'a.bin' }) });
  await page.locator('.row.is-done').waitFor({ timeout: 5000 });

  // No internet: the page opens, the link waits and goes out by itself.
  await context.setOffline(true);
  await page.reload();
  await page.fill('#link', 'https://example.com/later');
  await page.click('.go');
  await page.locator('.row.is-offline').waitFor({ timeout: 5000 });
  await context.setOffline(false);
  await page.locator('.row.is-waiting').waitFor({ timeout: 5000 });
  const r = await fetch(`${base}/${await topic(key, 'link')}/json?since=all`);
  const got = [];
  for await (const part of r.body) {
    for (const l of new TextDecoder().decode(part).trim().split('\n')) {
      const v = JSON.parse(l);
      if (v.event === 'message') got.push((await open(key, 'link', v.message)).url);
    }
    if (got.length >= 2) break;
  }
  assert.deepEqual(got, ['https://example.com/a?b=1', 'https://example.com/later']);
  console.log('phone page: sharing, answers and no internet all work');
} finally {
  await browser.close();
  server.closeAllConnections();
  server.close();
}
