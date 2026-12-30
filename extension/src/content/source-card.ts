/**
 * "Add this site to my sources": the card that shows what ADM found on the site, and the click on
 * a result that shows it the right list. Put into the page only when the popup's button is
 * pressed (`background/source.ts`). ADM reads the site itself; nothing of the page is sent but its
 * search forms' addresses and the link that was clicked.
 */
import { api, sendInternal } from '../shared/api';
import { isRtl, setLanguage, t } from '../shared/i18n';
import { icons } from '../shared/icons';
import type { SourceCardMode, SourceLooked } from '../shared/messages';
import type { SourceOffer } from '../shared/protocol';
import { readForms, searchAddresses } from '../shared/search-forms';
import { STATE_KEY, normalizeState } from '../shared/settings';
import { CARD_CSS, esc } from './card';

const HOST_ATTR = 'data-adm-source';
const ADDED_MS = 6000;

const CSS = `${CARD_CSS}
.card { position: fixed; right: 20px; top: 20px; width: min(384px, calc(100vw - 24px)); max-height: calc(100vh - 40px); overflow: auto; flex-direction: column; align-items: stretch; gap: 11px; animation: in .22s ease-out; }
.card:focus { outline: none; }
.card.low { top: auto; bottom: 22px; right: 50%; transform: translateX(50%); animation: none; }
@keyframes in { from { opacity: 0; transform: translateY(-12px); } to { opacity: 1; transform: none; } }
.site { color: #465a6d; padding-inline-end: 30px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
.title { margin: 0; font-size: 15px; font-weight: 700; padding-inline-end: 22px; }
.note { margin: 0; color: #465a6d; }
ul { margin: 0; padding: 0; list-style: none; border-block: 1px solid #dbe6f2; }
li { padding: 7px 0; font-weight: 600; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
li + li { border-top: 1px solid #e9f0f8; }
.actions { display: flex; flex-wrap: wrap; gap: 8px; }
.actions .b { flex: 1 1 auto; }
.plain { align-self: flex-start; padding: 0; border: 0; background: none; color: #1a62c4; font-weight: 600; text-decoration: underline; text-underline-offset: 2px; }
.x { position: absolute; top: 11px; inset-inline-end: 11px; display: grid; place-items: center; width: 26px; height: 26px; padding: 0; border: 0; border-radius: 50%; background: none; color: #465a6d; }
.x:hover { background: #e3effd; }
.busy { height: 3px; border-radius: 2px; background: #dbe6f2; overflow: hidden; }
.busy::after { content: ""; display: block; width: 35%; height: 100%; border-radius: 2px; background: #1f70dc; animation: go 1.2s ease-in-out infinite alternate; }
@keyframes go { from { transform: translateX(0); } to { transform: translateX(186%); } }
.sheet { position: fixed; inset: 0; cursor: pointer; background: rgba(18, 48, 74, .06); }
.ring { position: fixed; border: 3px solid #1f70dc; border-radius: 8px; background: rgba(63, 136, 236, .14); pointer-events: none; }
[hidden] { display: none !important; }
@media (prefers-reduced-motion: reduce) { .card { animation: none; } .busy::after { animation: none; width: 100%; } }
`;

interface Face {
  title: string;
  note?: string;
  list?: string[];
  more?: string;
  /** What the buttons do, the first one the likeliest. */
  buttons?: Array<[act: string, label: string]>;
  link?: [act: string, label: string];
  busy?: boolean;
}

/** The errors the user can do something about; the app's own words are for the log. */
export function failure(r: { error?: string; code?: string } | undefined): Face {
  const again: Face['buttons'] = [['look', t('retry')]];
  switch (r?.code) {
    case 'source-closed':
      return { title: t('srcClosed'), note: t('srcNoSearchHint') };
    case 'source-busy':
      return { title: t('srcBusy'), note: t('srcLater') };
    case 'source-home':
    case 'not-a-source':
      return { title: t('cannotHere') };
    case 'source-silent':
    case 'source-missing':
    case 'timeout':
      return { title: t('srcSilent'), buttons: again };
    case 'unknown_tab':
    case 'unknown_draft':
    // ADM was started again since, and has forgotten what it found.
    case 'source-draft':
      return { title: t('srcAgainPlease') };
    case undefined:
    case 'app_not_running':
    case 'app_unreachable':
    case 'host_missing':
    case 'host_forbidden':
    case 'disconnected':
      return { title: t('couldNotReachPrism'), buttons: again };
    default:
      return { title: t('srcFailed'), buttons: again };
  }
}

