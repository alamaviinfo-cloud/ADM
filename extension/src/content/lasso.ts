/**
 * The lasso ("Kement"): draw around the pictures you want. Put into the page only when it's used
 * (`startLasso`); it lies over the page, so nothing on the page is clicked meanwhile. The page
 * still scrolls, and drawing again adds more.
 */
import { api, sendInternal } from '../shared/api';
import { dropSvg, num } from '../shared/drop';
import { isRtl, setLanguage, t } from '../shared/i18n';
import { type Point, inside, isClick } from '../shared/lasso';
import { humanSize } from '../shared/media';
import type { ActionResult, PickedItem } from '../shared/messages';
import { readPage } from '../shared/read-page';
import { STATE_KEY, normalizeState } from '../shared/settings';
import { CARD_CSS } from './card';

const HOST_ATTR = 'data-adm-lasso';
/** Buttons and avatars aren't what's meant when a line goes around them. */
const MIN_SIDE = 48;

const CSS = `${CARD_CSS}
.sheet { position: fixed; inset: 0; cursor: crosshair; touch-action: none; user-select: none; -webkit-user-select: none; background: rgba(18, 48, 74, .10); }
svg.ink { position: fixed; inset: 0; width: 100%; height: 100%; pointer-events: none; }
svg.ink path { fill: rgba(63, 136, 236, .16); stroke: #1f70dc; stroke-width: 3; stroke-linecap: round; stroke-linejoin: round; stroke-dasharray: 1 8; }
.ring { position: fixed; border: 3px solid #1f70dc; border-radius: 12px; background: rgba(63, 136, 236, .18); pointer-events: none; }
.ring::after { content: "✓"; position: absolute; top: 7px; left: 7px; width: 24px; height: 24px; border-radius: 50%; background: #1f70dc; border: 2px solid #ffffff; color: #ffffff; font: 700 13px/20px system-ui, sans-serif; text-align: center; }
.place { position: fixed; left: 0; right: 0; bottom: 22px; display: flex; justify-content: center; padding: 0 12px; pointer-events: none; }
.place .card { pointer-events: auto; max-width: 100%; }
@media (max-width: 620px) { .place .card { flex-wrap: wrap; justify-content: center; } .tx { flex: 1 0 60%; } }
`;

