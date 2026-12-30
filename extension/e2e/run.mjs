// End-to-end test: real Chromium (Playwright's build) + unpacked extension +
// real adm-native-host binary + mock app.
//
//   npm run build && cargo build -p prism-native-host --release && npm run e2e
//
// Env: ADM_E2E_HEADED=1 to watch, ADM_HOST_EXE=<path> to use another host binary,
//      ADM_E2E_BROWSERS=chromium[,chrome] registry keys to register (Windows).
import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { copyFileSync, existsSync, mkdtempSync, readFileSync, readdirSync, rmSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { mkdirSync, writeFileSync } from 'node:fs';
import { chromium } from 'playwright';
import { startMockApp } from './mock-app.mjs';
import { startSite } from './site.mjs';

const here = dirname(fileURLToPath(import.meta.url));
const shots = join(here, 'artifacts');
const extDir = resolve(here, '..', 'build', 'chromium');
const repo = resolve(here, '..', '..');
const EXPECTED_ID = 'fdmhgkhlbjbbhkcmnjhgbmpcjdpigblm';
const builtHost =
  process.env.ADM_HOST_EXE ??
  [join(repo, 'target', 'release', 'adm-native-host.exe'), join(repo, 'target', 'release', 'adm-native-host'), join(repo, 'target', 'debug', 'adm-native-host.exe'), join(repo, 'target', 'debug', 'adm-native-host')].find(existsSync);
const headed = process.env.ADM_E2E_HEADED === '1';
// Optional: a specific Chromium/Chrome-for-Testing executable (branded Chrome/Edge can't side-load extensions).
const chromePath = process.env.ADM_E2E_CHROME_PATH;
// Playwright's Chromium (a Chrome for Testing build) reads HKCU\Software\Chromium\NativeMessagingHosts.
const browsers = process.env.ADM_E2E_BROWSERS ?? 'chromium';

if (!existsSync(join(extDir, 'manifest.json'))) throw new Error('build the extension first: npm run build');
if (!builtHost) throw new Error('build the host first: cargo build -p prism-native-host --release');

const results = [];
const step = async (name, fn) => {
  const t = Date.now();
  try {
    const info = await fn();
    results.push({ name, ok: true, ms: Date.now() - t, info });
    console.log(`  ✔ ${name}${info ? ` — ${info}` : ''}`);
  } catch (e) {
    results.push({ name, ok: false, ms: Date.now() - t, info: e.message });
    console.log(`  ✘ ${name}\n    ${e.stack ?? e}`);
  }
};
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
/** The source card's closed shadow root, over the debugging protocol; its buttons get real clicks. */
async function sourceCard(page, ready) {
  const cdp = await page.context().newCDPSession(page);
  const attr = (n, k) => {
    const i = (n.attributes ?? []).indexOf(k);
    return i < 0 ? undefined : n.attributes[i + 1];
  };
  return until(async () => {
    const { root } = await cdp.send('DOM.getDocument', { depth: -1, pierce: true });
    const out = { text: '', acts: {} };
    const walk = (n, inside) => {
      if (n.nodeName === 'STYLE') return;
      if (inside && n.nodeType === 3) out.text += `${n.nodeValue}\n`;
      if (inside && attr(n, 'data-act')) out.acts[attr(n, 'data-act')] = n.nodeId;
      for (const c of [...(n.children ?? []), ...(n.shadowRoots ?? [])]) walk(c, inside || attr(n, 'data-adm-source') !== undefined);
    };
    walk(root, false);
    if (!out.text || !ready(out)) return null;
    out.click = async (act) => {
      const { model } = await cdp.send('DOM.getBoxModel', { nodeId: out.acts[act] });
      const [x1, y1, , , x2, y2] = model.border;
      await page.mouse.click((x1 + x2) / 2, (y1 + y2) / 2);
    };
    return out;
  }, 5000, 'the source card');
}
/** A popup screenshot at the size the browser opens it: its width, as tall as its content. */
async function popupShot(popup, path) {
  await popup.setViewportSize({ width: 400, height: 120 });
  const h = await popup.evaluate(() => Math.min(600, document.documentElement.scrollHeight));
  await popup.setViewportSize({ width: 400, height: h });
  await sleep(350); // buttons fade to a new colour scheme in .15s
  await popup.screenshot({ path });
}
async function until(fn, timeoutMs = 5000, what = 'condition') {
  const end = Date.now() + timeoutMs;
  for (;;) {
    const v = await fn();
    if (v) return v;
    if (Date.now() > end) throw new Error(`timed out waiting for ${what}`);
    await sleep(50);
  }
}

// ---- registry backup/restore (Windows) -----------------------------------------
const REG_KEYS = { chromium: 'HKCU\\Software\\Chromium\\NativeMessagingHosts\\org.adm.host', chrome: 'HKCU\\Software\\Google\\Chrome\\NativeMessagingHosts\\org.adm.host' };
function regRead(key) {
  try {
    const out = execFileSync('reg', ['query', key, '/ve'], { encoding: 'utf8', stdio: ['ignore', 'pipe', 'ignore'] });
    return /REG_SZ\s+(.*)/.exec(out)?.[1]?.trim() ?? null;
  } catch {
    return null;
  }
}
function regExists(key) {
  try {
    execFileSync('reg', ['query', key], { stdio: 'ignore' });
    return true;
  } catch {
    return false;
  }
}
const parentOf = (key) => key.slice(0, key.lastIndexOf('\\'));
function regRestore(key, value) {
  if (value === null) {
    try {
      execFileSync('reg', ['delete', key, '/f'], { stdio: 'ignore' });
    } catch {
      /* absent */
    }
  } else execFileSync('reg', ['add', key, '/ve', '/d', value, '/f'], { stdio: 'ignore' });
}

// ---- setup ---------------------------------------------------------------------
mkdirSync(shots, { recursive: true });
const tmp = mkdtempSync(join(tmpdir(), 'prism-e2e-'));
const dataDir = join(tmp, 'data');
const profile = join(tmp, 'profile');
const nmDir = join(tmp, 'nm');
// Off Windows the host registers under the home folder: a throwaway one, never the user's browsers.
const hostEnv = { ...process.env, ADM_DATA_DIR: dataDir, ...(process.platform === 'win32' ? {} : { HOME: join(tmp, 'home'), XDG_CONFIG_HOME: join(tmp, 'home', '.config') }) };
if (process.platform !== 'win32') mkdirSync(join(tmp, 'home'));
// macOS holds back a program a browser starts from Downloads, Documents or the Desktop until the
// user allows it: run a copy from the temporary folder.
const hostExe = process.platform === 'darwin' ? join(tmp, 'adm-native-host') : builtHost;
if (hostExe !== builtHost) copyFileSync(builtHost, hostExe);
const dlDir = join(tmp, 'downloads');
const backups = {};
const parentExisted = {};
let context;
let mock;
let site;

console.log(`Prism e2e\n  extension: ${extDir}\n  host:      ${hostExe}\n  temp:      ${tmp}`);
try {
  mock = await startMockApp(dataDir);
  site = await startSite();

  if (process.platform === 'win32') {
    for (const b of browsers.split(',')) {
      backups[b] = regRead(REG_KEYS[b]);
      parentExisted[b] = regExists(parentOf(REG_KEYS[b]));
    }
  }
  const reg = execFileSync(hostExe, ['register', '--browsers', browsers, '--manifest-dir', nmDir, '--extension-id-chrome', EXPECTED_ID], {
    encoding: 'utf8',
    env: hostEnv,
  });
  const regStatus = JSON.parse(reg);
  assert.ok(regStatus.every((s) => s.registered && s.pointsToThisHost), `registration failed: ${reg}`);
  console.log(`  registered host for: ${regStatus.map((s) => `${s.browser} (${s.location})`).join(', ')}`);

  if (process.platform !== 'win32') {
    // Chromium looks for the user's hosts inside its profile folder.
    const name = 'org.adm.host.json';
    const made = readdirSync(join(tmp, 'home'), { recursive: true }).find((f) => String(f).endsWith(name));
    assert.ok(made, 'the host left no manifest');
    mkdirSync(join(profile, 'NativeMessagingHosts'), { recursive: true });
    copyFileSync(join(tmp, 'home', String(made)), join(profile, 'NativeMessagingHosts', name));
  }

  const t0 = Date.now();
  context = await chromium.launchPersistentContext(profile, {
    ...(chromePath ? { executablePath: chromePath } : { channel: 'chromium' }),
    headless: !headed,
    acceptDownloads: true,
    downloadsPath: dlDir,
    args: [`--disable-extensions-except=${extDir}`, `--load-extension=${extDir}`],
    env: { ...process.env, ADM_DATA_DIR: dataDir, ADM_APP_PATH: join(tmp, 'no-app.exe'), ADM_HOST_DEBUG: '1' },
    viewport: { width: 1280, height: 900 },
  });
  const sw = context.serviceWorkers()[0] ?? (await context.waitForEvent('serviceworker', { timeout: 10000 }));
  const extId = new URL(sw.url()).host;
  console.log(`  browser up in ${Date.now() - t0} ms, extension id ${extId}`);

  await step('extension has the stable ID from the manifest key', async () => {
    assert.equal(extId, EXPECTED_ID);
  });

  await step('service worker says hello to the app through the native host', async () => {
    const { msg } = await mock.waitFor((m) => m.type === 'hello', 10000);
    assert.equal(msg.protocol, 1);
    assert.equal(msg.noLaunch, true);
    assert.ok(msg.id && msg.version && msg.browser && msg.userAgent);
    // Loaded with --load-extension: the browser reports it as unpacked.
    assert.equal(msg.installType, 'development');
    await until(() => sw.evaluate(() => globalThis.__prism.getConnection().state === 'connected'), 5000, 'connected state');
    return `browser=${msg.browser}, installType=${msg.installType}`;
  });

  const page = await context.newPage();
  // Playwright routes downloads through CDP (Browser.setDownloadBehavior=allowAndName), which bypasses
  // the extension downloads hooks. Restore Chrome's normal download pipeline.
  const cdp = await context.newCDPSession(page);
  await cdp.send('Browser.setDownloadBehavior', { behavior: 'default' });
  await page.goto(`${site.origin}/`);
  const tabId = await sw.evaluate(async (origin) => (await chrome.tabs.query({ url: `${origin}/*` }))[0]?.id, site.origin);

  // Warm-up: the port is already open (hello), so measure a realistic click.
  await step('(1) clicking a .zip link hands it to the app and cancels the browser download', async () => {
    const since = Date.now();
    let browserDownload = null;
    page.once('download', (d) => (browserDownload = d));
    await page.evaluate(() => {
      window.__clickAt = 0;
      document.getElementById('zip').addEventListener('mousedown', () => (window.__clickAt = Date.now()), { once: true });
    });
    await page.click('#zip');
    const { msg, receivedAt } = await mock.waitFor((m) => m.type === 'download', 3000, { since });
    const clickAt = await page.evaluate(() => window.__clickAt);
    const latency = receivedAt - clickAt;
    assert.equal(msg.url, `${site.origin}/files/test.zip`);
    assert.equal(msg.referrer, `${site.origin}/`);
    assert.equal(msg.pageUrl, `${site.origin}/`);
    assert.equal(msg.filename, 'test.zip');
    assert.equal(msg.mime, 'application/zip');
    assert.equal(msg.fileSize, 2 * 1024 * 1024);
    assert.equal(msg.method, 'GET');
    assert.equal(msg.source, 'capture');
    assert.equal(msg.incognito, false);
    assert.match(msg.cookies, /(^|; )session=abc123(;|$)/);
    assert.ok(msg.userAgent.includes('Chrome'));
    assert.ok(latency < 1000, `latency ${latency} ms`);
    // The browser download must be cancelled and erased.
    await sleep(1200);
    const items = await sw.evaluate(async (u) => (await chrome.downloads.search({ url: u })).map((d) => ({ state: d.state, error: d.error })), msg.url);
    assert.ok(items.every((d) => d.state === 'interrupted'), `browser download still alive: ${JSON.stringify(items)}`);
    const files = existsSync(dlDir) ? readdirSync(dlDir) : [];
    assert.equal(files.length, 0, `files in download dir: ${files}`);
    const timing = await sw.evaluate(() => globalThis.__prism.lastCapture);
    console.log(`    click → app latency: ${latency} ms (extension decide ${timing.decidedMs?.toFixed(1)} ms, decide → delivered ${timing.deliveredMs?.toFixed(1)} ms); browser items after: ${JSON.stringify(items)}; playwright saw download event: ${!!browserDownload}`);
    return `${latency} ms click→app`;
  });

  await step('(1b) Alt+click (bypass key) lets the browser keep the download', async () => {
    const since = Date.now();
    await page.click('#sel-link', { modifiers: ['Alt'] });
    await sleep(1500);
    assert.ok(!mock.messages.some((m) => m.receivedAt >= since && m.msg.type === 'download'), 'download was captured despite bypass');
    const items = await sw.evaluate(async (o) => (await chrome.downloads.search({ url: `${o}/files/selected.7z` })).map((d) => d.state), site.origin);
    assert.ok(items.length >= 1 && items.every((s) => s !== 'interrupted'), `browser download missing: ${items}`);
    await sw.evaluate(async (o) => {
      for (const d of await chrome.downloads.search({ url: `${o}/files/selected.7z` })) {
        await chrome.downloads.cancel(d.id).catch(() => {});
        await chrome.downloads.erase({ id: d.id });
      }
    }, site.origin);
    return `browser download state: ${items.join(',')}`;
  });

  await step('(1c) a download another site starts gets no SameSite=Strict cookie; one the site starts keeps it', async () => {
    // GHSA-v77r-x9qx-wgpx: Prism must not add the Strict cookies the browser withheld from a cross-site request.
    const u = new URL(site.origin);
    await context.addCookies([{ name: 'strictsess', value: 's1', domain: u.hostname, path: '/', sameSite: 'Strict', httpOnly: true }]);
    const evil = await context.newPage();
    await evil.route('https://evil.example/**', (route) =>
      route.fulfill({ contentType: 'text/html', body: `<a id="x" href="${site.origin}/files/test.zip?from=evil">get</a> <a id="nr" rel="noreferrer" href="${site.origin}/files/test.zip?from=noref">get</a>` }),
    );
    await evil.goto('https://evil.example/');
    let since = Date.now();
    await evil.click('#x');
    const cross = (await mock.waitFor((m) => m.type === 'download' && m.url.includes('from=evil'), 4000, { since })).msg;
    assert.ok(!/(^|; )strictsess=/.test(cross.cookies), `Strict cookie added to a cross-site capture: ${cross.cookies}`);
    assert.match(cross.cookies, /(^|; )session=abc123(;|$)/, 'the Lax session cookie the browser sends must stay');
    await evil.goto('https://evil.example/');
    since = Date.now();
    await evil.click('#nr');
    const noref = (await mock.waitFor((m) => m.type === 'download' && m.url.includes('from=noref'), 4000, { since })).msg;
    assert.ok(!/(^|; )strictsess=/.test(noref.cookies), `Strict cookie added without a referrer: ${noref.cookies}`);
    await evil.close();
    // The site's own link: the browser sends the Strict cookie itself, and Prism keeps it.
    await page.goto(`${site.origin}/`);
    since = Date.now();
    await page.click('#zip');
    const own = (await mock.waitFor((m) => m.type === 'download', 4000, { since })).msg;
    assert.match(own.cookies, /(^|; )strictsess=s1(;|$)/, `same-site capture lost the Strict cookie: ${own.cookies}`);
    await context.clearCookies({ name: 'strictsess' });
    await sleep(1200);
    return `cross-site: ${cross.cookies} · no referrer: ${noref.cookies} · same site: ${own.cookies}`;
  });

  await step('(2) video button appears on hover and sends the sniffed stream', async () => {
    await page.locator('#vid').scrollIntoViewIfNeeded();
    // the <video> request must have been sniffed
    await until(() => sw.evaluate(async (id) => {
      const r = await chrome.storage.session.get(`media:${id}`);
      return (r[`media:${id}`] ?? []).some((m) => m.url.endsWith('/media/clip.mp4'));
    }, tabId), 5000, 'sniffed clip.mp4');
    const box = await page.locator('#vid').boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.move(box.x + box.width / 2 + 10, box.y + box.height / 2 + 5);
    const pill = page.locator('[data-adm-video-button] .pill');
    await pill.waitFor({ state: 'visible', timeout: 3000 });
    const pillBox = await pill.boundingBox();
    assert.ok(pillBox.x + pillBox.width <= box.x + box.width + 1, 'pill should align to the right edge of the video');
    const since = Date.now();
    await pill.click();
    const item = page.locator('[data-adm-video-button] .item').first();
    await item.waitFor({ state: 'visible', timeout: 3000 });
    const label = await item.locator('.l').textContent();
    await page.screenshot({ path: join(shots, 'video-button-menu.png'), clip: { x: box.x - 20, y: Math.max(0, box.y - 70), width: box.width + 40, height: box.height + 90 } });
    await item.click();
    const { msg } = await mock.waitFor((m) => m.type === 'video', 3000, { since });
    assert.equal(msg.pageUrl, `${site.origin}/`);
    assert.equal(msg.streams.length, 1);
    assert.ok(msg.streams[0].url.endsWith('/media/clip.mp4'));
    assert.equal(msg.streams[0].kind, 'direct');
    assert.equal(msg.streams[0].size, 300 * 1024);
    assert.match(msg.cookies, /session=abc123/);
    await page.locator('[data-adm-video-button] .pill.done').waitFor({ timeout: 2000 });
    return `menu item "${label}"`;
  });

  await step('(2s) a page script cannot open the video button or pick a format with synthetic clicks', async () => {
    await page.goto(`${site.origin}/`);
    await page.locator('#vid').scrollIntoViewIfNeeded();
    const box = await page.locator('#vid').boundingBox();
    await page.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
    await page.mouse.move(box.x + box.width / 2 + 10, box.y + box.height / 2 + 5);
    const pill = page.locator('[data-adm-video-button] .pill');
    await pill.waitFor({ state: 'visible', timeout: 3000 });
    let since = Date.now();
    // What a hostile page can do: reach into the open shadow root and click from script.
    const expanded = await page.evaluate(async () => {
      const root = document.querySelector('[data-adm-video-button]').shadowRoot;
      root.querySelector('.pill').click();
      await new Promise((r) => setTimeout(r, 900));
      return root.querySelector('.pill').getAttribute('aria-expanded');
    });
    assert.notEqual(expanded, 'true', 'a synthetic click opened the menu');
    // The user opens the menu; the page then clicks a format from script.
    await pill.click();
    const items = page.locator('[data-adm-video-button] .item');
    await items.first().waitFor({ state: 'visible', timeout: 4000 });
    since = Date.now();
    await page.evaluate(() => {
      for (const b of document.querySelector('[data-adm-video-button]').shadowRoot.querySelectorAll('.item')) b.click();
    });
    await sleep(1000);
    assert.ok(!mock.messages.some((m) => m.receivedAt >= since && (m.msg.type === 'video' || m.msg.type === 'probeVideo')), 'a synthetic click on a format reached the app');
    await page.keyboard.press('Escape');
    await page.mouse.move(5, 5);
    return 'synthetic clicks: menu stayed closed, a format click sent nothing';
  });

  await step('(2a) on a feed the button offers the hovered video, not the bigger autoplaying ad above it', async () => {
    const feed = await context.newPage();
    try {
      await feed.goto(`${site.origin}/feed.html`);
      const feedTab = await sw.evaluate(async (u) => (await chrome.tabs.query({ url: u }))[0]?.id, `${site.origin}/feed.html`);
      // both players' requests are sniffed (the ad is the largest stream in the tab)
      await until(() => sw.evaluate(async (id) => {
        const list = (await chrome.storage.session.get(`media:${id}`))[`media:${id}`] ?? [];
        return list.some((m) => m.url.endsWith('/media/ad.mp4')) && list.some((m) => m.url.endsWith('/media/post-640p.mp4'));
      }, feedTab), 5000, 'sniffed ad.mp4 and post-640p.mp4');
      await feed.locator('#post').scrollIntoViewIfNeeded();
      const box = await feed.locator('#post').boundingBox();
      await feed.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
      await feed.mouse.move(box.x + box.width / 2 + 10, box.y + box.height / 2 + 5);
      const pill = feed.locator('[data-adm-video-button] .pill');
      await pill.waitFor({ state: 'visible', timeout: 3000 });
      await pill.click();
      const items = feed.locator('[data-adm-video-button] .item');
      await items.first().waitFor({ state: 'visible', timeout: 3000 });
      const menu = await feed.locator('[data-adm-video-button] .menu > *').evaluateAll((els) => els.map((e) => `${e.className}: ${e.textContent.trim()}`));
      await feed.screenshot({ path: join(shots, 'video-button-feed.png'), clip: { x: box.x - 20, y: Math.max(0, box.y - 70), width: box.width + 40, height: box.height + 140 } });
      const groups = menu.filter((l) => l.startsWith('group:'));
      assert.equal(groups[0], 'group: This video', `menu: ${menu.join(' | ')}`);
      // This video: its qualities from data-sources, best first; the ad only under "Other streams".
      const own = menu.slice(menu.indexOf('group: This video') + 1, menu.indexOf('group: Other streams on this page'));
      assert.deepEqual(own.map((l) => /\d+p/.exec(l)?.[0]), ['720p', '640p', '360p'], `menu: ${menu.join(' | ')}`);
      assert.ok(menu.slice(menu.indexOf('group: Other streams on this page')).some((l) => l.includes('ad.mp4')), `menu: ${menu.join(' | ')}`);
      const since = Date.now();
      await items.first().click();
      const { msg } = await mock.waitFor((m) => m.type === 'video', 3000, { since });
      assert.equal(msg.pageUrl, `${site.origin}/feed.html`);
      assert.equal(msg.streams.length, 1);
      assert.equal(msg.streams[0].url, `${site.origin}/media/post-720p.mp4`);
      assert.equal(msg.streams[0].headers?.Referer, `${site.origin}/feed.html`);
      return `menu: ${menu.join(' | ')}`;
    } finally {
      await feed.close();
    }
  });

  await step('(2h) an HLS stream lists its qualities, a hung manifest does not hold the menu, the pick reaches the app', async () => {
    const u = new URL(site.origin);
    await context.addCookies([{ name: 'strictsess', value: 's1', domain: u.hostname, path: '/', sameSite: 'Strict', httpOnly: true }]);
    const hp = await context.newPage();
    try {
      // Load the player page, wait until both manifests are sniffed, hover the player, open the menu.
      const openMenu = async (pageUrl, manifest) => {
        await hp.goto(pageUrl);
        await until(() => sw.evaluate(async ([url, a]) => {
          const id = (await chrome.tabs.query({})).find((t) => t.url === url)?.id;
          const list = id === undefined ? [] : ((await chrome.storage.session.get(`media:${id}`))[`media:${id}`] ?? []);
          return list.some((m) => m.url === a) && list.some((m) => m.url.includes('/hls/slow/'));
        }, [pageUrl, manifest]), 5000, `sniffed ${manifest}`);
        const box = await hp.locator('#hv').boundingBox();
        const since = Date.now();
        await hp.mouse.move(box.x + box.width / 2, box.y + box.height / 2);
        await hp.mouse.move(box.x + box.width / 2 + 10, box.y + box.height / 2 + 5);
        const pill = hp.locator('[data-adm-video-button] .pill');
        await pill.waitFor({ state: 'visible', timeout: 3000 });
        const clicked = Date.now();
        await pill.click();
        await hp.locator('[data-adm-video-button] .item').first().waitFor({ state: 'visible', timeout: 8000 });
        const waited = Date.now() - clicked;
        const labels = await hp.locator('[data-adm-video-button] .item .l').allTextContents();
        return { since, waited, labels };
      };

      const master = `${site.origin}/hls/master.m3u8`;
      const own = await openMenu(`${site.origin}/hls.html`, master);
      assert.ok(own.waited < 4500, `the menu waited ${own.waited} ms for a hung manifest`);
      assert.deepEqual(own.labels.slice(0, 3), ['1080p', '720p', '360p'], `menu: ${own.labels.join(' | ')}`);
      assert.equal(own.labels.length, 4, `the hung manifest keeps one entry: ${own.labels.join(' | ')}`);
      const probe = (await mock.waitFor((m) => m.type === 'probeStream' && m.url === master, 3000, { since: own.since })).msg;
      assert.equal(probe.kind, 'hls');
      assert.match(probe.cookies, /(^|; )strictsess=s1(;|$)/, `the site's own manifest lost the Strict cookie: ${probe.cookies}`);
      await hp.screenshot({ path: join(shots, 'video-button-hls.png') });
      const since = Date.now();
      await hp.locator('[data-adm-video-button] .item', { hasText: '720p' }).click();
      const { msg } = await mock.waitFor((m) => m.type === 'video', 3000, { since });
      assert.equal(msg.streams.length, 1);
      assert.equal(msg.streams[0].url, master);
      assert.equal(msg.streams[0].kind, 'hls');
      assert.equal(msg.streams[0].variantIndex, 2, 'MOCK_VARIANTS lists 720p third');
      assert.equal(msg.streams[0].quality, '720p');
      await hp.keyboard.press('Escape');

      // Another site's player loads this site's manifest: reading its qualities sends no Strict cookie.
      const xManifest = `${site.origin}/hls/x/master.m3u8`;
      const other = `http://localhost:${u.port}/hls.html?src=${encodeURIComponent(xManifest)}`;
      const cross = await openMenu(other, xManifest);
      const xProbe = (await mock.waitFor((m) => m.type === 'probeStream' && m.url === xManifest, 3000, { since: cross.since })).msg;
      assert.ok(!/(^|; )strictsess=/.test(xProbe.cookies), `Strict cookie sent for another site's manifest: ${xProbe.cookies}`);
      return `menu in ${own.waited} ms: ${own.labels.join(' | ')} · picked 720p (index 2) · cross-site cookies: "${xProbe.cookies}"`;
    } finally {
      await hp.close();
      await context.clearCookies({ name: 'strictsess' });
    }
  });

  await step('(2b) on a "video site" the button lists app formats (probeVideo) and sends the chosen formatId', async () => {
    // Treat the test origin as a yt-dlp site (local override), then reload so the content script starts fresh.
    await sw.evaluate(async () => {
      const k = 'prism.state';
      const st = (await chrome.storage.local.get(k))[k];
      await chrome.storage.local.set({ [k]: { ...st, settingsSource: 'local', settings: { ...st.settings, videoSites: ['127.0.0.1'] } } });
    });
    await page.reload();
    await page.locator('#vid').scrollIntoViewIfNeeded();
    const box = await page.locator('#vid').boundingBox();
    await page.mouse.move(box.x + 100, box.y + 100);
    await page.mouse.move(box.x + 120, box.y + 110);
    const pill = page.locator('[data-adm-video-button] .pill');
    await pill.waitFor({ state: 'visible', timeout: 3000 });
    const since = Date.now();
    await pill.click();
    const { msg: probe } = await mock.waitFor((m) => m.type === 'probeVideo', 3000, { since });
    assert.equal(probe.pageUrl, `${site.origin}/`);
    const item = page.locator('[data-adm-video-button] .item', { hasText: '1080p' });
    await item.waitFor({ state: 'visible', timeout: 3000 });
    const labels = await page.locator('[data-adm-video-button] .item .l').allTextContents();
    await page.screenshot({ path: join(shots, 'video-button-formats.png'), clip: { x: box.x - 20, y: Math.max(0, box.y - 70), width: box.width + 40, height: box.height + 90 } });
    await item.click();
    const { msg } = await mock.waitFor((m) => m.type === 'video' && m.formatId, 3000, { since });
    assert.equal(msg.formatId, '137+140');
    assert.equal(msg.formatLabel, '1080p · MP4 · 145 MB');
    assert.deepEqual(msg.streams, []);
    assert.equal(msg.title, 'Mock video');
    assert.match(msg.cookies, /session=abc123/);
    // back to app-managed settings
    await sw.evaluate(() => globalThis.__prism.hello(true, true));
    return `menu: ${labels.join(' | ')}`;
  });

  // LinkedIn locks accounts whose session is used elsewhere (ACCOUNT_LOCK_SITES): since 1.4.0 the app
  // reads its pages, but always without the session. When that finds nothing (here), the menu lists
  // the hovered video's own sources and the pick sends that file. Which post a card belongs to is covered by the linkedin* unit tests.
  const pickOnLinkedIn = async (p, since) => {
    const item = p.locator('[data-adm-video-button] .item').first();
    await item.waitFor({ state: 'visible', timeout: 3000 });
    await item.click();
    const { msg } = await mock.waitFor((m) => m.type === 'video', 3000, { since });
    const read = mock.messages.filter((m) => m.receivedAt >= since && ['probeVideo', 'probeStream'].includes(m.msg.type)).map((m) => m.msg);
    assert.ok(read.every((m) => m.type === 'probeVideo' && !m.cookies), `LinkedIn is read without the session: ${JSON.stringify(read)}`);
    assert.ok(!msg.cookies, 'the LinkedIn session is never sent');
    return /\/media\/([\w-]+\.mp4)/.exec(JSON.stringify(msg))?.[1];
  };

  await step('(2c) on a video-site timeline the app reads the hovered post, not the timeline page', async () => {
    await sw.evaluate(async () => {
      const k = 'prism.state';
      const st = (await chrome.storage.local.get(k))[k];
      await chrome.storage.local.set({ [k]: { ...st, settingsSource: 'local', settings: { ...st.settings, videoSites: ['127.0.0.1', 'linkedin.com'] } } });
    });
    await context.addCookies([{ name: 'li_at', value: 'secret', domain: '.linkedin.com', path: '/', secure: true }]);
    const tl = await context.newPage();
    try {
      await tl.goto(`${site.origin}/home`);
      await tl.locator('#t2').scrollIntoViewIfNeeded();
      const box = await tl.locator('#t2').boundingBox();
      await tl.mouse.move(box.x + 100, box.y + 100);
      await tl.mouse.move(box.x + 120, box.y + 110);
      const pill = tl.locator('[data-adm-video-button] .pill');
      await pill.waitFor({ state: 'visible', timeout: 3000 });
      const since = Date.now();
      await pill.click();
      const { msg: probe } = await mock.waitFor((m) => m.type === 'probeVideo', 3000, { since });
      assert.equal(probe.pageUrl, `${site.origin}/bob/status/222`);
      const item = tl.locator('[data-adm-video-button] .item', { hasText: '720p' });
      await item.waitFor({ state: 'visible', timeout: 3000 });
      await item.click();
      const { msg } = await mock.waitFor((m) => m.type === 'video' && m.formatId, 3000, { since });
      assert.equal(msg.pageUrl, `${site.origin}/bob/status/222`);
      assert.equal(msg.formatId, '22');
      // A grid tile that links to its post, and a LinkedIn feed post (data-urn, no own link),
      // served as www.linkedin.com: the post id is looked for on LinkedIn only.
      const probed = [];
      for (const [p, sel] of [[tl, '#t3'], [await context.newPage(), '#post']]) {
        if (sel === '#post') {
          await p.route('https://www.linkedin.com/**', async (route) => {
            const path = new URL(route.request().url()).pathname;
            await route.fulfill({ response: await route.fetch({ url: `${site.origin}${path === '/feed/' ? '/feed.html' : path}` }) });
          });
          await p.goto('https://www.linkedin.com/feed/');
        }
        await p.keyboard.press('Escape');
        await p.mouse.move(2, 2);
        await sleep(1000);
        await p.locator(sel).scrollIntoViewIfNeeded();
        const b = await p.locator(sel).boundingBox();
        await p.mouse.move(b.x + 100, b.y + 100);
        await p.mouse.move(b.x + 120, b.y + 110);
        const pl = p.locator('[data-adm-video-button] .pill');
        await pl.waitFor({ state: 'visible', timeout: 3000 });
        const t = Date.now();
        await pl.click();
        if (sel === '#post') {
          probed.push(await pickOnLinkedIn(p, t));
          await p.close();
          continue;
        }
        const { msg: pr } = await mock.waitFor((m) => m.type === 'probeVideo', 3000, { since: t });
        probed.push(pr.pageUrl.replace(site.origin, ''));
      }
      // The feed post offers its best quality first (its data-sources).
      assert.deepEqual(probed, ['/reel/R1abc', 'post-720p.mp4']);
      // LinkedIn's newer UI, served as www.linkedin.com/search/...: the id comes from the text
      // block in the video's own card, never from a neighbouring card; in a repost the original
      // post (closest to the video); without any text the page itself.
      const li = await context.newPage();
      await li.route('https://www.linkedin.com/**', async (route) => {
        const path = new URL(route.request().url()).pathname;
        await route.fulfill({ response: await route.fetch({ url: `${site.origin}${path.startsWith('/search/') ? '/cards.html' : path}` }) });
      });
      await li.goto('https://www.linkedin.com/search/results/content/?keywords=demo');
      const fromCards = [];
      for (const sel of ['#nv2', '#nv1', '#nv3']) {
        await li.keyboard.press('Escape');
        await li.mouse.move(2, 2);
        await sleep(1000);
        await li.locator(sel).scrollIntoViewIfNeeded();
        const b = await li.locator(sel).boundingBox();
        const t = Date.now();
        await li.mouse.move(b.x + 100, b.y + 100);
        await li.mouse.move(b.x + 120, b.y + 110);
        const pl = li.locator('[data-adm-video-button] .pill');
        await pl.waitFor({ state: 'visible', timeout: 3000 });
        await pl.click();
        fromCards.push(await pickOnLinkedIn(li, t));
      }
      await li.close();
      // Each card's own video, never a neighbour's.
      assert.deepEqual(fromCards, ['post-360p.mp4', 'clip.mp4', 'post-640p.mp4']);
      // While a slow post is being read, "Best quality" is offered at once and sends `best`.
      const slow = await context.newPage();
      await slow.goto(`${site.origin}/home`);
      await slow.locator('#t4').scrollIntoViewIfNeeded();
      const sb = await slow.locator('#t4').boundingBox();
      await slow.mouse.move(sb.x + 100, sb.y + 100);
      await slow.mouse.move(sb.x + 120, sb.y + 110);
      const sp = slow.locator('[data-adm-video-button] .pill');
      await sp.waitFor({ state: 'visible', timeout: 3000 });
      const t0 = Date.now();
      await sp.click();
      const bestItem = slow.locator('[data-adm-video-button] .item[data-id="best"]');
      await bestItem.waitFor({ state: 'visible', timeout: 1000 });
      const shownAfter = Date.now() - t0;
      const loading = await slow.locator('[data-adm-video-button] .loading').count();
      await bestItem.click();
      const { msg: bestMsg } = await mock.waitFor((m) => m.type === 'video' && m.formatId === 'best', 3000, { since: t0 });
      assert.equal(bestMsg.pageUrl, `${site.origin}/carol/status/333`);
      assert.equal(loading, 1, 'still loading the list when Best quality was offered');
      await slow.close();
      return `probed and sent ${msg.pageUrl.replace(site.origin, '')}; tile → ${probed[0]}; LinkedIn post → ${probed[1]}; LinkedIn cards → ${fromCards.join(', ')}; Best quality shown after ${shownAfter} ms (list still loading) → sent formatId "best"`;
    } finally {
      await tl.close();
      await sw.evaluate(() => globalThis.__prism.hello(true, true));
    }
  });

  await step('(2d) context menu "Download with Prism" on a blob: video opens the page menu (or the app)', async () => {
    const bp = await context.newPage();
    try {
      await bp.goto(`${site.origin}/blob.html`);
      const src = await until(() => bp.evaluate(() => document.getElementById('b').currentSrc), 5000, 'blob src');
      assert.match(src, /^blob:/);
      const box = await bp.locator('#b').boundingBox();
      await bp.mouse.move(box.x + 200, box.y + 150);
      await bp.mouse.click(box.x + 200, box.y + 150, { button: 'right' });
      await bp.keyboard.press('Escape'); // the browser's own context menu (headed runs)
      const click = (id) =>
        sw.evaluate(async ([origin, srcUrl, tabId]) => {
          const tab = (await chrome.tabs.query({ url: `${origin}/blob.html` }))[0];
          await globalThis.__prism.handleMenuClick({ menuItemId: 'prism-link', mediaType: 'video', srcUrl, frameId: 0, pageUrl: tab.url, editable: false }, tab);
          return tab.id;
        }, [site.origin, src, id]);
      await click();
      const items = bp.locator('[data-adm-video-button] .item');
      await items.first().waitFor({ state: 'visible', timeout: 3000 });
      const labels = await items.locator('.d').allTextContents();
      assert.ok(labels.includes('clip.mp4'), `menu: ${labels.join(' | ')}`);
      await bp.keyboard.press('Escape');
      // Without the in-page button the app gets the page to read.
      await sw.evaluate(async () => {
        const k = 'prism.state';
        const st = (await chrome.storage.local.get(k))[k];
        await chrome.storage.local.set({ [k]: { ...st, settingsSource: 'local', settings: { ...st.settings, showVideoButton: false } } });
      });
      await sleep(300);
      await bp.mouse.click(box.x + 200, box.y + 150, { button: 'right' });
      await bp.keyboard.press('Escape');
      const since = Date.now();
      await click();
      const { msg } = await mock.waitFor((m) => m.type === 'video', 3000, { since });
      assert.equal(msg.pageUrl, `${site.origin}/blob.html`);
      assert.deepEqual(msg.streams, []);
      return `in-page menu: ${labels.join(' | ')}; without the button → app video window for ${msg.pageUrl.replace(site.origin, '')}`;
    } finally {
      await bp.close();
      await sw.evaluate(() => globalThis.__prism.hello(true, true));
    }
  });

  await step('(3) batch collection ("all links" / "selection") via direct trigger', async () => {
    let since = Date.now();
    const count = await sw.evaluate((id) => globalThis.__prism.collectAndSend(id, 'links'), tabId);
    let { msg } = await mock.waitFor((m) => m.type === 'batch', 3000, { since });
    assert.equal(msg.kind, 'links');
    assert.equal(msg.pageUrl, `${site.origin}/`);
    assert.equal(msg.items.length, count);
    const zip = msg.items.find((i) => i.url === `${site.origin}/files/test.zip`);
    assert.ok(zip, 'zip link in batch');
    assert.equal(zip.referrer, `${site.origin}/`);
    assert.equal(zip.filename, 'test.zip');
    assert.match(zip.cookies, /session=abc123/);
    assert.ok(msg.items.some((i) => i.url === 'https://example.org/ext.rar'));
    const links = msg.items.length;
    // images
    since = Date.now();
    await sw.evaluate((id) => globalThis.__prism.collectAndSend(id, 'images'), tabId);
    ({ msg } = await mock.waitFor((m) => m.type === 'batch' && m.kind === 'images', 3000, { since }));
    assert.deepEqual(msg.items.map((i) => i.url).sort(), [`${site.origin}/img/a.png`, `${site.origin}/img/b.png`]);
    // selection links
    await page.evaluate(() => {
      const r = document.createRange();
      r.selectNodeContents(document.getElementById('sel'));
      getSelection().removeAllRanges();
      getSelection().addRange(r);
    });
    since = Date.now();
    await sw.evaluate((id) => globalThis.__prism.collectAndSend(id, 'selection', 0), tabId);
    ({ msg } = await mock.waitFor((m) => m.type === 'batch' && m.kind === 'selection', 3000, { since }));
    const urls = msg.items.map((i) => i.url).sort();
    assert.deepEqual(urls, [`${site.origin}/files/plain-text.iso`, `${site.origin}/files/selected.7z`]);
    return `${links} links, 2 images, 2 selection links`;
  });

  await step('(4) popup shows the connected state and the page media', async () => {
    const popup = await context.newPage();
    await popup.goto(`chrome-extension://${extId}/popup.html?tabId=${tabId}`);
    await popup.locator('#conn[data-state="connected"]').waitFor({ timeout: 4000 });
    const chipText = await popup.locator('#conn').textContent();
    assert.match(chipText, /Connected/);
    await popup.locator('.media .name', { hasText: 'clip.mp4' }).waitFor({ timeout: 2000 });
    // popup "All videos" button → batch
    const since = Date.now();
    await popup.click('[data-act="collect"][data-mode="videos"]');
    const { msg } = await mock.waitFor((m) => m.type === 'batch' && m.kind === 'videos', 3000, { since });
    assert.ok(msg.items.some((i) => i.url.endsWith('/media/clip.mp4')));
    await popupShot(popup, join(shots, 'popup-connected.png'));
    await popup.emulateMedia({ colorScheme: 'dark' });
    await popupShot(popup, join(shots, 'popup-connected-dark.png'));
    await popup.emulateMedia({ colorScheme: 'light' });
    await popup.close();
    return chipText.trim();
  });

  await step('(4a) "Freeze the page" sends the tab as it stands, with its pictures', async () => {
    const page = await context.newPage();
    const popup = await context.newPage();
    try {
      await page.goto(process.env.ADM_E2E_FREEZE ?? `${site.origin}/`, { waitUntil: 'load' });
      // Something only this tab knows: it isn't at the address.
      await page.evaluate(() => document.body.append(Object.assign(document.createElement('p'), { textContent: 'only in this tab' })));
      const url = page.url();
      // The first page of this run stands at the same address: this tab is the newer one.
      const id = await sw.evaluate(async (u) => (await chrome.tabs.query({})).filter((t) => t.url === u).map((t) => t.id).sort((a, b) => b - a)[0], url);
      await popup.goto(`chrome-extension://${extId}/popup.html?tabId=${id}`);
      const since = Date.now();
      await popup.click('[data-act="freeze"]');
      const { msg } = await mock.waitFor((m) => m.type === 'freeze', 15000, { since });
      assert.equal(msg.pageUrl, url);
      const mhtml = Buffer.from(msg.mhtml, 'base64').toString('utf8');
      assert.match(mhtml, /multipart\/related/);
      assert.match(mhtml.replace(/=\r?\n/g, ''), /only in this tab/);
      writeFileSync(join(shots, 'frozen.mhtml'), Buffer.from(msg.mhtml, 'base64'));
      writeFileSync(join(shots, 'frozen.url'), url);
      await popupShot(popup, join(shots, 'popup-freeze.png'));
      return `${Math.round(mhtml.length / 1024)} KB`;
    } finally {
      await popup.close();
      await page.close();
    }
  });

  await step('(4b) popup: one row per stream with its qualities, follows a single-page app, Clear', async () => {
    const spa = await context.newPage();
    const popup = await context.newPage();
    try {
      await spa.goto(`${site.origin}/spa.html`);
      const spaTab = await sw.evaluate(async (origin) => (await chrome.tabs.query({ url: `${origin}/spa*` }))[0]?.id, site.origin);
      const sniffed = () => sw.evaluate(async (id) => (await globalThis.__prism.getTabMedia(id)).map((m) => m.url), spaTab);
      await until(async () => (await sniffed()).length >= 3, 5000, 'three sniffed videos');
      await popup.goto(`chrome-extension://${extId}/popup.html?tabId=${spaTab}`);
      await popup.locator('.media').first().waitFor({ timeout: 4000 });
      assert.equal(await popup.locator('.media').count(), 2, 'the two qualities share a tile');
      assert.equal(await popup.locator('#media-count').textContent(), '2');
      const picker = popup.locator('.media select.variant');
      assert.deepEqual((await picker.locator('option').allTextContents()).map((s) => s.split(' · ')[0]), ['720p', '360p']);
      await picker.selectOption({ index: 1 });
      const row = popup.locator('.media', { has: popup.locator('select.variant') });
      assert.match(await row.locator('.name').textContent(), /post-360p/);
      let since = Date.now();
      await row.locator('[data-act="media"]').click();
      const { msg } = await mock.waitFor((m) => JSON.stringify(m).includes('post-360p.mp4'), 3000, { since });
      // After the "Sent to Prism" note has gone.
      await popup.locator('.toast.show').waitFor({ state: 'detached', timeout: 4000 }).catch(() => {});
      await until(async () => !(await popup.locator('.toast.show').count()), 4000, 'the toast to go');
      await popupShot(popup, join(shots, 'popup-streams.png'));
      await popup.emulateMedia({ colorScheme: 'dark' });
      await popupShot(popup, join(shots, 'popup-streams-dark.png'));
      await popup.emulateMedia({ colorScheme: 'light' });
      // A #fragment isn't another view; pushState to another address is: the open popup empties itself.
      await spa.evaluate(() => (location.hash = 'comments'));
      await sleep(400);
      assert.equal((await sniffed()).length >= 3, true, 'a #fragment change keeps the list');
      await spa.evaluate(() => history.pushState({}, '', '/spa/other'));
      await popup.locator('.empty').waitFor({ timeout: 3000 });
      await spa.evaluate(() => window.play('/media/ad.mp4?spa=2'));
      await popup.locator('.media .name', { hasText: 'ad.mp4' }).waitFor({ timeout: 4000 });
      // Clear empties the list and the toolbar badge.
      await popup.click('[data-act="clear"]');
      await popup.locator('.empty').waitFor({ timeout: 2000 });
      assert.equal((await sniffed()).length, 0);
      const badge = await sw.evaluate((id) => chrome.action.getBadgeText({ tabId: id }), spaTab);
      assert.equal(badge, '');
      return `2 rows (720p/360p picker), sent ${msg.type} for post-360p, followed pushState, Clear`;
    } finally {
      await popup.close();
      await spa.close();
    }
  });

  // ---- the drop, the popup's grid, the lasso and the right file ("Damla") ----------------

  const drop = (p) => p.locator('[data-adm-video-button] .wrap.show');
  // A hand never stops at once: the last of the moves comes after the page has scrolled.
  const point = async (p, video) => {
    await p.locator(video).hover();
    await sleep(120);
    await p.locator(video).hover({ position: { x: 120, y: 130 } });
  };
  const petals = async (p, video) => {
    await point(p, video);
    await drop(p).waitFor();
    await drop(p).locator('.pill').hover();
    await drop(p).locator('.petal').first().waitFor();
    return drop(p).locator('.petal').allTextContents();
  };
  const setSites = (videoSites) => sw.evaluate(async (sites) => {
    const key = 'prism.state';
    const state = (await chrome.storage.local.get(key))[key];
    await chrome.storage.local.set({ [key]: { ...state, settings: { ...state.settings, videoSites: sites } } });
  }, videoSites);

  await step('(6) the drop: petals, a part of the video, fills with the download, opens its folder', async () => {
    const p = await context.newPage();
    try {
      await p.goto(`${site.origin}/gallery.html`);
      // Elsewhere: only what the tab itself played; nothing asks the app to read the page.
      const since = Date.now();
      let names = await petals(p, '#v');
      assert.deepEqual(names, ['Best quality · MP4 · 300 KB', 'All qualities'], names.join(' | '));
      await p.screenshot({ path: join(shots, 'drop-petals-plain.png') });
      await sleep(300);
      assert.ok(!mock.messages.some((m) => m.receivedAt >= since && /^probe/.test(m.msg.type)), 'pointing at a video probed it');
      await setSites(['127.0.0.1']);
      await p.goto(`${site.origin}/home`);
      await p.locator('#t5').evaluate((v) => new Promise((done) => {
        v.addEventListener('seeked', done, { once: true });
        const go = () => (v.currentTime = 40);
        if (v.readyState) go(); else v.addEventListener('loadedmetadata', go, { once: true });
      }));
      names = await petals(p, '#t5');
      assert.deepEqual(names, ['Best quality', 'Audio only', 'With subtitles', 'Take a part', 'All qualities'], names.join(' | '));
      await sleep(250);
      await p.screenshot({ path: join(shots, 'drop-petals.png') });
      const post = `${site.origin}/dave/status/444`;
      const sent = async (label) => {
        const at = Date.now();
        await petals(p, '#t5');
        await drop(p).locator('.petal', { hasText: label }).click();
        const { msg } = await mock.waitFor((m) => m.type === 'video', 3000, { since: at });
        assert.equal(msg.pageUrl, post);
        await until(async () => !(await drop(p).locator('.pill.done').count()), 5000, 'the drop to be itself again');
        return msg;
      };
      assert.equal((await sent('Audio only')).formatId, 'audio');
      const subs = await sent('With subtitles');
      assert.deepEqual([subs.formatId, subs.subtitles, subs.lang], ['best', true, 'en']);
      await petals(p, '#t5');
      await drop(p).locator('.petal', { hasText: 'Take a part' }).click();
      const at = Date.now();
      assert.equal(await drop(p).locator('.get').textContent(), 'Get this part · 0:30');
      await drop(p).locator('[data-end="end"]').fill('60.5');
      await sleep(250);
      await p.screenshot({ path: join(shots, 'drop-part.png') });
      const label = await drop(p).locator('.get').textContent();
      await drop(p).locator('.get').click();
      const { msg: part } = await mock.waitFor((m) => m.type === 'video' && m.part, 3000, { since: at });
      assert.deepEqual(part.part, { start: 40, end: 60.5 });
      // The app has it now: the drop fills, and waits for the pointer's way back.
      mock.list.push({ url: post, id: 'd1', fileName: 'Dave.mp4', status: 'downloading', percent: 37.6, downloaded: 38e6, size: 1e8, speed: 12.4e6, etaSeconds: 5, exists: false });
      await p.mouse.move(790, 10);
      await until(async () => !(await drop(p).count()), 5000, 'the drop to leave');
      await point(p, '#t5');
      await drop(p).locator('.num', { hasText: '37%' }).waitFor({ timeout: 4000 });
      await sleep(800);
      await p.screenshot({ path: join(shots, 'drop-filling.png') });
      mock.list[0].percent = 82;
      await point(p, '#t5');
      await drop(p).locator('.num', { hasText: '82%' }).waitFor({ timeout: 4000 });
      Object.assign(mock.list[0], { status: 'completed', percent: 100, exists: true, speed: null });
      await petals(p, '#t5');
      await drop(p).locator('.petal', { hasText: 'Show in folder' }).click({ timeout: 4000 });
      const { msg: reveal } = await mock.waitFor((m) => m.type === 'downloadAction', 3000);
      assert.deepEqual([reveal.downloadId, reveal.action], ['d1', 'reveal']);
      return `part "${label}" → ${JSON.stringify(part.part)}`;
    } finally {
      mock.list.length = 0;
      await setSites([]);
      await p.close();
    }
  });

  await step('(7) popup grid: pictures at their largest, picks with a total, tonight, ZIP, live list, site switch', async () => {
    const p = await context.newPage();
    const popup = await context.newPage();
    try {
      await p.goto(`${site.origin}/gallery.html`);
      const id = await sw.evaluate(async (origin) => (await chrome.tabs.query({ url: `${origin}/gallery*` }))[0]?.id, site.origin);
      mock.list.push(
        { url: 'x', id: 'r1', fileName: 'Belgesel - Derin Deniz.mp4', status: 'downloading', percent: 64, downloaded: 64e6, size: 1e8, speed: 12.4e6, etaSeconds: 83, exists: false },
        { url: 'y', id: 'r2', fileName: 'ubuntu-26.04.iso', status: 'paused', percent: 21, downloaded: 1.1e9, size: 5e9, speed: null, etaSeconds: null, exists: false },
      );
      await popup.goto(`chrome-extension://${extId}/popup.html?tabId=${id}`);
      await popup.locator('.thing.k-image').first().waitFor({ timeout: 4000 });
      assert.equal(await popup.locator('#found').textContent(), '6 things on this page');
      assert.equal(await popup.locator('.thing.k-image').count(), 5, 'the small icon is not listed');
      await popupShot(popup, join(shots, 'popup-grid.png'));
      await popup.locator('[data-f="image"]').click();
      assert.equal(await popup.locator('.thing').count(), 5);
      await popup.locator('.thing.k-image .face').nth(0).click();
      await popup.locator('.thing.k-image .face').nth(1).click();
      await popup.locator('.big', { hasText: 'Download these 2 · 3.8 MB' }).waitFor({ timeout: 3000 });
      await popup.locator('#zip').check();
      await popup.locator('#running .run').nth(1).waitFor();
      await popup.locator('.thing.k-image .face').nth(1).focus();
      await popupShot(popup, join(shots, 'popup-picked.png'));
      await popup.emulateMedia({ colorScheme: 'dark' });
      await popupShot(popup, join(shots, 'popup-picked-dark.png'));
      await popup.emulateMedia({ colorScheme: 'light' });
      let since = Date.now();
      await popup.locator('.big').click();
      const { msg } = await mock.waitFor((m) => m.type === 'batch', 3000, { since });
      assert.deepEqual(msg.items.map((i) => i.url), [`${site.origin}/pic/0-2400x1500.png`, `${site.origin}/pic/1-1600x1000.svg`]);
      assert.deepEqual([msg.start, msg.zip, msg.kind], ['now', true, 'images']);
      // Everything on the page, tonight: the video with its headers, the pictures as a batch.
      await popup.locator('[data-f="all"]').click();
      await popup.locator('[data-act="pickall"]').click();
      since = Date.now();
      await popup.locator('[data-act="night"]').click();
      const { msg: night } = await mock.waitFor((m) => m.type === 'batch', 3000, { since });
      const { msg: video } = await mock.waitFor((m) => m.type === 'video', 3000, { since });
      assert.deepEqual([night.start, night.items.length, video.start], ['night', 5, 'night']);
      // The live list: a pause and a resume.
      since = Date.now();
      await popup.locator('[data-dl="r1"] [data-act="control"]').click();
      const { msg: pause } = await mock.waitFor((m) => m.type === 'downloadAction', 3000, { since });
      assert.deepEqual([pause.downloadId, pause.action], ['r1', 'pause']);
      // Off for this site: no drop, nothing listed; the app's settings untouched.
      await popup.locator('.switch', { has: popup.locator('#site') }).click();
      await popup.locator('#found', { hasText: 'Off on this site' }).waitFor({ timeout: 3000 });
      await p.locator('#v').hover();
      await sleep(400);
      assert.equal(await drop(p).count(), 0);
      const st = await sw.evaluate(async () => (await chrome.storage.local.get('prism.state'))['prism.state']);
      assert.deepEqual([st.offSites, st.settings.excludedSites, st.settingsSource === 'local'], [['127.0.0.1'], ['never-capture.test'], false]);
      await popup.locator('.switch', { has: popup.locator('#site') }).click();
      await popup.locator('.thing').first().waitFor({ timeout: 3000 });
      return '2 pictures → ZIP batch, 5 + 1 tonight, pause, site off and on';
    } finally {
      mock.list.length = 0;
      await popup.close();
      await p.close();
    }
  });

  await step('(8) lasso: draws around pictures, takes their largest versions, Escape leaves', async () => {
    const p = await context.newPage();
    try {
      await p.setViewportSize({ width: 1000, height: 780 });
      await p.goto(`${site.origin}/gallery.html`);
      const start = () => sw.evaluate(async (origin) => {
        const [tab] = await chrome.tabs.query({ url: `${origin}/gallery*` });
        await chrome.scripting.executeScript({ target: { tabId: tab.id }, files: ['lasso.js'] });
      }, site.origin);
      await start();
      const card = p.locator('[data-adm-lasso] .card');
      await card.waitFor();
      const a = await p.locator('#p0').boundingBox();
      const b = await p.locator('#p1').boundingBox();
      await p.mouse.move(a.x + 30, a.y + 20);
      await p.mouse.down();
      for (const [x, y] of [[b.x + 200, b.y + 15], [b.x + 215, b.y + 130], [a.x + 120, a.y + 142], [a.x + 25, a.y + 120]]) await p.mouse.move(x, y, { steps: 12 });
      await p.screenshot({ path: join(shots, 'lasso-drawing.png') });
      await p.mouse.up();
      await card.locator('b', { hasText: '2 pictures picked' }).waitFor({ timeout: 2000 });
      await card.getByText('Their largest versions · 3.8 MB').waitFor({ timeout: 3000 });
      // A click adds one, another takes it back.
      const c = await p.locator('#p2').boundingBox();
      await p.mouse.click(c.x + 40, c.y + 40);
      await card.locator('b', { hasText: '3 pictures picked' }).waitFor({ timeout: 2000 });
      await p.screenshot({ path: join(shots, 'lasso-picked.png') });
      await p.mouse.click(c.x + 40, c.y + 40);
      await card.locator('b', { hasText: '2 pictures picked' }).waitFor({ timeout: 2000 });
      // The page's own scripts can't press the button.
      let since = Date.now();
      await p.evaluate(() => document.querySelector('[data-adm-lasso]').shadowRoot.querySelector('[data-act="get"]').click());
      await sleep(300);
      assert.ok(!mock.messages.some((m) => m.receivedAt >= since && m.msg.type === 'batch'), 'a scripted click was taken');
      since = Date.now();
      await card.getByRole('button', { name: 'Download' }).click();
      const { msg } = await mock.waitFor((m) => m.type === 'batch', 3000, { since });
      assert.deepEqual(msg.items.map((i) => i.url), [`${site.origin}/pic/0-2400x1500.png`, `${site.origin}/pic/1-1600x1000.svg`]);
      assert.equal(msg.start, 'now');
      await card.waitFor({ state: 'detached', timeout: 4000 });
      await start();
      await card.waitFor();
      await p.keyboard.press('Escape');
      await card.waitFor({ state: 'detached' });
      return '2 pictures by line, one more by click and back, sent at full size';
    } finally {
      await p.close();
    }
  });

  await step('(9) the right file: found on a release page filled in later, others on request', async () => {
    const p = await context.newPage();
    try {
      await p.goto(`${site.origin}/release.html`);
      const card = p.locator('[data-adm-file] .card');
      await card.waitFor({ timeout: 6000 });
      const name = await card.locator('.name').textContent();
      const own = { darwin: /\.dmg$/, win32: /setup\.exe$/, linux: /\.(?:AppImage|deb)$/ }[process.platform];
      assert.match(name, own);
      await p.screenshot({ path: join(shots, 'right-file.png') });
      await card.getByRole('button', { name: 'Choose another' }).click();
      assert.equal(await card.locator('.other').count(), 6);
      await p.screenshot({ path: join(shots, 'right-file-others.png') });
      const since = Date.now();
      await card.getByRole('button', { name: 'Download', exact: true }).click();
      const { msg } = await mock.waitFor((m) => m.type === 'download', 3000, { since });
      assert.ok(msg.url.endsWith(`/releases/download/v2.1/${name}`), msg.url);
      await card.waitFor({ state: 'detached', timeout: 4000 });
      // Switched off in Options: it stays away.
      await sw.evaluate(() => chrome.storage.local.set({ 'prism.fileHelper': false }));
      await p.reload();
      await sleep(2500);
      assert.equal(await card.count(), 0);
      return name;
    } finally {
      await sw.evaluate(() => chrome.storage.local.remove('prism.fileHelper'));
      await p.close();
    }
  });

  await step('(11) this site as a source: looked at, corrected by a click, added; the page can’t press it', async () => {
    const p = await context.newPage();
    const dialogs = [];
    p.on('dialog', (d) => (dialogs.push(d.message()), d.dismiss()));
    let shown;
    try {
      await p.goto(`${site.origin}/release.html`);
      const tabId = await sw.evaluate(async (u) => (await chrome.tabs.query({ url: `${u}/release*` }))[0].id, site.origin);
      const popup = await context.newPage();
      await popup.setViewportSize({ width: 400, height: 600 });
      await popup.goto(`chrome-extension://${extId}/popup.html?tabId=${tabId}`);
      const button = popup.locator('[data-act="source"]');
      await button.waitFor();
      await popupShot(popup, join(shots, 'popup-source.png'));
      let since = Date.now();
      await button.click();
      const { msg: look } = await mock.waitFor((m) => m.type === 'sourceLook', 5000, { since });
      assert.equal(look.pageUrl, `${site.origin}/release.html`);
      await p.bringToFront();
      let c = await sourceCard(p, (x) => x.acts.show);
      // What the site wrote is shown as text.
      assert.ok(c.text.includes('<img src=x onerror=alert(1)>'), c.text);
      assert.ok(c.text.includes('127.0.0.1') || c.text.includes('localhost'), 'the site the words go to is named');
      await p.screenshot({ path: join(shots, 'source-found.png') });
      assert.equal(await p.evaluate(() => document.querySelector('[data-adm-source]').shadowRoot), null);
      // "Wrong, let me show you": the page of results, in a tab of its own.
      const opened = context.waitForEvent('page');
      await c.click('show');
      shown = await opened;
      await shown.waitForLoadState();
      assert.ok(shown.url().endsWith('/gallery.html?s=word'), shown.url());
      await shown.evaluate(() => {
        const a = document.createElement('a');
        a.href = '/w/7#top';
        a.id = 'title';
        a.textContent = 'A result';
        a.style.cssText = 'position:absolute;left:40px;top:300px;font-size:30px;background:#fff';
        document.body.append(a);
      });
      c = await sourceCard(shown, (x) => x.acts.notSearch);
      since = Date.now();
      const box = await shown.locator('#title').boundingBox();
      await shown.mouse.move(box.x + 20, box.y + 10);
      await shown.screenshot({ path: join(shots, 'source-teach.png') });
      await shown.mouse.click(box.x + 20, box.y + 10);
      const { msg: teach } = await mock.waitFor((m) => m.type === 'sourceTeach', 5000, { since });
      assert.equal(teach.link, `${site.origin}/w/7`);
      assert.ok(shown.url().endsWith('?s=word'), 'the click went to the site');
      c = await sourceCard(shown, (x) => x.text.includes('The clicked one'));
      since = Date.now();
      await c.click('add');
      const { msg: add } = await mock.waitFor((m) => m.type === 'sourceAdd', 5000, { since });
      assert.deepEqual([add.draft, add.recipe], ['draft-sourceTeach', undefined]);
      await sourceCard(shown, (x) => x.text.includes('Added'));
      await shown.keyboard.press('Escape');
      assert.equal(await shown.locator('[data-adm-source]').count(), 0);
      assert.deepEqual(dialogs, []);
      await popup.close().catch(() => {});
      return 'found, shown, taught by a click, added by its draft';
    } finally {
      await shown?.close();
      await p.close();
    }
  });

  await step('(10) options: every text and value is there', async () => {
    const o = await context.newPage();
    const errors = [];
    o.on('pageerror', (e) => errors.push(e.message));
    try {
      await o.setViewportSize({ width: 760, height: 900 });
      await o.goto(`chrome-extension://${extId}/options.html`);
      await until(() => o.locator('#captureEnabled').isChecked(), 3000, 'the settings');
      assert.equal(await o.locator('#sync').textContent(), 'Sync from ADM');
      assert.equal(await o.locator('#fileHelper').isChecked(), true);
      assert.ok((await o.locator('#extensions').inputValue()).length > 10);
      assert.deepEqual(errors, []);
      await o.screenshot({ path: join(shots, 'options.png'), fullPage: true });
    } finally {
      await o.close();
    }
  });

  await step('(5) app down → capture fails open (browser keeps the download) and popup shows the fix hint', async () => {
    await mock.close();
    // (1c) already captured test.zip: forget that result so the wait below sees this click's.
    await sw.evaluate(() => {
      globalThis.__prism.lastCapture.url = undefined;
      globalThis.__prism.lastCapture.result = undefined;
    });
    const since = Date.now();
    await page.click('#zip');
    const zipUrl = `${site.origin}/files/test.zip`;
    // The host tries to launch the (missing) app, gives up, and the extension releases the download.
    const lc = await until(
      () => sw.evaluate((u) => {
        const c = globalThis.__prism.lastCapture;
        return c.url === u && c.result && c.result !== 'pending' ? { ...c } : null;
      }, zipUrl),
      8000,
      'fail-open decision',
    );
    assert.match(lc.result, /fail-open: app_unreachable/);
    await sleep(800);
    const items = await sw.evaluate(async (u) => (await chrome.downloads.search({ url: u })).map((x) => x.state), zipUrl);
    assert.ok(items.length === 1 && items[0] !== 'interrupted', `browser should keep downloading: ${items}`);
    const badge = await sw.evaluate(() => chrome.action.getBadgeText({}));
    assert.equal(badge, '!');
    const popup = await context.newPage();
    await popup.goto(`chrome-extension://${extId}/popup.html?tabId=${tabId}`);
    await popup.locator('#conn[data-state="app_down"]').waitFor({ timeout: 4000 });
    await popup.locator('#fix').waitFor();
    await popupShot(popup, join(shots, 'popup-disconnected.png'));
    await popup.close();
    return `${lc.result} after ${Math.round(lc.deliveredMs)} ms; browser download ${items.join(',')}; badge "${badge}"`;
  });

} finally {
  await context?.close().catch(() => {});
  await mock?.close().catch(() => {});
  await site?.close().catch(() => {});
  try {
    execFileSync(hostExe, ['unregister', '--browsers', browsers, '--manifest-dir', nmDir], { stdio: 'ignore', env: hostEnv });
  } catch {
    /* ignore */
  }
  for (const [b, v] of Object.entries(backups)) regRestore(REG_KEYS[b], v);
  // Remove the NativeMessagingHosts key we created if it is empty again.
  for (const [b, existed] of Object.entries(parentExisted)) {
    const parent = parentOf(REG_KEYS[b]);
    if (!existed && regExists(parent)) {
      const out = execFileSync('reg', ['query', parent], { encoding: 'utf8' });
      if (!out.toLowerCase().includes(`${parent.toLowerCase().replace('hkcu', 'hkey_current_user')}\\`)) regRestore(parent, null);
    }
  }
  const log = join(dataDir, 'logs', 'native-host.log');
  if (existsSync(log)) {
    const lines = readFileSync(log, 'utf8').trim().split('\n');
    console.log(`  host log (${lines.length} lines, last 5):\n    ${lines.slice(-5).join('\n    ')}`);
  }
  rmSync(tmp, { recursive: true, force: true, maxRetries: 5, retryDelay: 200 });
}

const failed = results.filter((r) => !r.ok);
console.log(`\n${results.length - failed.length}/${results.length} e2e checks passed (${headed ? 'headed' : 'headless'} Chromium).`);
process.exit(failed.length ? 1 : 0);
