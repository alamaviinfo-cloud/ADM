/**
 * "The right file" ("Doğru dosya"): a small card on pages that offer a file for each kind of
 * computer. Reads the page's own links; downloads nothing until it's asked to. The same card
 * offers a PDF open in the tab, in the browser's viewer or the site's own: no download starts there
 * for the capture to take. And the book a page is about, in the formats the page has.
 */
import { sendInternal } from '../shared/api';
import { badge, dropSvg } from '../shared/drop';
import { isRtl, t } from '../shared/i18n';
import { icons } from '../shared/icons';
import { humanSize } from '../shared/media';
import type { ActionResult } from '../shared/messages';
import { type Machine, type RightFile, type System, machineOf, rightFile } from '../shared/right-file';
import { type Work, formatLabel, savedName, subject } from '../shared/page-files';
import { readLinks } from '../shared/read-links';
import { type ShownFile, shownFile } from '../shared/shown-file';
import { CARD_CSS, esc } from './card';

const FIRST_LOOK = 400;
/** How often the address and the number of links are compared; the links are read again only when one changed. */
const WATCH_MS = 1200;
const MAX_LINKS = 4000;
/** The card over an open file steps back to its drop, so it doesn't stand on the text being read. */
const SAY_MS = 8000;
const STEP_BACK_MS = 9000;

const CSS = `${CARD_CSS}
.card { position: fixed; right: 20px; bottom: 20px; width: min(372px, calc(100vw - 24px)); flex-direction: column; align-items: stretch; gap: 11px; animation: in .22s ease-out; }
@keyframes in { from { opacity: 0; transform: translateY(12px); } to { opacity: 1; transform: none; } }
.line { display: flex; align-items: center; gap: 12px; padding-inline-end: 22px; }
.name { white-space: nowrap; }
.note { color: #465a6d; }
.actions { display: flex; gap: 8px; }
.actions .primary { flex: 1; }
.x { position: absolute; top: 11px; inset-inline-end: 11px; display: grid; place-items: center; width: 26px; height: 26px; padding: 0; border: 0; border-radius: 50%; background: none; color: #465a6d; }
.x:hover { background: #e3effd; }
.others { display: flex; flex-direction: column; max-height: 188px; overflow: auto; margin: 0 -4px; }
.other { display: flex; justify-content: space-between; gap: 10px; padding: 8px 10px; border: 0; border-radius: 12px; background: none; text-align: start; }
.other:hover { background: #e3effd; }
.other span:first-child { overflow: hidden; text-overflow: ellipsis; white-space: nowrap; font-weight: 600; }
.other span:last-child { flex: none; color: #465a6d; }
.mini { position: fixed; right: 20px; bottom: 20px; padding: 0; border: 0; border-radius: 50%; background: none; box-shadow: 0 6px 18px rgba(20, 50, 90, .28); }
[hidden] { display: none !important; }
@media (prefers-reduced-motion: reduce) { .card { animation: none; } }
`;

const HIDE = (): string =>
  `<button class="x" type="button" data-act="hide" aria-label="${t('hideThis')}" title="${t('hideThis')}">${icons.close(13)}</button>`;

const MINI = (drop: string): string =>
  `<button class="mini" type="button" data-act="open" hidden aria-label="${t('downloadWithPrism')}" title="${t('downloadWithPrism')}">${drop}</button>`;

const NAMES: Record<System, string> = { mac: 'macOS', windows: 'Windows', linux: 'Linux', android: 'Android' };

interface Hints {
  platform?: string;
  architecture?: string;
  bitness?: string;
}

async function thisMachine(): Promise<Machine | undefined> {
  const data = (navigator as unknown as { userAgentData?: { getHighEntropyValues(k: string[]): Promise<Hints> } }).userAgentData;
  const hints = await data?.getHighEntropyValues(['architecture', 'bitness']).catch(() => undefined);
  return machineOf(navigator.userAgent, hints);
}

export class FileHelper {
  private on = false;
  private host: HTMLElement | null = null;
  private timer: ReturnType<typeof setTimeout> | undefined;
  /** Links on the page when they were last read. */
  private links = -1;
  private watch: ReturnType<typeof setInterval> | undefined;
  private page = '';
  /** Whether the background was asked which PDF this page shows. */
  private asked = false;
  /** Hidden by the user: stays away until the page is loaded again. */
  private readonly hidden = new Set<string>();
  private machine: Promise<Machine | undefined> | undefined;

  setEnabled(on: boolean): void {
    if (on === this.on) return;
    this.on = on;
    clearInterval(this.watch);
    if (!on) return this.leave();
    this.look();
    // GitHub changes its view without loading a page, and fills in a release's files once they are
    // scrolled to.
    this.watch = setInterval(() => {
      if (document.hidden) return;
      if (this.address() !== this.page) this.look();
      else if (!this.host && document.links.length !== this.links) void this.scan();
    }, WATCH_MS);
  }

