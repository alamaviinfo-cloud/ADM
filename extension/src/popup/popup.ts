import { initLanguage, onLanguageChange, percent, setDocumentLanguage, t } from '../shared/i18n';
import { api, sendInternal } from '../shared/api';
import { icons, admMark } from '../shared/icons';
import { dropSvg, num, setLevel } from '../shared/drop';
import { humanSize, variantLabel } from '../shared/media';
import type { ActionResult, ConnectionInfo, PageContent, PopupState, RunningResult, SourceHas } from '../shared/messages';
import type { BatchKind, DownloadAction, DownloadBrief, StartWhen } from '../shared/protocol';
import { isExcluded } from '../shared/rules';
import { activeSettings } from '../shared/settings';
import { clock } from '../shared/time';
import { type Found, fetchPage, keepFound, keptFound, linksToRead, readOn } from './deeper';
import { type Thing, type ThingKind, thingsOf, totalOf } from './things';
import { DEEPER_MAX, type Work, formatLabel, offers } from '../shared/page-files';

setDocumentLanguage();

const app = document.getElementById('app')!;
let tabId = -1;
let state: PopupState | null = null;
let busy = false;
/** The rendition picked in each stream's row (by family key); the best one otherwise. */
const chosen = new Map<string, string>();
/** Pictures, posters and lengths read from the page itself. */
let content: PageContent = { images: [], videos: [] };
let tabTitle = '';
let things: Thing[] = [];
let filter: 'all' | ThingKind = 'all';
/** The user chose what to see; until then a page with books shows them. */
let filtered = false;
/** Files of one type only (`DOCX`); '': all. */
let ext = '';
/** The books and files the page links to, and the books found behind its links. */
let onPage: Work[] = [];
let found: Found | undefined;
let looking: AbortController | null = null;
const picked = new Set<string>();
/** Sizes the pictures' servers told, by address (0: asked, not told). */
const sizes: Record<string, number> = {};
let asZip = false;
let runs: RunningResult | null = null;
/** The source of Discover that searches this site; `undefined`: not told (yet). */
let source: SourceHas['source'] | undefined;

function esc(s: string): string {
  return s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);
}

function toast(text: string, bad = false): void {
  let t = document.querySelector<HTMLDivElement>('.toast');
  if (!t) {
    t = document.createElement('div');
    t.className = 'toast glass';
    t.setAttribute('role', 'status');
    document.body.append(t);
  }
  t.textContent = text;
  t.classList.toggle('bad', bad);
  t.classList.add('show');
  clearTimeout(Number(t.dataset.timer));
  t.dataset.timer = String(setTimeout(() => t!.classList.remove('show'), 2200));
}

function chip(c: ConnectionInfo): string {
  if (c.state === 'connected') return `<span class="chip ok" id="conn" data-state="connected"><span class="dot"></span>${t('connected')}${c.appVersion ? ` · v${esc(c.appVersion)}` : ''}</span>`;
  if (c.state === 'unknown') return `<span class="chip unknown" id="conn" data-state="unknown"><span class="dot"></span>${t('checking')}</span>`;
  return `<span class="chip bad" id="conn" data-state="${c.state}"><span class="dot"></span>${t('notConnected')}</span>`;
}

function alertCard(c: ConnectionInfo): string {
  if (c.state === 'connected' || c.state === 'unknown') return '';
  const missing = c.state === 'host_missing';
  const title = missing ? t('integrationMissing') : t('prismUnreachable');
  const hint = missing
    ? t('repairHint')
    : t('startOrRepairHint');
  return `<section class="alert glass" id="fix">
    <span class="ic">${icons.alert(18)}</span><b>${title}</b>
    <p>${hint}${c.error ? `<br><span class="small">${esc(t('details', c.error))}</span>` : ''}</p>
    <div class="actions">
      ${missing ? '' : `<button class="btn primary" data-act="launch">${icons.external(14)}${t('startPrism')}</button>`}
      <button class="btn" data-act="retry">${icons.refresh(14)}${t('retry')}</button>
    </div>
  </section>`;
}

// ---- the page's things ------------------------------------------------------------------

const live = (): boolean => !!state?.state.features?.includes('picked');

function hostOf(url: string | undefined): string {
  try {
    const u = new URL(url ?? '');
    return /^https?:$/.test(u.protocol) ? u.hostname.replace(/^www\./, '') : '';
  } catch {
    return '';
  }
}