function start(language: string | undefined, canZip: boolean): void {
  // Used twice: the new one takes over.
  document.querySelectorAll(`[${HOST_ATTR}]`).forEach((el) => el.dispatchEvent(new Event('prism-lasso-end')));
  setLanguage(language);
  const host = document.createElement('div');
  host.setAttribute(HOST_ATTR, '');
  host.style.cssText = 'position:fixed;inset:0;z-index:2147483647;';
  host.dir = isRtl() ? 'rtl' : 'ltr';
  const root = host.attachShadow({ mode: 'open' });
  const style = document.createElement('style');
  style.textContent = CSS;
  const sheet = document.createElement('div');
  sheet.className = 'sheet';
  const rings = document.createElement('div');
  const place = document.createElement('div');
  place.className = 'place';
  sheet.innerHTML = '<svg class="ink"><path d=""/></svg>';
  const ink = sheet.querySelector('path')!;
  root.append(style, sheet, rings, place);
  document.documentElement.append(host);

  const picked = new Set<HTMLImageElement>();
  const urls = new Map<HTMLImageElement, string>();
  const sizes: Record<string, number> = {};
  let line: Point[] | null = null;
  let before = new Set<HTMLImageElement>();
  let zip = false;
  let empty = false;
  let sending = false;

  const urlOf = (img: HTMLImageElement): string | undefined => {
    if (!urls.has(img)) {
      const url = readPage([img]).images[0]?.url;
      if (url) urls.set(img, url);
    }
    return urls.get(img);
  };
  const visible = (): Array<{ img: HTMLImageElement; box: DOMRect }> =>
    [...document.images]
      .map((img) => ({ img, box: img.getBoundingClientRect() }))
      .filter(({ box }) => box.width >= MIN_SIDE && box.height >= MIN_SIDE && box.bottom > 0 && box.top < innerHeight && box.right > 0 && box.left < innerWidth);

  const drawRings = () => {
    rings.replaceChildren(
      ...[...picked].filter((img) => img.isConnected).map((img) => {
        const box = img.getBoundingClientRect();
        const ring = document.createElement('div');
        ring.className = 'ring';
        ring.style.cssText = `left:${box.left}px;top:${box.top}px;width:${box.width}px;height:${box.height}px`;
        return ring;
      }),
    );
  };

  /** One address each: the same picture shown twice counts once. */
  const list = (): string[] => [...new Set([...picked].map(urlOf).filter((u): u is string => !!u))];

  const drawBar = () => {
    const found = list();
    const n = found.length;
    const total = found.every((u) => sizes[u]) ? found.reduce((sum, u) => sum + sizes[u]!, 0) : 0;
    const title = n > 1 ? t('lassoMany', String(n)) : n ? t('lassoOne') : empty ? t('lassoEmpty') : t('lassoHint');
    const sub = n ? [t('largestVersions'), humanSize(total)].filter(Boolean).join(' · ') : t('lassoHintMore');
    place.innerHTML = `<div class="card" role="dialog" aria-label="${t('lasso')}">${dropSvg(n ? Math.min(0.9, 0.3 + n * 0.06) : 0.12, num(String(n)))}
      <div class="tx" role="status"><b>${title}</b><span>${sub}</span></div>
      ${canZip && n > 1 ? `<label class="zip"><input type="checkbox"${zip ? ' checked' : ''}>${t('asZip')}</label>` : ''}
      <button class="b" type="button" data-act="cancel">${t('cancel')}</button>
      <button class="b primary" type="button" data-act="get"${n ? '' : ' disabled'}>${t('download')}</button></div>`;
  };

  const askSizes = () => {
    const ask = list().filter((u) => !(u in sizes));
    if (!ask.length) return;
    for (const u of ask) sizes[u] = 0;
    void sendInternal<Record<string, number>>({ kind: 'sizes', urls: ask }).then((r) => {
      if (!r || !host.isConnected || sending) return;
      Object.assign(sizes, r);
      drawBar();
    });
  };

  const end = () => {
    removeEventListener('scroll', drawRings, true);
    removeEventListener('resize', drawRings);
    removeEventListener('keydown', onKey, true);
    host.remove();
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key !== 'Escape') return;
    e.preventDefault();
    e.stopImmediatePropagation();
    end();
  };

  sheet.addEventListener('pointerdown', (e) => {
    if (e.button !== 0 || sending) return;
    sheet.setPointerCapture(e.pointerId);
    line = [{ x: e.clientX, y: e.clientY }];
    before = new Set(picked);
    empty = false;
  });
  sheet.addEventListener('pointermove', (e) => {
    if (!line) return;
    line.push({ x: e.clientX, y: e.clientY });
    ink.setAttribute('d', `M${line.map((p) => `${p.x} ${p.y}`).join('L')}Z`);
    if (isClick(line)) return;
    picked.clear();
    before.forEach((img) => picked.add(img));
    for (const { img, box } of visible()) {
      if (inside({ x: box.left + box.width / 2, y: box.top + box.height / 2 }, line) && urlOf(img)) picked.add(img);
    }
    drawRings();
  });
  const finish = (e: PointerEvent) => {
    if (!line) return;
    if (isClick(line)) {
      // The smallest picture under the pointer: one lying on a larger one (a cover on a banner).
      const hit = visible()
        .filter(({ box }) => e.clientX >= box.left && e.clientX <= box.right && e.clientY >= box.top && e.clientY <= box.bottom)
        .sort((a, b) => a.box.width * a.box.height - b.box.width * b.box.height)[0];
      if (hit && !picked.delete(hit.img) && urlOf(hit.img)) picked.add(hit.img);
    } else empty = picked.size === 0;
    line = null;
    ink.setAttribute('d', '');
    drawRings();
    drawBar();
    askSizes();
  };
  sheet.addEventListener('pointerup', finish);
  sheet.addEventListener('pointercancel', finish);

  place.addEventListener('change', (e) => {
    zip = (e.target as HTMLInputElement).checked;
  });
  place.addEventListener('click', (e) => {
    const act = (e.target as Element).closest<HTMLElement>('[data-act]')?.dataset.act;
    // The user's own clicks only: the page can reach this button from script.
    if (!e.isTrusted || !act) return;
    if (act === 'cancel') return end();
    const items: PickedItem[] = list().map((url) => ({ url, kind: 'image' }));
    if (!items.length || sending) return;
    sending = true;
    const status = place.querySelector('.tx b')!;
    status.textContent = t('sending');
    void sendInternal<ActionResult>({ kind: 'getPicked', items, start: 'now', ...(zip && items.length > 1 ? { zip: true } : {}) }).then((r) => {
      if (r?.ok) {
        status.textContent = items.length === 1 ? t('sentOne') : t('sentMany', String(items.length));
        setTimeout(end, 1500);
        return;
      }
      sending = false;
      drawBar();
      place.querySelector('.tx b')!.textContent = r?.error ?? t('couldNotReachPrism');
    });
  });
  host.addEventListener('prism-lasso-end', end);
  addEventListener('scroll', drawRings, true);
  addEventListener('resize', drawRings);
  addEventListener('keydown', onKey, true);
  drawBar();
}

void api.storage.local
  .get(STATE_KEY)
  .then((r) => normalizeState(r[STATE_KEY]))
  .then((st) => start(st.language, !!st.features?.includes('picked')))
  .catch(() => start(undefined, false));
