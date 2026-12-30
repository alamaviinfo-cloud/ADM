import { linkIn, open, seal, topic } from './seal.js';
import { TEXTS } from './texts.js';

/** The relay is where the page came from, unless the code names another. */
const RELAY = new URL('./', location.href).href;
/** The relay takes 4096 characters; a longer address wouldn't fit once sealed. */
const LONGEST = 2500;
/** The relay drops a message after 12 hours: one still unread by then is sent again. */
const AGAIN_MS = 11 * 3600 * 1000;
const KEEP = 40;

const $ = (sel) => document.querySelector(sel);
const load = (name, other) => {
  try {
    return JSON.parse(localStorage.getItem(`adm.${name}`)) ?? other;
  } catch {
    return other;
  }
};
const save = (name, value) => {
  try {
    localStorage.setItem(`adm.${name}`, JSON.stringify(value));
  } catch {
    /* private window: it works until it is closed */
  }
};

const lang = (navigator.languages ?? [navigator.language]).map((l) => l.slice(0, 2).toLowerCase()).find((l) => TEXTS[l]) ?? 'en';
const t = (key, name) => TEXTS[lang][key].replace('{name}', name ?? '');
document.documentElement.lang = lang;
document.documentElement.dir = lang === 'ar' || lang === 'fa' ? 'rtl' : 'ltr';

const isIos = /iPhone|iPad|iPod/.test(navigator.userAgent) || (/Macintosh/.test(navigator.userAgent) && navigator.maxTouchPoints > 1);
const installed = matchMedia('(display-mode: standalone)').matches || navigator.standalone === true;

/** Computers: `{key, name, relay}`. */
let boxes = load('boxes', []);
let current = load('current', '');
/** Sent links, newest first: `{id, box, url, as, at, state, title, error}`. */
let links = load('links', []);
let want = load('as', 'auto');
let typed = '';
let note = '';
let prompt = null;

const box = () => boxes.find((b) => b.key === current) ?? boxes[0];

function remember() {
  save('boxes', boxes);
  save('current', current);
  save('links', links);
}

/** The code scanned (`#k=…&n=…&s=…`), or what another app shared (`#share=…`). */
function readAddress() {
  const hash = new URLSearchParams(location.hash.slice(1));
  const key = hash.get('k');
  if (key && /^[\w-]{43}$/.test(key)) {
    const relay = hash.get('s') ?? '';
    const name = (hash.get('n') || 'ADM').slice(0, 40);
    const known = boxes.find((b) => b.key === key);
    // A link someone else made would send everything to their computer.
    if (!known && boxes.length && !confirm(t('add', name))) return;
    if (!known) boxes.push({ key, name, relay: /^https?:\/\//.test(relay) ? relay : '' });
    else Object.assign(known, { name });
    current = key;
    remember();
  }
  const shared = hash.get('share');
  if (shared) typed = linkIn(shared);
  // On an iPhone "Add to Home Screen" keeps this very address, and the icon has a memory of its
  // own: without the key in the address it would open empty. Everywhere else it goes away.
  if (location.hash && !(isIos && key)) history.replaceState(null, '', location.pathname);
  if (shared && typed && box()) void send();
}

const relayOf = (b) => (b.relay || RELAY).replace(/\/+$/, '');

const going = new Set();
async function post(link) {
  const b = boxes.find((x) => x.key === link.box);
  if (!b || going.has(link.id)) return;
  going.add(link.id);
  try {
    const body = await seal(b.key, 'link', { id: link.id, url: link.url, as: link.as, at: link.at });
    const r = await fetch(`${relayOf(b)}/${await topic(b.key, 'link')}`, { method: 'POST', body });
    if (!r.ok) throw new Error(`HTTP ${r.status}`);
    link.sentAt = Date.now();
    if (link.state === 'offline') link.state = 'waiting';
  } catch {
    if (link.state === 'waiting' && !link.sentAt) link.state = 'offline';
  }
  going.delete(link.id);
  remember();
  draw();
}

async function send() {
  const url = linkIn(typed);
  if (!url || url.length > LONGEST) {
    note = t('notLink');
    draw();
    return;
  }
  note = '';
  typed = '';
  const link = { id: crypto.randomUUID(), box: box().key, url, as: want, at: Date.now(), state: 'waiting' };
  links = [link, ...links].slice(0, KEEP);
  remember();
  draw();
  await post(link);
}

/** What couldn't be sent, and what the relay has dropped by now. */
function sendAgain() {
  for (const l of links) {
    if (l.state === 'offline' || (l.state === 'waiting' && Date.now() - (l.sentAt ?? 0) > AGAIN_MS)) void post(l);
  }
}

// ---- answers of the computers ------------------------------------------------------------

const lines = new Map();
async function listen() {
  for (const b of boxes) {
    if (lines.has(b.key)) continue;
    lines.set(b.key, null);
    const from = new EventSource(`${relayOf(b)}/${await topic(b.key, 'answer')}/sse?since=12h`);
    lines.set(b.key, from);
    from.onmessage = async (e) => {
      try {
        const a = await open(b.key, 'answer', JSON.parse(e.data).message);
        const link = links.find((l) => l.id === a.id && l.box === b.key);
        if (!link || !['received', 'done', 'failed'].includes(a.state)) return;
        // The relay repeats everything of the last hours, oldest first.
        Object.assign(link, { state: a.state, title: a.title ?? link.title, error: a.error ?? '' });
        remember();
        draw();
      } catch {
        /* somebody else's text */
      }
    };
  }
}
function hush() {
  for (const l of lines.values()) l?.close();
  lines.clear();
}
document.addEventListener('visibilitychange', () => {
  if (document.hidden) hush();
  else {
    sendAgain();
    void listen();
  }
});
addEventListener('online', sendAgain);

// ---- the page ----------------------------------------------------------------------------

const icon = (d) => `<svg viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true"><path d="${d}"/></svg>`;
const ICONS = {
  waiting: 'M12 7v5l3 2M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0',
  offline: 'M12 7v5l3 2M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0',
  received: 'M12 4v11m0 0 4.5-4.5M12 15l-4.5-4.5M5 20h14',
  done: 'M5 12.5 10 17.5 19.5 7',
  failed: 'M12 7.5v5.5M12 16.5v.01M21 12a9 9 0 1 1-18 0 9 9 0 0 1 18 0',
};

function el(tag, props = {}, ...children) {
  const n = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith('on')) n.addEventListener(k.slice(2), v);
    else if (k === 'html') n.innerHTML = v;
    else if (v !== undefined && v !== false) n.setAttribute(k, v === true ? '' : v);
  }
  n.append(...children.filter((c) => c !== null && c !== undefined && c !== false));
  return n;
}