const siteOff = (): boolean => !!state && isExcluded([state.tabUrl], activeSettings(state.state).excludedSites);

function refreshThings(): void {
  if (!state) return;
  things = siteOff()
    ? []
    : thingsOf({ media: state.media, content, tabUrl: state.tabUrl, tabTitle, videoSites: state.state.settings.videoSites, chosen, works: allWorks() });
  for (const id of [...picked]) if (!things.some((x) => x.id === id)) picked.delete(id);
  if (!filtered) filter = things.some((x) => x.kind === 'book') && !things.some((x) => x.kind === 'video') ? 'book' : 'all';
  if (filter !== 'all' && !things.some((x) => x.kind === filter)) filter = 'all';
  if (ext && !things.some((x) => x.kind === 'file' && x.labels[0] === ext)) ext = '';
}

function allWorks(): Work[] {
  const have = new Set(onPage.flatMap((w) => w.files.map((f) => f.url)));
  return [...onPage, ...(found?.works ?? []).filter((w) => !w.files.some((f) => have.has(f.url)))];
}

const isFile = (x: Thing): boolean => x.kind === 'book' || x.kind === 'file';
const shownThings = (): Thing[] => things.filter((x) => (filter === 'all' || x.kind === filter) && (filter !== 'file' || !ext || x.labels[0] === ext));