export function offerFace(o: SourceOffer, browserOnly?: 'closed' | 'drawn'): Face {
  const add: [string, string] = ['add', o.again ? t('srcReplace') : t('srcAdd')];
  if (browserOnly) {
    return { title: t(browserOnly === 'closed' ? 'srcClosed' : 'srcDrawn'), note: t('srcInBrowser'), buttons: [add] };
  }
  return {
    title: t('srcFound'),
    list: o.examples,
    note: o.local ? t('srcLocal') : t('srcSends', o.source.hosts.join(', ')),
    ...(o.again || !o.files ? { more: [o.files ? '' : t('srcNoFiles'), o.again ? t('srcReplaces') : ''].filter(Boolean).join(' ') } : {}),
    buttons: [add, ['show', t('srcWrong')]],
  };
}

function faceOf(r: SourceLooked | undefined): { face: Face; offer?: SourceOffer } {
  if (!r?.ok) return { face: failure(r) };
  const offer = r.offers?.[0];
  if (r.step === 'noSearch') return { face: { title: t('srcNoSearch'), note: t('srcNoSearchHint'), buttons: [['pageOnly', t('srcPageOnly')]] } };
  if (r.step === 'noList' || !offer) return { face: { title: t('srcNoList'), note: t('srcNoListHint'), buttons: [['show', t('srcShow')]] } };
  return { face: offerFace(offer, r.step === 'found' ? undefined : r.step), offer };
}