function short(url) {
  try {
    const u = new URL(url);
    return u.host ? u.host.replace(/^www\./, '') + (u.pathname === '/' ? '' : u.pathname) : url;
  } catch {
    return url;
  }
}

function linkRow(l) {
  return el(
    'li',
    { class: `row is-${l.state}` },
    el('span', { class: 'mark', html: icon(ICONS[l.state] ?? ICONS.waiting) }),
    el('div', {}, el('b', { dir: 'auto' }, l.title || short(l.url)), el('small', {}, t(l.state)), l.state === 'failed' && l.error ? el('small', { class: 'why', dir: 'auto' }, l.error) : null),
  );
}

function draw() {
  const b = box();
  const app = $('#app');
  const focused = document.activeElement?.id === 'link';
  if (!b) {
    app.replaceChildren(el('div', { class: 'card none' }, el('img', { src: 'icon-256.png', alt: '', width: 88, height: 88 }), el('h1', {}, 'ADM'), el('p', {}, t('none'))));
    return;
  }
  const mine = links.filter((l) => l.box === b.key);
  const input = el('input', { id: 'link', type: 'text', inputmode: 'url', autocapitalize: 'off', autocorrect: 'off', autocomplete: 'off', spellcheck: 'false', placeholder: t('link'), 'aria-label': t('link'), oninput: (e) => { typed = e.target.value; note = ''; } });
  input.value = typed;
  const paste = navigator.clipboard?.readText
    ? el('button', { type: 'button', class: 'soft', onclick: async () => { typed = (await navigator.clipboard.readText().catch(() => '')) || typed; note = ''; draw(); } }, t('paste'))
    : null;
  const parts = [
    el('header', {}, el('img', { src: 'icon-256.png', alt: '', width: 44, height: 44 }), el('h1', { dir: 'auto' }, t('to', b.name))),
    boxes.length > 1
      ? el('div', { class: 'chips' }, ...boxes.map((x) => el('button', { type: 'button', 'aria-pressed': String(x === b), onclick: () => { current = x.key; remember(); draw(); } }, x.name)))
      : null,
    el(
      'form',
      { class: 'card', onsubmit: (e) => { e.preventDefault(); void send(); } },
      el('div', { class: 'field' }, input, paste),
      note ? el('p', { class: 'note', role: 'alert' }, note) : null,
      el('div', { class: 'seg', role: 'radiogroup' }, ...['auto', 'video', 'audio', 'page'].map((w) => el('button', { type: 'button', role: 'radio', 'aria-checked': String(w === want), onclick: () => { want = w; save('as', w); draw(); } }, t(w)))),
      el('button', { type: 'submit', class: 'go' }, t('send')),
    ),
    mine.length ? el('ul', { class: 'card list' }, ...mine.map(linkRow)) : null,
    mine.length ? el('button', { type: 'button', class: 'plain', onclick: () => { links = links.filter((l) => l.box !== b.key || l.state === 'offline' || l.state === 'waiting'); remember(); draw(); } }, t('clear')) : null,
    el('div', { class: 'tips' },
      !installed && isIos ? el('p', {}, t('ios')) : null,
      !installed && prompt ? el('p', {}, el('button', { type: 'button', class: 'soft', onclick: async () => { await prompt.prompt(); prompt = null; draw(); } }, t('install')), ' ', t('share')) : null,
      el('p', {}, t('keep')),
      el('p', {}, t('sealed')),
      el('button', { type: 'button', class: 'plain', onclick: () => { if (confirm(`${t('forget')}? (${b.name})`)) { boxes = boxes.filter((x) => x !== b); links = links.filter((l) => l.box !== b.key); lines.get(b.key)?.close(); lines.delete(b.key); history.replaceState(null, '', location.pathname); remember(); draw(); } } }, t('forget')),
    ),
  ];
  app.replaceChildren(...parts.filter(Boolean));
  if (focused) input.focus();
}

if (!isIos) document.head.append(el('link', { rel: 'manifest', href: 'manifest.webmanifest' }));
addEventListener('beforeinstallprompt', (e) => {
  e.preventDefault();
  prompt = e;
  draw();
});
addEventListener('hashchange', () => {
  readAddress();
  draw();
  void listen();
});
if ('serviceWorker' in navigator) navigator.serviceWorker.register('sw.js').catch(() => {});

readAddress();
draw();
sendAgain();
void listen();