/** A book or a file: a row, its title in full sight. */
function fileRow(x: Thing): string {
  const on = picked.has(x.id);
  const all = x.formats!;
  const size = humanSize(sizes[x.url]);
  return `<div class="thing file${on ? ' on' : ''}" data-id="${esc(x.id)}">
    <button class="face" type="button" data-act="pick" aria-pressed="${on}" aria-label="${esc(x.name)}">
      <span class="art">${x.kind === 'book' ? icons.book(20) : icons.file(20)}</span>${x.thumb ? `<img src="${esc(x.thumb)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : ''}<span class="tick">${icons.check(12)}</span></button>
    <span class="tx"><span class="name" title="${esc(`${x.name}\n${x.url}`)}"><bdi>${esc(x.name)}</bdi></span>
      ${all.length > 1
        ? `<select class="variant" data-fam="${esc(x.id)}" aria-label="${esc(t('format'))}">${all.map((f) => `<option value="${esc(f.url)}"${f.url === x.url ? ' selected' : ''}>${esc(formatLabel(f, all))}</option>`).join('')}</select>`
        : `<span class="muted">${esc([all[0]!.ext, size].filter(Boolean).join(' · '))}</span>`}</span>
    <button class="get" type="button" data-act="one" title="${esc(t('download'))}" aria-label="${esc(`${t('download')}: ${x.name}`)}">${icons.download(15)}</button>
  </div>`;
}

/** Looking behind the page's links, where books usually are on a list of them. */
function deeperBar(): string {
  if (!content.links || siteOff() || things.some((x) => x.kind === 'video')) return '';
  if (looking) {
    return `<div class="deeper" role="status"><span>${t('lookingBehind', [String(found?.read.length ?? 0), String(found?.total ?? 0), String(found?.works.length ?? 0)])}</span><button class="link" type="button" data-act="stoplooking">${t('stopLooking')}</button></div>`;
  }
  const left = linksToRead(content.links, found).length;
  if (found?.refused) return `<div class="deeper" role="status"><span>${t('lookRefused')}</span></div>`;
  if (found && !left) return `<div class="deeper" role="status"><span>${t('lookDone', [String(found.read.length), String(found.works.length)])}</span></div>`;
  // One or two links are no list.
  if (left < 3 && !found) return '';
  return `<button class="btn soft wide deeper-go" type="button" data-act="deeper" title="${esc(t('lookBehindHint', String(DEEPER_MAX)))}">${icons.book(17)}${t('lookBehind')}</button>`;
}

function tile(x: Thing): string {
  const on = picked.has(x.id);
  const stream = x.family;
  const art = x.kind === 'audio' ? icons.audio(26) : x.kind === 'image' ? icons.image(26) : icons.film(26);
  const picker =
    stream && stream.ordered.length > 1
      ? `<select class="variant" data-fam="${esc(stream.key)}" aria-label="${esc(t('quality'))}" title="${esc(t('quality'))}">${stream.ordered
          .map((v) => `<option value="${esc(v.key)}"${v.key === x.pick.mediaKey ? ' selected' : ''}>${esc([variantLabel(v), humanSize(v.size)].filter(Boolean).join(' · '))}</option>`)
          .join('')}</select>`
      : '';
  const get = x.pick.mediaKey ? `data-act="media" data-key="${esc(x.pick.mediaKey)}"` : 'data-act="one"';
  return `<div class="thing ${stream || x.id === 'page' ? 'media' : 'pic'} k-${x.kind}${on ? ' on' : ''}" data-id="${esc(x.id)}">
    <button class="face" type="button" data-act="pick" aria-pressed="${on}" aria-label="${esc(x.name)}">
      <span class="art">${art}</span>${x.thumb ? `<img src="${esc(x.thumb)}" alt="" loading="lazy" referrerpolicy="no-referrer">` : ''}
      <span class="tick">${icons.check(13)}</span>${x.labels.length ? `<span class="lab">${esc(x.labels.join(' · '))}</span>` : ''}
    </button>
    <button class="get" type="button" ${get} title="${esc(t('download'))}" aria-label="${esc(`${t('download')}: ${x.name}`)}">${icons.download(14)}</button>
    ${stream || x.id === 'page' ? `<span class="name" title="${esc(x.url)}">${esc(x.name)}</span>${picker}` : ''}
  </div>`;
}

function siteCard(): string {
  const host = hostOf(state?.tabUrl);
  const off = siteOff();
  // One the user's own list (Options, the app) names is switched on there, not here.
  const fixed = off && isExcluded([state?.tabUrl], state!.state.settings.excludedSites);
  const n = things.length;
  return `<div class="brand"><h1 id="found">${off ? t('siteOff') : n > 1 ? t('foundMany', String(n)) : n ? t('foundOne') : t('foundNone')}</h1>
      <span class="muted site">${host ? esc(host) : t('downloadManager')}</span></div>
      ${host ? `<label class="switch" title="${esc(t('siteSwitch'))}"><input type="checkbox" id="site" ${off ? '' : 'checked'} ${fixed ? 'disabled' : ''} aria-label="${esc(t('siteSwitch'))}"><span></span></label>` : ''}`;
}

function gridSection(): string {
  if (siteOff()) return `<div class="empty"><b>${t('siteOff')}</b>${t('siteOffHint')}</div>`;
  const count = (k: ThingKind) => things.filter((x) => x.kind === k).length;
  if (!things.length) return `<div class="empty"><b>${t('noMedia')}</b>${t('playMediaHint')}</div>${deeperBar()}`;
  const chips: Array<[typeof filter, string, number]> = [
    ['all', t('all'), things.length],
    ['video', t('video'), count('video')],
    ['image', t('images'), count('image')],
    ['audio', t('audio'), count('audio')],
    ['book', t('books'), count('book')],
    ['file', t('files'), count('file')],
  ];
  const shown = shownThings();
  const kinds = filter === 'file' ? [...new Set(things.filter((x) => x.kind === 'file').map((x) => x.labels[0]!))].sort() : [];
  return `<div class="filters">${chips
    .filter(([, , n]) => n)
    .map(([k, label, n]) => `<button class="fchip" type="button" data-act="filter" data-f="${k}" aria-pressed="${filter === k}">${label} <span${k === 'video' ? ' id="media-count"' : ''}>${n}</span></button>`)
    .join('')}</div>
    ${kinds.length > 1 ? `<div class="filters exts">${['', ...kinds].map((e) => `<button class="fchip" type="button" data-act="ext" data-e="${esc(e)}" aria-pressed="${ext === e}">${e ? esc(e) : t('all')}</button>`).join('')}</div>` : ''}
    <div class="hint"><span>${t('pickHint')}</span><button class="link" type="button" data-act="pickall">${picked.size ? t('pickNone') : t('pickAll')}</button><span class="spacer"></span>${
      state!.media.length ? `<button class="link" type="button" data-act="clear" title="${esc(t('clearMediaHint'))}">${t('clearMedia')}</button>` : ''
    }</div>
    <div class="grid" id="media">${shown.map((x) => (isFile(x) ? fileRow(x) : tile(x))).join('')}</div>${deeperBar()}`;
}

const pickedThings = (): Thing[] => things.filter((x) => picked.has(x.id));

function pickBar(): string {
  const list = pickedThings();
  if (!list.length) return '';
  const total = totalOf(list, sizes);
  const zip = live() && list.length > 1 && list.every((x) => x.kind === 'image');
  return `<button class="btn primary big" type="button" data-act="get">${icons.download(17)}<span>${list.length === 1 ? t('getOne') : t('getMany', String(list.length))}${total ? ` · ${humanSize(total)}` : ''}</span></button>
    ${zip ? `<label class="zip"><input type="checkbox" id="zip"${asZip ? ' checked' : ''}>${t('asZip')}</label>` : ''}
    ${live() ? `<button class="btn soft${zip ? ' icon' : ''}" type="button" data-act="night" title="${esc(`${t('tonight')}: ${t('tonightHint')}`)}" aria-label="${esc(t('tonight'))}">${icons.moon(16)}${zip ? '' : t('tonight')}</button>` : ''}`;
}

function runningRow(d: DownloadBrief): string {
  const [pct, action, icon] = [d.percent ?? 0, d.status === 'paused' ? 'resume' : 'pause', d.status === 'paused' ? icons.play(16) : icons.pause(16)] as const;
  return `<div class="run" data-dl="${esc(d.id)}">${dropSvg(pct / 100, num(percent(pct)))}
    <span class="tx"><span class="name" title="${esc(d.fileName)}">${esc(d.fileName)}</span><span class="meta">${esc(runningMeta(d))}</span></span>
    ${d.status === 'queued' ? '' : `<button class="btn soft icon" type="button" data-act="control" data-do="${action}" title="${t(action)}" aria-label="${esc(`${t(action)}: ${d.fileName}`)}">${icon}</button>`}
  </div>`;
}

function runningMeta(d: DownloadBrief): string {
  if (d.status === 'paused') return [t('paused'), humanSize(d.downloaded)].filter(Boolean).join(' · ');
  if (d.status === 'queued') return t('waiting');
  if (d.status !== 'downloading' || !d.speed) return t('preparing');
  return [`${humanSize(d.speed)}/s`, d.etaSeconds ? t('timeLeft', clock(d.etaSeconds)) : humanSize(d.downloaded)].join(' · ');
}

/** The live list. Rows that stay are updated in place, so the drops fill smoothly. */
function renderRunning(): void {
  const box = document.getElementById('running');
  if (!box) return;
  const list = runs?.downloads ?? [];
  box.hidden = !list.length;
  if (!list.length) {
    box.innerHTML = '';
    box.dataset.rows = '';
    return;
  }
  // A row's button and place change with its state; the numbers alone don't rebuild it.
  const rows = list.map((d) => `${d.id}:${d.status === 'paused' || d.status === 'queued' ? d.status : 'on'}`).join();
  if (box.dataset.rows !== rows) {
    box.dataset.rows = rows;
    box.innerHTML = `<h2>${t('runningNow')}<span class="spacer"></span><span class="speed"></span></h2><div class="runs">${list.map(runningRow).join('')}</div><p class="muted more"></p>`;
  }
  for (const d of list) {
    const row = box.querySelector<HTMLElement>(`[data-dl="${CSS.escape(d.id)}"]`);
    if (!row) continue;
    setLevel(row, (d.percent ?? 0) / 100);
    row.querySelector('.num')!.textContent = percent(d.percent ?? 0);
    row.querySelector('.meta')!.textContent = runningMeta(d);
  }
  box.querySelector('.speed')!.textContent = runs!.speed ? `${humanSize(runs!.speed)}/s` : '';
  const more = runs!.total - list.length;
  const note = box.querySelector<HTMLElement>('.more')!;
  note.hidden = more <= 0;
  note.textContent = more > 0 ? t('moreInApp', String(more)) : '';
}

/** The site as a source of Discover. A private window leaves no trace in ADM. */
function sourceBar(): string {
  if (!state?.state.features?.includes('sources') || state.private || !hostOf(state.tabUrl)) return '';
  if (source) {
    return `<div class="is-source"><span>${icons.check(15)}${t(source.added ? 'siteIsSource' : 'siteBuiltIn')}</span>${source.added ? `<button class="link" type="button" data-act="source">${t('teachAgain')}</button>` : ''}</div>`;
  }
  return `<button class="btn soft wide" type="button" data-act="source" title="${esc(t('addSiteHint'))}">${icons.search(18)}${t('addSite')}</button>`;
}

async function readSource(): Promise<void> {
  if (!state?.state.features?.includes('sources') || state.private) return;
  const r = await sendInternal<SourceHas>({ kind: 'sourceHas', tabId });
  if (!r || !('source' in r)) return;
  source = r.source;
  const box = document.getElementById('source');
  if (box) box.innerHTML = sourceBar();
}

function render(): void {
  if (!state) return;
  refreshThings();
  const { connection, state: st } = state;
  const capturing = st.settings.captureEnabled && !st.paused;
  app.innerHTML = `
    <header class="top"><span class="logo">${admMark(38)}</span><div id="site-card">${siteCard()}</div></header>
    ${alertCard(connection)}
    <section class="section glass" id="media-section">${gridSection()}</section>
    <section class="bar" id="bar">${pickBar()}</section>
    <section class="grab">
      <button class="btn soft" data-act="lasso" title="${esc(t('lassoHint'))}">${icons.lasso(18)}${t('lasso')}</button>
      <button class="btn soft" data-act="collect" data-mode="links" title="${esc(t('allLinks'))}">${icons.link(18)}${t('links')}</button>
      <button class="btn soft" data-act="collect" data-mode="images" title="${esc(t('allImages'))}">${icons.image(18)}${t('images')}</button>
      <button class="btn soft" data-act="collect" data-mode="videos" title="${esc(t('allVideos'))}">${icons.film(18)}${t('video')}</button>
      ${st.features?.includes('freeze') ? `<button class="btn soft wide" data-act="freeze" title="${esc(t('freezeHint'))}">${icons.snow(18)}${t('freezePage')}</button>` : ''}
      <div class="source" id="source">${sourceBar()}</div>
    </section>
    <section class="section glass" id="running" hidden></section>
    <section class="row">
      <div class="tx"><b>${t('captureDownloads')}</b><span>${
        !st.settings.captureEnabled ? t('disabledInSettings') : st.paused ? t('capturePaused') : t('matchingOpenInPrism')
      }</span></div>
      <label class="switch" title="${t('pauseCapture')}"><input type="checkbox" id="capture" ${capturing ? 'checked' : ''} ${
        st.settings.captureEnabled ? '' : 'disabled'
      } aria-label="${t('captureDownloads')}"><span></span></label>
    </section>
    <footer class="foot">
      ${chip(connection)}
      <span class="spacer"></span>
      <button class="btn ghost" data-act="open">${icons.external(14)}${t('openPrism')}</button>
      <button class="btn ghost icon" data-act="options" title="${t('options')}" aria-label="${t('options')}">${icons.gear(16)}</button>
    </footer>`;
  renderRunning();
}

/** The picks changed: the bar, and the total once the pictures' servers told their sizes. */
function renderBar(): void {
  const bar = document.getElementById('bar');
  if (bar) bar.innerHTML = pickBar();
  const all = document.querySelector('[data-act="pickall"]');
  if (all) all.textContent = picked.size ? t('pickNone') : t('pickAll');
  const ask = pickedThings().filter((x) => (x.kind === 'image' || isFile(x)) && !(x.url in sizes)).map((x) => x.url);
  if (!ask.length || ask.length > 60) return;
  for (const u of ask) sizes[u] = 0;
  void sendInternal<Record<string, number>>({ kind: 'sizes', urls: ask }).then((r) => {
    if (!r) return;
    Object.assign(sizes, r);
    const now = document.getElementById('bar');
    if (now) now.innerHTML = pickBar();
  });
}

async function load(): Promise<void> {
  const s = await sendInternal<PopupState>({ kind: 'popupState', tabId });
  if (s) {
    state = s;
    render();
  }
}

/** Only the media list again: the rest of the popup (and what has focus there) stays. */
function renderMedia(): void {
  const section = document.getElementById('media-section');
  if (!state || !section) return render();
  refreshThings();
  const at = section.querySelector('.grid')?.scrollTop ?? 0;
  section.innerHTML = gridSection();
  const grid = section.querySelector('.grid');
  if (grid) grid.scrollTop = at;
  document.getElementById('site-card')!.innerHTML = siteCard();
  renderBar();
}

/** The page found more media, or moved on: the list follows (several arrivals, one refresh). */
let followTimer: ReturnType<typeof setTimeout> | undefined;
function follow(): void {
  clearTimeout(followTimer);
  followTimer = setTimeout(async () => {
    // Not while a quality list is open: it would close under the pointer.
    if (document.activeElement instanceof HTMLSelectElement) return follow();
    const [s] = await Promise.all([sendInternal<PopupState>({ kind: 'popupState', tabId }), readPage()]);
    if (!s || !state) return;
    state.media = s.media;
    if (s.tabUrl) state.tabUrl = s.tabUrl;
    renderMedia();
  }, 700);
}

async function readPage(): Promise<void> {
  const [c, tab] = await Promise.all([sendInternal<PageContent>({ kind: 'pageContent', tabId }), api.tabs.get(tabId).catch(() => undefined)]);
  if (c?.images) content = c;
  tabTitle = tab?.title ?? '';
  onPage = content.links ? offers(content.links) : [];
  if (!looking && found?.page !== content.links?.url) found = content.links && (await keptFound(tabId, content.links.url));
}

let drawn = 0;
async function lookBehind(): Promise<void> {
  const page = content.links;
  if (!page || looking) return;
  const stop = (looking = new AbortController());
  const tell = (f: Found) => {
    if (stop.signal.aborted || content.links?.url !== f.page) return stop.abort();
    found = f;
    keepFound(tabId, f);
    // Not while a list of formats is open, and not for every page.
    if (document.activeElement instanceof HTMLSelectElement || Date.now() - drawn < 400) return;
    drawn = Date.now();
    renderMedia();
  };
  renderMedia();
  await readOn(page, found, fetchPage, tell, stop.signal);
  if (looking === stop) looking = null;
  renderMedia();
}

/** Once a second while the popup is open; an app without the list isn't asked again. */
async function watchRunning(): Promise<void> {
  runs = (await sendInternal<RunningResult>({ kind: 'running' })) ?? null;
  renderRunning();
  setTimeout(() => void watchRunning(), runs?.supported ? 1000 : 5000);
}

async function refreshStatus(): Promise<void> {
  const c = await sendInternal<ConnectionInfo>({ kind: 'refreshStatus' });
  if (c && state) {
    const same = JSON.stringify(state.connection) === JSON.stringify(c);
    state.connection = c;
    if (!same) render();
  }
}

async function getThings(list: Thing[], start: StartWhen, zip = false): Promise<ActionResult | undefined> {
  const r = await sendInternal<ActionResult>({ kind: 'getPicked', tabId, items: list.map((x) => x.pick), start, ...(zip ? { zip } : {}) });
  if (r?.ok) toast(start === 'night' ? t('tonightOk') : r.count === 1 ? t('sentOne') : t('sentMany', String(r.count ?? list.length)));
  return r;
}

/** Picking and filtering: nothing is sent, so nothing waits. */
function local(el: HTMLElement): boolean {
  switch (el.dataset.act) {
    case 'pick': {
      const box = el.closest<HTMLElement>('.thing')!;
      const id = box.dataset.id!;
      if (!picked.delete(id)) picked.add(id);
      box.classList.toggle('on', picked.has(id));
      el.setAttribute('aria-pressed', String(picked.has(id)));
      renderBar();
      return true;
    }
    case 'pickall':
      if (picked.size) picked.clear();
      else shownThings().forEach((x) => picked.add(x.id));
      renderMedia();
      return true;
    case 'deeper':
      void lookBehind();
      return true;
    case 'stoplooking':
      looking?.abort();
      looking = null;
      renderMedia();
      return true;
    case 'ext':
      ext = el.dataset.e!;
      renderMedia();
      document.querySelector<HTMLElement>(`[data-e="${CSS.escape(ext)}"]`)?.focus();
      return true;
    case 'filter':
      filter = el.dataset.f as typeof filter;
      filtered = true;
      renderMedia();
      document.querySelector<HTMLElement>(`[data-f="${filter}"]`)?.focus();
      return true;
  }
  return false;
}

async function act(el: HTMLElement): Promise<void> {
  if (busy || local(el)) return;
  const a = el.dataset.act;
  if (a === 'options') {
    await api.runtime.openOptionsPage();
    return;
  }
  busy = true;
  (el as HTMLButtonElement).disabled = true;
  try {
    let r: ActionResult | undefined;
    switch (a) {
      case 'media':
        r = await sendInternal<ActionResult>({ kind: 'downloadMedia', tabId, key: el.dataset.key! });
        if (r?.ok) toast(t('sentToPrism'));
        break;
      case 'one': {
        const x = things.find((y) => y.id === el.closest<HTMLElement>('.thing')?.dataset.id);
        if (x) r = await getThings([x], 'now');
        break;
      }
      case 'get':
      case 'night': {
        const list = pickedThings();
        r = await getThings(list, a === 'night' ? 'night' : 'now', asZip && list.length > 1 && list.every((x) => x.kind === 'image'));
        if (r?.ok) {
          picked.clear();
          renderMedia();
        }
        break;
      }
      case 'control':
        r = await sendInternal<ActionResult>({ kind: 'downloadControl', id: el.closest<HTMLElement>('.run')!.dataset.dl!, action: el.dataset.do as DownloadAction });
        runs = (await sendInternal<RunningResult>({ kind: 'running' })) ?? runs;
        renderRunning();
        break;
      case 'lasso':
        r = await sendInternal<ActionResult>({ kind: 'lasso', tabId });
        if (r?.ok) window.close();
        break;
      case 'freeze':
        toast(t('freezing'));
        r = await sendInternal<ActionResult>({ kind: 'freeze', tabId });
        if (r?.ok) toast(t('sentToPrism'));
        break;
      case 'source':
        r = await sendInternal<ActionResult>({ kind: 'sourceStart', tabId });
        if (r?.ok) window.close();
        break;
      case 'clear':
        r = await sendInternal<ActionResult>({ kind: 'clearMedia', tabId });
        if (r?.ok && state) {
          state.media = [];
          chosen.clear();
          renderMedia();
        }
        break;
      case 'collect':
        r = await sendInternal<ActionResult>({ kind: 'collect', tabId, mode: el.dataset.mode as BatchKind });
        if (r?.ok) toast(r.count === 1 ? t('sentOne') : r.count ? t('sentMany', String(r.count)) : t('nothingFound'));
        break;
      case 'open':
      case 'launch':
        r = await sendInternal<ActionResult>({ kind: 'openApp', page: 'main' });
        if (r?.ok) {
          if (a === 'open') window.close();
          else await refreshStatus();
        }
        break;
      case 'retry':
        await refreshStatus();
        r = { ok: true };
        break;
    }
    if (r && !r.ok) toast(r.error ?? t('somethingWentWrong'), true);
    if (!r) toast(t('extensionRestarting'), true);
  } finally {
    busy = false;
    (el as HTMLButtonElement).disabled = false;
    if (a !== 'retry' && a !== 'launch') void refreshStatus();
  }
}

app.addEventListener('click', (e) => {
  const el = (e.target as HTMLElement).closest<HTMLElement>('[data-act]');
  if (el) void act(el);
});
app.addEventListener('change', async (e) => {
  const t = e.target as HTMLInputElement;
  if (t instanceof HTMLSelectElement && t.dataset.fam) {
    chosen.set(t.dataset.fam, t.value);
    renderMedia();
    return;
  }
  if (t.id === 'zip') {
    asZip = t.checked;
    return;
  }
  if (t.id === 'site') {
    await sendInternal({ kind: 'setSite', host: hostOf(state?.tabUrl), on: t.checked });
    await load();
    return;
  }
  if (t.id === 'capture') {
    await sendInternal({ kind: 'setPaused', paused: !t.checked });
    await load();
  }
});

api.runtime.onMessage.addListener((msg: { kind?: string; tabId?: number }) => {
  if (msg?.kind === 'mediaChanged' && msg.tabId === tabId) follow();
  return false;
});

onLanguageChange(() => {
  setDocumentLanguage();
  if (state) render();
});

(async () => {
  await initLanguage();
  setDocumentLanguage();
  const q = new URLSearchParams(location.search).get('tabId');
  if (q) tabId = Number(q);
  else {
    const [tab] = await api.tabs.query({ active: true, currentWindow: true });
    tabId = tab?.id ?? -1;
  }
  await load();
  await Promise.all([readPage().then(renderMedia), refreshStatus(), readSource()]);
  void watchRunning();
})();