  private address = (): string => location.href.replace(/#.*$/, '');

  /** A word about a file that was sent, in the card's place. */
  say(title: string, text: string): void {
    if (!this.on) return;
    this.leave();
    this.place(
      `<section class="card" role="status" aria-label="ADM">
      <div class="line">${dropSvg(0.56, badge(icons.file(17)))}<div class="tx"><b>${esc(title)}</b><span class="name" style="white-space:normal">${esc(text)}</span></div></div>
      ${HIDE()}</section>`,
      () => {},
    );
    this.timer = setTimeout(() => this.leave(), SAY_MS);
  }

  private leave(): void {
    clearTimeout(this.timer);
    this.host?.remove();
    this.host = null;
  }

  /** The page began to load a PDF. */
  fileHeard(): void {
    this.asked = false;
    if (this.on && !this.host) void this.scan();
  }

  private look(): void {
    this.leave();
    this.asked = false;
    this.page = this.address();
    this.timer = setTimeout(() => void this.scan(), FIRST_LOOK);
  }

  private async scan(): Promise<void> {
    this.links = document.links.length;
    if (!this.on || this.host || this.hidden.has(this.page) || document.links.length > MAX_LINKS) return;
    const shown = shownFile(document.contentType, location.href);
    if (shown) return this.showOpen(shown, document.referrer);
    const page = this.page;
    if (!this.asked) {
      this.asked = true;
      const open = await sendInternal<ShownFile>({ kind: 'openFile' });
      if (!this.on || this.host || page !== this.address()) return;
      if (open?.url) return this.showOpen(open);
    }
    const urls = Array.from(document.links, (a) => a.href);
    // The machine is asked for only on a page where it matters.
    const probe = (['mac', 'windows', 'linux'] as const).some((system) => rightFile(urls, { system }));
    const m = probe ? await (this.machine ??= thisMachine()) : undefined;
    if (!this.on || this.host || page !== this.address()) return;
    const right = m && rightFile(urls, m);
    if (right) return this.show(right);
    const book = subject(readLinks());
    if (book) this.showBook(book);
  }

  /** Puts the card on the page; `act` gets the clicks on its buttons. */
  private place(html: string, act: (root: ShadowRoot, el: HTMLElement) => void): ShadowRoot {
    const host = document.createElement('div');
    host.setAttribute('data-adm-file', '');
    host.style.cssText = 'position:fixed;z-index:2147483646;';
    // `all: initial` leaves the page's direction in place: on a page in Arabic script names came out turned.
    host.dir = isRtl() ? 'rtl' : 'ltr';
    const root = host.attachShadow({ mode: 'open' });
    root.innerHTML = `<style>${CSS}</style>${html}`;
    root.addEventListener('click', (e) => {
      const el = (e.target as Element).closest<HTMLElement>('button');
      // The user's own clicks only: the page can reach these buttons from script.
      if (!e.isTrusted || !el) return;
      if (el.dataset.act === 'hide') {
        this.hidden.add(this.page);
        this.leave();
      } else act(root, el);
    });
    this.host = host;
    document.documentElement.append(host);
    return root;
  }

  /** A PDF open in the tab. `from`: the page that led to it, when the tab is the file itself. */
  private showOpen(file: ShownFile, from?: string): void {
    clearTimeout(this.timer);
    const drop = () => dropSvg(0.56, badge(icons.file(17)));
    let fold = (_small: boolean): void => {};
    const root = this.place(
      `<section class="card" role="complementary" aria-label="ADM">
      <div class="line">${drop()}<div class="tx"><b>${t('pdfOpen')}</b><span class="name" title="${esc(file.url)}"><bdi>${esc(file.name)}</bdi></span></div></div>
      <div class="note" role="status" hidden></div>
      <div class="actions"><button class="b primary" type="button" data-act="get">${t('downloadWithPrism')}</button></div>
      ${HIDE()}</section>${MINI(drop())}`,
      (_, el) => {
        if (el.dataset.act === 'open') fold(false);
        else if (el.dataset.act === 'get') {
          clearTimeout(this.timer);
          void this.get(root, file.url, from);
        }
      },
    );
    fold = this.stepBack(root);
    this.size(root, file.url, file.size);
  }

  /** The card gives way to its drop after a while. Returns what folds and unfolds it. */
  private stepBack(root: ShadowRoot): (small: boolean) => void {
    const card = root.querySelector<HTMLElement>('.card')!;
    const mini = root.querySelector<HTMLElement>('.mini')!;
    const later = () => {
      clearTimeout(this.timer);
      this.timer = setTimeout(() => (card.matches(':hover, :focus-within') ? later() : fold(true)), STEP_BACK_MS);
    };
    const fold = (small: boolean): void => {
      card.hidden = small;
      mini.hidden = !small;
      if (!small) later();
    };
    later();
    return fold;
  }

  /** Tells the file's size, once it's known, where nothing else is said. */
  private size(root: ShadowRoot, url: string, known?: number): void {
    const tell = (bytes: number | undefined) => {
      const size = humanSize(bytes);
      const note = root.querySelector<HTMLElement>('.note')!;
      if (!size || note.textContent) return;
      note.textContent = size;
      note.hidden = false;
    };
    if (known) tell(known);
    else void sendInternal<Record<string, number>>({ kind: 'sizes', urls: [url] }).then((sizes) => tell(sizes?.[url]));
  }

  /** The book this page is about. */
  private showBook(book: Work): void {
    clearTimeout(this.timer);
    const files = book.files;
    const drop = () => dropSvg(0.56, badge(icons.book(17)));
    let fold = (_small: boolean): void => {};
    const root = this.place(
      `<section class="card" role="complementary" aria-label="ADM">
      <div class="line">${drop()}<div class="tx"><b>${t(book.paper ? 'getPaper' : 'getBook')}</b><span class="name" title="${esc(book.title)}"><bdi>${esc(book.title)}</bdi></span></div></div>
      <div class="note" role="status" hidden></div>
      <div class="others" hidden></div>
      <div class="actions"><button class="b primary" type="button" data-get="0">${t('download')} · ${esc(files[0]!.ext)}</button>${files.length > 1 ? `<button class="b" type="button" data-act="others" aria-expanded="false">${t('formatsMany', String(files.length))}</button>` : ''}</div>
      ${HIDE()}</section>${MINI(drop())}`,
      (r, el) => {
        if (el.dataset.act === 'open') fold(false);
        else if (el.dataset.act === 'others') this.others(r, el, files.map((f) => ({ name: f.name, note: formatLabel(f, files) })));
        else if (el.dataset.get) {
          clearTimeout(this.timer);
          const f = files[Number(el.dataset.get)]!;
          void this.get(r, f.url, undefined, savedName(f, book.title));
        }
      },
    );
    fold = this.stepBack(root);
    if (files.length === 1) this.size(root, files[0]!.url);
  }

  private show(right: RightFile): void {
    const { file, all, unsure } = right;
    const title = { mac: t('fileForMac'), windows: t('fileForWindows'), linux: t('fileForLinux'), android: t('fileForAndroid') }[file.system];
    this.place(
      `<section class="card" role="complementary" aria-label="ADM">
      <div class="line">${dropSvg(0.56, badge(icons.file(17)))}<div class="tx"><b>${title}</b><span class="name" title="${esc(file.url)}"><bdi>${esc(file.name)}</bdi></span></div></div>
      <div class="note" role="status">${unsure ? t('fileChipUnsure') : t('fileOutOf', String(all.length))}</div>
      <div class="others" hidden></div>
      <div class="actions"><button class="b primary" type="button" data-get="0">${t('download')}</button><button class="b" type="button" data-act="others" aria-expanded="false">${t('chooseOther')}</button></div>
      ${HIDE()}</section>`,
      (root, el) => {
        if (el.dataset.act === 'others') this.others(root, el, all.map((i) => ({ name: i.name, note: NAMES[i.system] })));
        else if (el.dataset.get) void this.get(root, all[Number(el.dataset.get)]!.url);
      },
    );
  }

  private others(root: ShadowRoot, button: HTMLElement, all: Array<{ name: string; note: string }>): void {
    const box = root.querySelector<HTMLElement>('.others')!;
    box.hidden = !box.hidden;
    button.setAttribute('aria-expanded', String(!box.hidden));
    box.innerHTML = all
      .map((i, n) => (n ? `<button class="other" type="button" data-get="${n}" title="${esc(i.name)}"><span>${esc(i.name)}</span><span>${esc(i.note)}</span></button>` : ''))
      .join('');
  }

  /** `from`: the page that led here, when this isn't it (`''`: not known). */
  private async get(root: ShadowRoot, url: string, from?: string, filename?: string): Promise<void> {
    const note = root.querySelector<HTMLElement>('.note')!;
    note.hidden = false;
    note.textContent = t('sending');
    const r = await sendInternal<ActionResult>({ kind: 'getFile', url, ...(from === undefined ? {} : { from }), ...(filename ? { filename } : {}) });
    note.textContent = r?.ok ? t('sentToPrism') : (r?.error ?? t('couldNotReachPrism'));
    if (!r?.ok) return;
    this.hidden.add(this.page);
    setTimeout(() => this.leave(), 1800);
  }
}