function start(mode: SourceCardMode): void {
  // Pressed twice: the new one takes over.
  document.querySelectorAll(`[${HOST_ATTR}]`).forEach((el) => el.dispatchEvent(new Event('adm-source-end')));
  const host = document.createElement('div');
  host.setAttribute(HOST_ATTR, '');
  host.style.cssText = 'position:fixed;z-index:2147483647;';
  host.dir = isRtl() ? 'rtl' : 'ltr';
  const root = host.attachShadow({ mode: 'closed' });
  root.innerHTML = `<style>${CSS}</style><div class="sheet" hidden></div><div class="ring" hidden></div><section class="card" role="dialog" aria-label="ADM" tabindex="-1"></section>`;
  const sheet = root.querySelector<HTMLElement>('.sheet')!;
  const ring = root.querySelector<HTMLElement>('.ring')!;
  const card = root.querySelector<HTMLElement>('.card')!;
  let offer: SourceOffer | undefined;
  let timer: ReturnType<typeof setTimeout> | undefined;
  /** Answers that come after something else was asked are dropped. */
  let turn = 0;

  const draw = (f: Face) => {
    card.innerHTML = `<div class="site"><bdi>${esc(location.hostname.replace(/^www\./, ''))}</bdi></div>
      <h2 class="title" role="status">${esc(f.title)}</h2>
      ${f.busy ? '<div class="busy"></div>' : ''}
      ${f.list?.length ? `<ul>${f.list.map((x) => `<li title="${esc(x)}" dir="auto">${esc(x)}</li>`).join('')}</ul>` : ''}
      ${f.note ? `<p class="note">${esc(f.note)}</p>` : ''}${f.more ? `<p class="note">${esc(f.more)}</p>` : ''}
      ${f.buttons?.length ? `<div class="actions">${f.buttons.map(([act, label], n) => `<button class="b${n ? '' : ' primary'}" type="button" data-act="${act}">${esc(label)}</button>`).join('')}</div>` : ''}
      ${f.link ? `<button class="plain" type="button" data-act="${f.link[0]}">${esc(f.link[1])}</button>` : ''}
      <button class="x" type="button" data-act="end" aria-label="${esc(t('cancel'))}" title="${esc(t('cancel'))}">${icons.close(13)}</button>`;
  };

  const end = () => {
    turn++;
    clearTimeout(timer);
    removeEventListener('keydown', onKey, true);
    removeEventListener('scroll', hideRing, true);
    host.remove();
  };
  const hideRing = () => {
    ring.hidden = true;
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== 'Escape' || !e.isTrusted) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    end();
  };

  const teaching = (on: boolean) => {
    sheet.hidden = !on;
    card.classList.toggle('low', on);
    hideRing();
  };
  const teach = (missed = false) => {
    teaching(true);
    draw({ title: missed ? t('srcNotLink') : t('srcTeach'), note: t('srcTeachHint'), link: ['notSearch', t('srcNotSearch')] });
  };

  const ask = async (msg: { kind: 'sourceLook'; pageOnly?: boolean } | { kind: 'sourceTeach'; link: string }) => {
    const mine = ++turn;
    teaching(false);
    offer = undefined;
    draw({ title: t('srcLooking'), note: t('srcLookingHint'), busy: true });
    let searches: string[] = [];
    try {
      searches = searchAddresses(readForms());
    } catch {
      // The page's forms can be anything; ADM reads the page itself, too.
    }
    const r = await sendInternal<SourceLooked>({ ...msg, searches });
    if (mine !== turn) return;
    const next = faceOf(r);
    offer = next.offer;
    draw(next.face);
  };

  const show = async () => {
    const mine = ++turn;
    const r = await sendInternal<{ ok: boolean; here?: boolean; error?: string; code?: string }>({ kind: 'sourceShow' });
    if (mine !== turn) return;
    if (!r?.ok) return draw(failure(r));
    if (r.here) teach();
    // The card is on the page of results now.
    else end();
  };

  const add = async (button: HTMLButtonElement) => {
    if (!offer) return;
    button.disabled = true;
    const mine = ++turn;
    const r = await sendInternal<{ ok: boolean; error?: string; code?: string }>({ kind: 'sourceAdd', draft: offer.draft });
    if (mine !== turn) return;
    if (!r?.ok) return draw(failure(r));
    draw({ title: t('srcAdded'), note: t('srcAddedHint') });
    timer = setTimeout(end, ADDED_MS);
  };

  const linkAt = (x: number, y: number): HTMLAnchorElement | undefined => {
    for (const el of document.elementsFromPoint(x, y)) {
      const a = el.closest<HTMLAnchorElement>('a[href]');
      if (a && /^https?:/.test(a.href)) return a;
    }
    return undefined;
  };
  sheet.addEventListener('pointermove', (e) => {
    const a = linkAt(e.clientX, e.clientY);
    ring.hidden = !a;
    if (!a) return;
    const box = a.getBoundingClientRect();
    ring.style.cssText = `left:${box.left - 4}px;top:${box.top - 4}px;width:${box.width + 8}px;height:${box.height + 8}px`;
  });
  // The sheet lies over the page: the click never reaches the site.
  sheet.addEventListener('click', (e) => {
    if (!e.isTrusted) return;
    const a = linkAt(e.clientX, e.clientY);
    if (a) void ask({ kind: 'sourceTeach', link: a.href.replace(/#.*$/, '') });
    else teach(true);
  });
  card.addEventListener('click', (e) => {
    const el = (e.target as Element).closest<HTMLButtonElement>('[data-act]');
    // The user's own clicks only: the page can reach this button from script.
    if (!e.isTrusted || !el) return;
    switch (el.dataset.act) {
      case 'end':
        return end();
      case 'look':
        return void ask({ kind: 'sourceLook' });
      case 'pageOnly':
        return void ask({ kind: 'sourceLook', pageOnly: true });
      case 'show':
        return void show();
      case 'notSearch':
        teaching(false);
        return draw({ title: t('srcNotSearch'), note: t('srcNoSearchHint') });
      case 'add':
        return void add(el);
    }
  });
  host.addEventListener('adm-source-end', end);
  addEventListener('keydown', onKey, true);
  addEventListener('scroll', hideRing, true);
  document.documentElement.append(host);
  if (mode === 'teach') teach();
  else void ask({ kind: 'sourceLook' });
  card.focus({ preventScroll: true });
}

if (typeof document !== 'undefined') {
  const mode = (globalThis as { __admSource?: SourceCardMode }).__admSource ?? 'look';
  void api.storage.local
    .get(STATE_KEY)
    .then((r) => setLanguage(normalizeState(r[STATE_KEY]).language))
    .catch(() => {})
    .then(() => start(mode));
}
