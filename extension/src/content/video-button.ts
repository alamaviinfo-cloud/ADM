import { getLanguage, isRtl, percent, t } from '../shared/i18n';
/**
 * The drop shown over videos on hover (Shadow DOM isolated). Pointing at it fans out what it can
 * do at once: best quality, sound only, with subtitles, a part of it. Clicking it lists every
 * quality: app-resolved formats (probeVideo) on known video sites, sniffed streams elsewhere.
 * It fills while its video downloads, and knows one that is on the disk already.
 */
import { sendInternal } from '../shared/api';
import { type ButtonSpot, areaOn, clampToViewport, placeAt, sameSpot, spotAt } from '../shared/button-position';
import { badge, dropSvg, num, setLevel } from '../shared/drop';
import { admMark, icons } from '../shared/icons';
import { clock } from '../shared/time';
import { type DropState, dropStateOf } from './drop-state';
import { type ElementSource, elementSources, linkedinCommentaryPath, linkedinPostPath, postUrl } from '../shared/media';
import { isVideoSite } from '../shared/rules';
import { bestTitle } from '../shared/titles';
import type { ActionResult, Glance, VideoOption, VideoOptionsResult } from '../shared/messages';
import type { DownloadBrief, VideoButtonStyle, VideoPart } from '../shared/protocol';
import { FullscreenState } from './fullscreen';
import { VIDEO_BUTTON_CSS } from './styles';

const MIN_W = 200;
const MIN_H = 120;
const HIDE_DELAY = 900;
/** The petals stay this long after the pointer left them: the way between two goes over the video. */
const PETALS_LINGER = 380;
const PETALS_WIDTH = 330;
const PETALS_HEIGHT = 260;
/** How often a running download's progress is asked for, while the drop shows. */
const POLL_MS = 1000;
/** Pointer travel in px before a press on the button becomes a move instead of a click. */
const DRAG_SLOP = 4;
const IS_YOUTUBE = /(^|\.)youtube(-nocookie)?\.com$/.test(location.hostname);

/** yt-dlp's title unless it is only "Facebook video #<id>" or the like (#321), else the page's. */
function titleOf(res: VideoOptionsResult | undefined, pageTitle: string): string {
  return bestTitle(res?.title, pageTitle) || res?.title || pageTitle;
}

function esc(s: string): string {
  return s.replace(/[&<>"']/g, (c) => ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' })[c]!);
}

/** The element whose box the pill attaches to (YouTube: the player, not the raw <video>). */
function targetOf(v: HTMLVideoElement): Element | null {
  if (IS_YOUTUBE) {
    // Only the main/Shorts players — not the muted hover previews on feeds.
    return v.closest('#movie_player, #shorts-player, ytd-reel-video-renderer .html5-video-player') ?? null;
  }
  return v;
}

function eligible(v: HTMLVideoElement, r: DOMRect): boolean {
  if (r.width < MIN_W || r.height < MIN_H) return false;
  // Small muted autoplay loops without controls are decorative/ads.
  if (v.muted && v.autoplay && v.loop && !v.controls && (r.width < 400 || r.height < 225)) return false;
  // A video the page hides (display, visibility or opacity) but keeps in its layout, like the
  // players Telegram Web keeps behind its chat (#66). Browsers without checkVisibility skip this.
  const visible = (v as { checkVisibility?: (o: object) => boolean }).checkVisibility;
  if (visible && !visible.call(v, { opacityProperty: true, visibilityProperty: true })) return false;
  return true;
}

/** `closest()` that also climbs out of (open) shadow roots. */
function composedClosest(el: Element, selector: string): Element | null {
  for (let n: Element | null = el; n; ) {
    const hit = n.closest(selector);
    if (hit) return hit;
    const root = n.getRootNode();
    n = root instanceof ShadowRoot ? root.host : null;
  }
  return null;
}

/**
 * On a feed, profile or listing (X, Instagram, Facebook, Reddit, TikTok…) the post the video
 * belongs to: the first single-post link of its <article>, so the app reads that post and not the
 * page. Undefined when the page itself is the post, or the video isn't inside a post.
 */
function postUrlOf(v: HTMLVideoElement, pageUrl: string): string | undefined {
  if (postUrl(pageUrl, pageUrl)) return undefined;
  // A grid tile that links to its post (Instagram Explore, profile grids).
  const tile = postUrl((composedClosest(v, 'a[href]') as HTMLAnchorElement | null)?.href, pageUrl);
  if (tile) return tile;
  // LinkedIn: feed posts carry their id in attributes (data-urn, data-id, composite ids), not
  // a link to themselves. The nearest container with one is the post (for a reshare: the
  // original); stop before a container that holds another video (that's the feed around it).
  if (/(^|\.)linkedin\.com$/.test(location.hostname)) {
    for (let n: Element | null = v, i = 0; n && i < 30; i++) {
      if (n !== v && n.querySelectorAll('video').length > 1) break;
      const path = linkedinPostPath([...n.attributes].map((a) => a.value));
      if (path) return postUrl(path, pageUrl);
      const root = n.getRootNode();
      n = n.parentElement ?? (root instanceof ShadowRoot ? root.host : null);
    }
    const path = linkedinCardPost(v);
    if (path) return postUrl(path, pageUrl);
  }
  const post = composedClosest(v, 'article, [role="article"], shreddit-post');
  if (!post) return undefined;
  const links = [post.getAttribute('permalink'), ...[...post.querySelectorAll<HTMLAnchorElement>('a[href]')].map((a) => a.href)];
  for (const href of links) {
    const u = postUrl(href, pageUrl);
    if (u) return u;
  }
  return undefined;
}

/**
 * LinkedIn's newer UI: no link or id around the video; the post's text block next to it (not
 * above it) carries the id in its `componentkey`. Only within the post's card (`role=listitem`):
 * the list around it holds the neighbouring posts. Several ids in the card (a repost with its
 * own text): the one closest to the video. Without a card, the nearest container with exactly
 * one id, and not past one that holds another video.
 */
function linkedinCardPost(v: HTMLVideoElement): string | undefined {
  const keyed = (scope: Element) =>
    [...scope.querySelectorAll('[componentkey*="Urn("]')]
      .map((el) => ({ el, path: linkedinCommentaryPath(el.getAttribute('componentkey')) }))
      .filter((k): k is { el: Element; path: string } => !!k.path);
  const card = composedClosest(v, '[role="listitem"]');
  if (card) {
    const keys = keyed(card);
    if (keys.length < 2) return keys[0]?.path;
    const up: Element[] = [];
    for (let n: Element | null = v; n && n !== card.parentElement; n = n.parentElement) up.push(n);
    const depth = (el: Element) => {
      for (let n: Element | null = el; n; n = n.parentElement) {
        const i = up.indexOf(n);
        if (i >= 0) return i;
      }
      return up.length;
    };
    return keys.reduce((best, k) => (depth(k.el) < depth(best.el) ? k : best)).path;
  }
  for (let n = v.parentElement, i = 0; n && i < 30; n = n.parentElement, i++) {
    if (n.querySelectorAll('video').length > 1) return undefined;
    const keys = keyed(n);
    if (keys.length) return keys.length === 1 ? keys[0]?.path : undefined;
  }
  return undefined;
}

function inside(r: DOMRect, x: number, y: number, pad = 0): boolean {
  return x >= r.left - pad && x <= r.right + pad && y >= r.top - pad && y <= r.bottom + pad;
}

function videoIdentity(v: HTMLVideoElement): string | undefined {
  const page = location.href;
  const post = postUrlOf(v, page) ?? postUrl(page, page);
  if (post) return `post:${post}`;
  const source = v.getAttribute('src') ? v.src : v.currentSrc;
  return source ? `source:${source}` : undefined;
}

/** Where Facebook and Douyin put a post's text (#321): their tabs are titled after the site. */
const POST_TEXT: Array<[RegExp, string]> = [
  [/(^|\.)facebook\.com$/, '[data-ad-preview="message"], [data-ad-comet-preview="message"], [data-ad-rendering-role="story_message"]'],
  [/(^|\.)douyin\.com$/, '[data-e2e="video-desc"], [data-e2e="detail-video-info"] h1'],
];
const POST_TEXT_HERE = POST_TEXT.find(([host]) => host.test(location.hostname))?.[1];

/** The text of the post `v` is in, on the sites above: the nearest one, never the feed's next post. */
function postText(v: HTMLVideoElement): string | undefined {
  if (!POST_TEXT_HERE) return undefined;
  let n: Element | null = v.parentElement;
  for (let depth = 0; n && depth < 30 && n !== document.body && n.getAttribute('role') !== 'feed'; depth++, n = n.parentElement) {
    const hit = n.querySelector<HTMLElement>(POST_TEXT_HERE);
    if (hit) return hit.innerText || hit.textContent || undefined;
  }
  return undefined;
}

export class VideoButton {
  private host: HTMLDivElement | null = null;
  private wrap!: HTMLDivElement;
  private controls!: HTMLDivElement;
  private pill!: HTMLButtonElement;
  private menu!: HTMLDivElement;
  private videos = new Set<HTMLVideoElement>();
  /** Videos currently intersecting the viewport (only these are hit-tested). */
  private visible = new Set<HTMLVideoElement>();
  private io: IntersectionObserver | null = null;
  private current: HTMLVideoElement | null = null;
  private currentIdentity: string | undefined;
  private readonly dismissedVideos = new Set<string>();
  private readonly dismissedPlayers = new WeakSet<HTMLVideoElement>();
  private readonly fullscreen = new FullscreenState(() => {
    if (this.fullscreen.active) this.hide(true);
  });
  private hideTimer: ReturnType<typeof setTimeout> | undefined;
  /** Takes the button out of the page once it has faded out (#369). */
  private detachTimer: ReturnType<typeof setTimeout> | undefined;
  /** Follows the player while the button shows: theater / cinema mode, a resized window. */
  private resize: ResizeObserver | null = null;
  private rafPending = false;
  private lastX = -1;
  private lastY = -1;
  private overUi = false;
  private menuOpen = false;
  private menuSession = 0;
  private contextOnly = false;
  private enabled = false;
  private compact = false;
  private videoSites: string[] = [];
  private observer: MutationObserver | null = null;
  private cache = new Map<string, { at: number; res: Promise<VideoOptionsResult | undefined> }>();
  private scanQueued = false;
  /** The video under the last right-click (for the context menu's "Download with Prism"). */
  private contextVideo: { v: HTMLVideoElement; at: number } | null = null;
  /** "Let me move the video button" (#366, off by default). */
  private movable = false;
  /** Where the user put the button on this site; null = the usual place. */
  private spot: ButtonSpot | null = null;
  private drag: { id: number; px: number; py: number; x: number; y: number; moved: boolean } | null = null;
  private dragging = false;
  private suppressClick = false;
  /** Where `position()` last put the button (viewport px): where a move starts. */
  private placed = { x: 0, y: 0 };
  private moved: ((spot: ButtonSpot) => void) | null = null;
  private petals!: HTMLDivElement;
  private petalsTimer: ReturnType<typeof setTimeout> | undefined;
  /** What the hovered video offers without reading anything (`glance`). */
  private seen: Glance | undefined;
  private drop: DropState = { kind: 'ready', level: 0 };
  /** Addresses sent to the app from this page, by the video they belong to: their progress shows. */
  private readonly sent = new Map<string, string[]>();
  private pollTimer: ReturnType<typeof setInterval> | undefined;
  private wordTimer: ReturnType<typeof setTimeout> | undefined;

  setVideoSites(sites: string[]): void {
    this.videoSites = sites;
  }

  /** The "Download" pill, or a small round Prism button that covers less of the video (#215). */
  setStyle(style: VideoButtonStyle): void {
    this.compact = style === 'compact';
    this.wrap?.classList.toggle('compact', this.compact);
  }

  /**
   * "Let me move the video button" and this site's stored place. Off: no grip, a press is a plain
   * click, the button stays where it always was.
   */
  setMovable(on: boolean, spot: ButtonSpot | null): void {
    if (!on) this.cancelDrag();
    const was = this.movable;
    this.movable = on;
    this.wrap?.classList.toggle('movable', on);
    // While the user is moving it, a stored place (another tab of the site) mustn't pull it away.
    const next = on ? spot : null;
    if (this.dragging || (was === on && sameSpot(next, this.spot))) return;
    this.spot = next;
    if (this.current) this.position();
  }

  /** Called with the new place each time the user has moved the button. */
  onMoved(cb: (spot: ButtonSpot) => void): void {
    this.moved = cb;
  }

  refreshLanguage(): void {
    if (!this.wrap || !this.pill) return;
    this.wrap.lang = getLanguage();
    this.wrap.dir = isRtl() ? 'rtl' : 'ltr';
    const dl = t('downloadThisVideo');
    this.pill.setAttribute('aria-label', dl);
    this.pill.title = dl;
    if (this.current) this.draw();
    const dismiss = this.wrap.querySelector<HTMLButtonElement>('.dismiss');
    if (dismiss) {
      dismiss.setAttribute('aria-label', t('hidePrismForVideo'));
      dismiss.title = t('hidePrismUntilReload');
    }
    const grip = this.wrap.querySelector<HTMLElement>('.grip');
    if (grip) grip.title = t('dragToMove');
  }

  setEnabled(on: boolean): void {
    if (on === this.enabled) return;
    this.enabled = on;
    if (on) this.start();
    else this.stop();
  }

  private start(): void {
    this.io = new IntersectionObserver((entries) => {
      for (const e of entries) {
        const v = e.target as HTMLVideoElement;
        if (e.isIntersecting) this.visible.add(v);
        else this.visible.delete(v);
      }
    });
    this.scan(document);
    this.observer = new MutationObserver((records) => {
      for (const r of records) {
        for (const n of r.addedNodes) {
          if (n.nodeType === 1 && ((n as Element).tagName === 'VIDEO' || (n as Element).firstElementChild)) {
            this.queueScan();
            return;
          }
        }
      }
    });
    this.observer.observe(document.documentElement, { childList: true, subtree: true });
    window.addEventListener('pointermove', this.onMove, { capture: true, passive: true });
    window.addEventListener('scroll', this.onScroll, { capture: true, passive: true });
    window.addEventListener('resize', this.onScroll, { passive: true });
    this.fullscreen.start();
    document.addEventListener('pointerdown', this.onDocDown, true);
    document.addEventListener('keydown', this.onKey, true);
    document.addEventListener('contextmenu', this.onContextMenu, true);
    // SPA navigation (YouTube fires yt-navigate-finish; others: history/navigation API).
    document.addEventListener('yt-navigate-finish', this.onNavigate);
    window.addEventListener('popstate', this.onNavigate);
    const nav = (window as unknown as { navigation?: EventTarget }).navigation;
    nav?.addEventListener('navigatesuccess', this.onNavigate);
  }

  private stop(): void {
    this.observer?.disconnect();
    this.observer = null;
    this.io?.disconnect();
    this.io = null;
    this.visible.clear();
    window.removeEventListener('pointermove', this.onMove, true);
    window.removeEventListener('scroll', this.onScroll, true);
    window.removeEventListener('resize', this.onScroll);
    this.fullscreen.stop();
    document.removeEventListener('pointerdown', this.onDocDown, true);
    document.removeEventListener('keydown', this.onKey, true);
    document.removeEventListener('contextmenu', this.onContextMenu, true);
    document.removeEventListener('yt-navigate-finish', this.onNavigate);
    window.removeEventListener('popstate', this.onNavigate);
    const nav = (window as unknown as { navigation?: EventTarget }).navigation;
    nav?.removeEventListener('navigatesuccess', this.onNavigate);
    this.hide(true);
    clearTimeout(this.detachTimer);
    this.resize?.disconnect();
    this.resize = null;
    this.host?.remove();
    this.host = null;
    this.videos.clear();
  }

  private queueScan(): void {
    if (this.scanQueued) return;
    this.scanQueued = true;
    requestAnimationFrame(() => {
      this.scanQueued = false;
      if (this.enabled) this.scan(document);
    });
  }

  private scan(root: ParentNode): void {
    root.querySelectorAll('video').forEach((v) => {
      if (this.videos.has(v)) return;
      this.videos.add(v);
      this.io?.observe(v);
    });
    for (const v of this.videos) {
      if (v.isConnected) continue;
      this.videos.delete(v);
      this.visible.delete(v);
      this.io?.unobserve(v);
    }
  }

  // ---- DOM -----------------------------------------------------------------

  private ensureHost(): void {
    if (this.host) return;
    const host = document.createElement('div');
    host.setAttribute('data-adm-video-button', '');
    const st = host.style;
    st.setProperty('all', 'initial', 'important');
    st.setProperty('position', 'fixed', 'important');
    st.setProperty('top', '0', 'important');
    st.setProperty('left', '0', 'important');
    st.setProperty('width', '0', 'important');
    st.setProperty('height', '0', 'important');
    st.setProperty('z-index', '2147483647', 'important');
    st.setProperty('pointer-events', 'none', 'important');
    const root = host.attachShadow({ mode: 'open' });
    try {
      const sheet = new CSSStyleSheet();
      sheet.replaceSync(VIDEO_BUTTON_CSS);
      root.adoptedStyleSheets = [sheet];
    } catch {
      const style = document.createElement('style');
      style.textContent = VIDEO_BUTTON_CSS;
      root.append(style);
    }
    this.wrap = document.createElement('div');
    this.wrap.className = this.compact ? 'wrap compact' : 'wrap';
    this.wrap.classList.toggle('movable', this.movable);
    this.wrap.lang = getLanguage();
    this.wrap.dir = isRtl() ? 'rtl' : 'ltr';
    this.wrap.inert = true;
    // Arrows on "Take a part"'s sliders aren't the player's seeking.
    this.wrap.addEventListener('keydown', (e) => {
      if (e.target instanceof HTMLInputElement && e.key !== 'Escape') e.stopPropagation();
    });
    this.wrap.innerHTML = `
      <div class="controls">
        <span class="grip glass" aria-hidden="true" title="${t('dragToMove')}"></span>
        <button class="pill" type="button" aria-haspopup="menu" aria-expanded="false" aria-label="${t('downloadThisVideo')}" title="${t('downloadThisVideo')}">
          <span class="face">${dropSvg(0)}</span>
        </button>
        <span class="label" role="status"></span>
        <button class="dismiss glass" type="button" aria-label="${t('hidePrismForVideo')}" title="${t('hidePrismUntilReload')}">
          ${icons.close(16)}
        </button>
      </div>
      <div class="petals" role="menu"></div>
      <div class="menu glass" role="menu"></div>`;
    root.append(this.wrap);
    this.controls = this.wrap.querySelector('.controls')!;
    this.pill = this.wrap.querySelector('.pill')!;
    this.menu = this.wrap.querySelector('.menu')!;
    this.petals = this.wrap.querySelector('.petals')!;
    this.pill.addEventListener('pointerenter', (e) => {
      if (e.isTrusted && !this.dragging && !this.drag) this.openPetals();
    });
    this.petals.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      const id = (e.target as Element).closest<HTMLElement>('.petal')?.dataset.id;
      // The user's own clicks only, as for the drop itself.
      if (e.isTrusted && id) this.petal(id);
    });
    // Only the user's own clicks (isTrusted): the shadow root is open, and a page script must not
    // open the menu or start a download with the page's cookies through synthetic events.
    this.pill.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (!e.isTrusted) return;
      void this.toggleMenu();
    });
    this.wrap.querySelector('.dismiss')!.addEventListener('click', (e) => {
      e.preventDefault();
      e.stopPropagation();
      if (!e.isTrusted || !this.current) return;
      if (this.currentIdentity) this.dismissedVideos.add(this.currentIdentity);
      else this.dismissedPlayers.add(this.current);
      this.hide(true);
    });
    // The click that ends a move belongs to the move: it neither opens the menu nor dismisses.
    this.controls.addEventListener(
      'click',
      (e) => {
        if (!this.suppressClick) return;
        this.suppressClick = false;
        e.preventDefault();
        e.stopPropagation();
      },
      true,
    );
    this.controls.addEventListener('pointerdown', this.onDragStart);
    this.controls.addEventListener('lostpointercapture', this.onDragEnd);
    for (const el of [this.controls, this.menu, this.petals]) {
      el.addEventListener('pointerenter', () => {
        this.overUi = true;
        clearTimeout(this.petalsTimer);
        clearTimeout(this.hideTimer);
        this.hideTimer = undefined;
      });
      el.addEventListener('pointerleave', () => {
        this.overUi = false;
        this.petalsTimer = setTimeout(() => this.closePetals(), PETALS_LINGER);
        this.scheduleHide();
      });
    }
    this.host = host;
  }

  /**
   * The button is in the page only while it shows (#369): Chromium can keep a video in the GPU's
   * overlay (RTX Video Super Resolution and HDR need it) when what is drawn over it is plain, and
   * a page with nothing of Prism's in it leaves no doubt.
   */
  private attach(): void {
    clearTimeout(this.detachTimer);
    this.detachTimer = undefined;
    if (this.host && !this.host.isConnected) document.documentElement.append(this.host);
  }

  private detachSoon(): void {
    clearTimeout(this.detachTimer);
    this.detachTimer = setTimeout(() => {
      this.detachTimer = undefined;
      if (!this.current) this.host?.remove();
    }, 250);
  }

  // ---- moving (#366) --------------------------------------------------------------

  private onDragStart = (e: PointerEvent): void => {
    // isTrusted: a page script must not move the button.
    if (!this.movable || !e.isTrusted || !e.isPrimary || e.button !== 0 || !this.current || this.drag) return;
    this.drag = { id: e.pointerId, px: e.clientX, py: e.clientY, x: this.placed.x, y: this.placed.y, moved: false };
    // On the window: a quick move leaves the button before it counts as a move (and is captured).
    window.addEventListener('pointermove', this.onDragMove, true);
    window.addEventListener('pointerup', this.onDragEnd, true);
    window.addEventListener('pointercancel', this.onDragEnd, true);
  };

  private onDragMove = (e: PointerEvent): void => {
    const d = this.drag;
    if (!e.isTrusted || !d || e.pointerId !== d.id) return;
    const mx = e.clientX - d.px;
    const my = e.clientY - d.py;
    if (!d.moved) {
      if (Math.hypot(mx, my) < DRAG_SLOP) return;
      d.moved = true;
      this.dragging = true;
      clearTimeout(this.hideTimer);
      this.hideTimer = undefined;
      this.resetMenu();
      this.wrap.classList.add('dragging');
      // Captured only once it is a move: capturing on the press would take a plain click's target.
      try {
        this.closePetals();
        this.controls.setPointerCapture(d.id);
      } catch {
        /* the pointer is gone already */
      }
    }
    this.dragTo(d.x + mx, d.y + my);
  };

  private onDragEnd = (e: PointerEvent): void => {
    const d = this.drag;
    if (!d || e.pointerId !== d.id) return;
    this.cancelDrag(false);
    if (!d.moved) return;
    this.suppressClick = true;
    setTimeout(() => {
      this.suppressClick = false;
    }, 60);
    if (this.spot) this.moved?.(this.spot);
  };

  /** Ends a move without keeping it as finished (the browser releases the capture after pointerup). */
  private cancelDrag(release = true): void {
    const d = this.drag;
    this.drag = null;
    this.dragging = false;
    this.wrap?.classList.remove('dragging');
    window.removeEventListener('pointermove', this.onDragMove, true);
    window.removeEventListener('pointerup', this.onDragEnd, true);
    window.removeEventListener('pointercancel', this.onDragEnd, true);
    if (release && d?.moved) {
      try {
        this.controls.releasePointerCapture(d.id);
      } catch {
        /* not captured any more */
      }
    }
  }

  /** Puts the button at viewport x, y, kept on its video and in the viewport. */
  private dragTo(x: number, y: number): void {
    const v = this.current;
    const target = v && targetOf(v);
    if (!target) return;
    const r = target.getBoundingClientRect();
    const pw = this.controls.offsetWidth;
    const ph = this.controls.offsetHeight;
    const vw = document.documentElement.clientWidth || innerWidth;
    const vh = document.documentElement.clientHeight || innerHeight;
    const p = clampToViewport(x, y, pw, ph, vw, vh);
    this.spot = spotAt(p.x, p.y, areaOn(r, pw, ph));
    this.position();
  }

  // ---- show / hide / position -------------------------------------------------

  private onMove = (e: PointerEvent): void => {
    if (!e.isTrusted || e.pointerType === 'touch') return;
    this.lastX = e.clientX;
    this.lastY = e.clientY;
    if (this.rafPending) return;
    this.rafPending = true;
    requestAnimationFrame(() => {
      this.rafPending = false;
      this.hitTest();
    });
  };

  private onScroll = (): void => {
    if (this.current) requestAnimationFrame(() => this.position());
  };

  private hitTest(): void {
    if (!this.enabled || this.fullscreen.active || this.menuOpen || this.overUi || this.dragging) return;
    const x = this.lastX;
    const y = this.lastY;
    let found: HTMLVideoElement | null = null;
    let identity: string | undefined;
    // Prefer the current video while the pointer is still on it.
    const ordered = this.current ? [this.current, ...this.visible] : this.visible;
    for (const v of ordered) {
      if (!v.isConnected) continue;
      const t = targetOf(v);
      if (!t) continue;
      const r = t.getBoundingClientRect();
      if (!inside(r, x, y)) continue;
      if (!eligible(v, v.getBoundingClientRect())) continue;
      const key = videoIdentity(v);
      if (this.isDismissed(v, key)) continue;
      found = v;
      identity = key;
      break;
    }
    if (found) {
      clearTimeout(this.hideTimer);
      this.hideTimer = undefined;
      if (found !== this.current || identity !== this.currentIdentity) this.show(found, identity);
    } else if (this.current) {
      this.scheduleHide();
    }
  }

  private isDismissed(v: HTMLVideoElement, key: string | undefined): boolean {
    return key ? this.dismissedVideos.has(key) : this.dismissedPlayers.has(v);
  }

  private show(v: HTMLVideoElement, identity: string | undefined): void {
    this.ensureHost();
    this.attach();
    this.current = v;
    this.currentIdentity = identity;
    this.follow(v);
    this.seen = undefined;
    this.drop = { kind: 'ready', level: 0 };
    void this.look();
    // No reading of qualities until the menu is opened: a probe carries the user's cookies to
    // yt-dlp, and a session used outside the browser while merely hovering got accounts locked.
    this.resetPill();
    this.position();
    // Prism's button may come a moment after this one (see `besidePrism`).
    setTimeout(() => this.current === v && this.position(), 250);
  }

  private scheduleHide(): void {
    if (!this.current || this.hideTimer || this.menuOpen) return;
    this.hideTimer = setTimeout(() => {
      this.hideTimer = undefined;
      if (!this.overUi && !this.menuOpen) this.hide();
    }, HIDE_DELAY);
  }

  private hide(force = false): void {
    if (!this.host) return;
    if (!force && (this.menuOpen || this.overUi)) return;
    clearTimeout(this.hideTimer);
    this.hideTimer = undefined;
    this.cancelDrag();
    this.resetMenu();
    this.closePetals();
    clearInterval(this.pollTimer);
    this.pollTimer = undefined;
    this.wrap.classList.remove('show');
    this.wrap.inert = true;
    this.current = null;
    this.currentIdentity = undefined;
    this.contextOnly = false;
    this.overUi = false;
    this.resize?.disconnect();
    this.detachSoon();
  }

  private follow(v: HTMLVideoElement): void {
    if (typeof ResizeObserver === 'undefined') return;
    this.resize ??= new ResizeObserver(() => this.position());
    this.resize.disconnect();
    const target = targetOf(v);
    if (target) this.resize.observe(target);
  }

  /** Prism's own extension puts its button in the same corner: next to it, not on top of it. */
  private besidePrism(x: number, y: number, w: number, h: number): number {
    const root = document.querySelector('[data-prism-video-button]')?.shadowRoot;
    const o = root?.querySelector('.pill')?.getBoundingClientRect();
    if (!o?.width || o.left >= x + w || o.right <= x || o.top >= y + h || o.bottom <= y) return x;
    return Math.max(8, o.left - w - 8);
  }

  private position(): void {
    const v = this.current;
    if (!v || !this.host) return;
    const t = targetOf(v);
    if (this.fullscreen.active || !v.isConnected || !t || videoIdentity(v) !== this.currentIdentity) return this.hide(true);
    const r = t.getBoundingClientRect();
    const vw = document.documentElement.clientWidth || innerWidth;
    const vh = document.documentElement.clientHeight || innerHeight;
    if (r.bottom < 40 || r.top > vh - 40 || r.right < 60 || r.left > vw - 60) {
      return this.hide(true);
    }
    const pw = this.controls.offsetWidth;
    const ph = this.controls.offsetHeight;
    let x = Math.max(8, Math.min(r.right, vw) - pw - 10);
    // Above the player's top-right edge when there is room, else just inside it. Right under the
    // page's top edge is a site's own bar (YouTube's search), which isn't room.
    let y = r.top >= Math.max(ph + 14, 84) ? r.top - ph - 6 : Math.max(r.top, 0) + 10;
    if (this.movable && this.spot) {
      const p = placeAt(this.spot, areaOn(r, pw, ph));
      ({ x, y } = clampToViewport(p.x, p.y, pw, ph, vw, vh));
    }
    x = this.besidePrism(x, y, pw, ph);
    this.placed = { x, y };
    this.wrap.style.setProperty('--x', `${x}px`);
    this.wrap.style.setProperty('--y', `${y}px`);
    const width = Math.max(0, Math.min(300, vw - 16));
    const left = Math.max(8, Math.min(x + pw - width, vw - width - 8));
    const above = y - 16;
    const below = vh - y - ph - 16;
    const openUp = below < 340 && above > below;
    this.menu.style.setProperty('--menu-x', `${left - x}px`);
    this.menu.style.setProperty('--menu-width', `${width}px`);
    this.menu.style.setProperty('--menu-height', `${Math.max(0, Math.min(340, openUp ? above : below))}px`);
    this.menu.classList.toggle('up', openUp);
    const drop = this.pill.offsetWidth || ph;
    // Not while they are open: they would turn over under the pointer when the page scrolls.
    if (!this.wrap.classList.contains('open')) {
      this.wrap.classList.toggle('up', vh - y < PETALS_HEIGHT && y + drop > vh - y);
      this.wrap.classList.toggle('flip', x + pw < PETALS_WIDTH && vw - x > x + pw);
    }
    this.wrap.classList.add('show');
    this.wrap.inert = false;
  }

  private onNavigate = (): void => {
    this.cache.clear();
    this.hide(true);
    this.queueScan();
  };

  // Remember the right-clicked video: the element itself, or (players put overlays and
  // controls on top) the visible video under the pointer.
  private onContextMenu = (e: MouseEvent): void => {
    if (!e.isTrusted) return;
    const own = e.composedPath().find((n): n is HTMLVideoElement => n instanceof HTMLVideoElement);
    const under = [...this.visible].find((v) => v.isConnected && targetOf(v) && inside(targetOf(v)!.getBoundingClientRect(), e.clientX, e.clientY));
    const v = own ?? under;
    this.contextVideo = v ? { v, at: Date.now() } : null;
  };

  /** Opens the Prism menu over the right-clicked video; false when there is none (any more). */
  openForContextMenu(): boolean {
    const c = this.contextVideo;
    this.contextVideo = null;
    if (!this.enabled || !c || Date.now() - c.at > 60_000 || !c.v.isConnected || !targetOf(c.v)) return false;
    if (this.fullscreen.active) return false;
    this.hide(true);
    const identity = videoIdentity(c.v);
    this.contextOnly = this.isDismissed(c.v, identity);
    this.show(c.v, identity);
    if (!this.current) return false;
    void this.toggleMenu();
    return true;
  }

  private onDocDown = (e: Event): void => {
    if (!this.menuOpen || !this.host) return;
    if (e.composedPath().includes(this.host)) return;
    this.closeMenu();
    this.scheduleHide();
  };

  private onKey = (e: KeyboardEvent): void => {
    if (e.key === 'Escape' && this.menuOpen) {
      this.closeMenu();
      if (this.current) this.pill.focus();
    }
  };

  // ---- menu ----------------------------------------------------------------------

  private context(): { pageUrl: string; title: string; sources: ElementSource[]; postUrl?: string; key: string } {
    const v = this.current;
    const src = v?.currentSrc || v?.src || '';
    // The post's text or the tab's title without the site's name; as before when neither says more.
    const title = (v && bestTitle(postText(v), document.title)) || document.title || location.hostname;
    const pageUrl = location.href;
    // What this very <video> plays, so the menu can put it before the tab's other streams.
    const sources = v
      ? elementSources(
          {
            currentSrc: v.currentSrc,
            src: v.getAttribute('src') ?? '',
            sources: [...v.querySelectorAll('source')].map((s) => ({ url: s.getAttribute('src') ?? '', type: s.type })),
            dataSources: v.getAttribute('data-sources'),
          },
          document.baseURI,
        )
      : [];
    const post = v ? postUrlOf(v, pageUrl) : undefined;
    return { pageUrl, title, sources, ...(post ? { postUrl: post } : {}), key: `${pageUrl}|${post ?? ''}|${src}` };
  }

  private options(): Promise<VideoOptionsResult | undefined> {
    const c = this.context();
    const hit = this.cache.get(c.key);
    if (hit && Date.now() - hit.at < 600_000) return hit.res;
    const res = sendInternal<VideoOptionsResult>({ kind: 'videoOptions', pageUrl: c.pageUrl, title: c.title, sources: c.sources, ...(c.postUrl ? { postUrl: c.postUrl } : {}) });
    this.cache.set(c.key, { at: Date.now(), res });
    // Don't cache failures/empties for long.
    void res.then((r) => {
      if ((!r || !r.options.length) && this.cache.get(c.key)?.res === res) this.cache.delete(c.key);
    });
    return res;
  }

  private closeMenu(): void {
    if (this.contextOnly) this.hide(true);
    else this.resetMenu();
  }

  private resetMenu(): void {
    if (!this.host) return;
    this.menuOpen = false;
    this.menuSession++;
    this.menu.classList.remove('open');
    this.pill.setAttribute('aria-expanded', 'false');
  }

  /** Shows the empty menu; its session number, or 0 when the player has gone meanwhile. */
  private openMenu(): number {
    this.closePetals();
    this.menuOpen = true;
    this.pill.setAttribute('aria-expanded', 'true');
    this.menu.classList.add('open');
    this.position();
    return this.menuOpen ? ++this.menuSession : 0;
  }

  private async toggleMenu(): Promise<void> {
    if (this.menuOpen) {
      this.closeMenu();
      return;
    }
    if (!this.current || this.fullscreen.active) return;
    const session = this.openMenu();
    if (!session) return;
    const ctx = this.context();
    this.menu.innerHTML = `<div class="loading"><span class="spin"></span>${t('findingQualities')}</div>`;
    // On a video site's single post / video page "Best quality" works right away: the app picks
    // the best format (within the preferred quality) once it has read the page.
    const best = this.bestTarget(ctx);
    if (best) {
      this.menu.insertAdjacentHTML(
        'beforeend',
        `<button class="item" role="menuitem" data-id="best"><span class="ic">${icons.film(18)}</span><span class="tx"><span class="l">${t('bestQuality')}</span><span class="d">${t('downloadBeforeList')}</span></span><span class="go">${icons.download(16)}</span></button>`,
      );
      this.menu.querySelector<HTMLButtonElement>('.item[data-id="best"]')!.addEventListener('click', (e) => {
        e.stopPropagation();
        if (!e.isTrusted) return;
        void this.choose({ id: 'fmt:best', label: t('bestQuality'), group: 'video', formatId: 'best' }, ctx.title, ctx.key, best);
      });
    }
    const res = await this.options();
    if (session !== this.menuSession) return;
    if (ctx.key !== this.context().key) return this.closeMenu();
    this.renderMenu(ctx.title, ctx.key, res);
  }

  private renderMenu(title: string, key: string, res: VideoOptionsResult | undefined): void {
    const head = `<div class="head">${admMark(16)}<span class="t">${esc(titleOf(res, title))}</span><span class="src">${res?.source === 'probe' ? 'Prism' : t('detected')}</span></div>`;
    if (!res) {
      this.menu.innerHTML = `${head}<div class="note">${t('overlayRestarting')}</div>`;
      return;
    }
    const own = res.options.some((o) => o.group === 'element');
    const groups: Array<[VideoOption['group'], string]> = [
      ['element', t('thisVideo')],
      ['video', t('video')],
      ['audio', t('audioOnly')],
      ['stream', own ? t('otherStreams') : t('streamsOnPage')],
    ];
    let html = head;
    if (res.notice) html += `<div class="note">${esc(res.notice)}</div>`;
    if (!res.options.length) {
      html += `<div class="empty">${t('noStreams')}</div>`;
    }
    const rendered: VideoOption[] = [];
    for (const [g, label] of groups) {
      const items = res.options.filter((o) => o.group === g);
      if (!items.length) continue;
      if (res.source === 'probe' || g === 'stream' || g === 'element') html += `<div class="group">${label}</div>`;
      for (const o of items) {
        const ic = g === 'audio' ? icons.audio(18) : g === 'stream' ? icons.stream(18) : icons.film(18);
        rendered.push(o);
        html += `<button class="item" role="menuitem"><span class="ic">${ic}</span><span class="tx"><span class="l">${esc(o.label)}</span>${o.detail ? `<span class="d">${esc(o.detail)}</span>` : ''}</span><span class="go">${icons.download(16)}</span></button>`;
      }
    }
    this.menu.innerHTML = html;
    this.menu.querySelectorAll<HTMLButtonElement>('.item').forEach((btn, idx) => {
      const opt = rendered[idx];
      btn.addEventListener('click', (e) => {
        e.stopPropagation();
        if (!e.isTrusted || !opt) return;
        void this.choose(opt, titleOf(res, title), key, opt.formatId ? res.pageUrl : undefined);
      });
    });
  }

  /** Where "Best quality" can go before the list is in: a video site's single post or video page. */
  private bestTarget(c: { pageUrl: string; postUrl?: string }): string | undefined {
    const page = c.postUrl ?? (postUrl(c.pageUrl, c.pageUrl) ? c.pageUrl : undefined);
    return isVideoSite(page, this.videoSites) ? page : undefined;
  }

  /** `pageUrl`: the page the app read this format from (the post on a feed), else this page. */
  private async choose(option: VideoOption, title: string, key: string, pageUrl?: string): Promise<void> {
    if (!this.menuOpen || this.fullscreen.active) return;
    const ctx = this.context();
    this.closeMenu();
    if (key !== ctx.key) return;
    await this.send(option, title, ctx, pageUrl);
  }

  private async send(
    option: VideoOption,
    title: string,
    ctx: { key: string; pageUrl: string },
    pageUrl?: string,
    extras: { part?: VideoPart; subtitles?: boolean } = {},
  ): Promise<void> {
    this.closePetals();
    const session = this.menuSession;
    const page = pageUrl ?? ctx.pageUrl;
    const url = option.formatId ? page : option.stream?.url;
    if (this.current) this.say(t('sending'));
    const r = await sendInternal<ActionResult>({ kind: 'videoDownload', pageUrl: page, title, option, ...extras });
    if (r?.ok && url) this.sent.set(ctx.key, [url, ...(this.sent.get(ctx.key) ?? []).filter((u) => u !== url)]);
    if (!this.current || session !== this.menuSession || ctx.key !== this.context().key) return;
    if (r?.ok) {
      this.pill.classList.add('done');
      this.say(t('sentToPrism'), icons.check(14));
    } else {
      this.pill.classList.add('err');
      this.say(r?.error ? t('prismUnavailable') : t('failed'), icons.close(14));
      this.pill.title = r?.error ?? t('couldNotReachPrism');
    }
    clearTimeout(this.wordTimer);
    this.wordTimer = setTimeout(() => {
      if (!this.current || ctx.key !== this.context().key) return;
      this.resetPill();
      // The pointer came to the drop while the word stood there.
      if (this.pill.matches(':hover')) this.openPetals();
      void this.look();
    }, 2200);
  }

  /** A word beside the drop, and `icon` in it. */
  private say(text: string, icon?: string): void {
    this.pill.parentElement!.querySelector('.label')!.textContent = text;
    if (icon) this.pill.querySelector('.in')!.innerHTML = badge(icon);
  }

  private resetPill(): void {
    if (!this.host) return;
    this.pill.classList.remove('done', 'err');
    this.pill.title = t('downloadThisVideo');
    this.say('');
    this.draw();
  }

  // ---- what the drop knows ------------------------------------------------------------

  /**
   * What this video offers, and whether it is in the app's list. About the list only for what was
   * sent from here, this post's own address, and files on the page's own host: the drop is drawn
   * in the page, and a page mustn't learn what was downloaded from somewhere else.
   */
  private async look(): Promise<void> {
    const v = this.current;
    if (!v) return;
    const ctx = this.context();
    const still = () => this.current === v && this.context().key === ctx.key;
    if (!this.seen) {
      const seen = await sendInternal<Glance>({ kind: 'glance', pageUrl: ctx.pageUrl, sources: ctx.sources, ...(ctx.postUrl ? { postUrl: ctx.postUrl } : {}) });
      if (!still()) return;
      if (seen && typeof seen.count === 'number') this.seen = seen;
      this.draw();
    }
    const mine = this.sent.get(ctx.key) ?? [];
    const own = ctx.sources.map((x) => x.url).filter((u) => new URL(u).host === location.host);
    const post = ctx.postUrl ?? postUrl(ctx.pageUrl, ctx.pageUrl);
    const urls = [...new Set([...mine, ...(post ? [post] : []), ...own])];
    if (!urls.length) return;
    const list = await sendInternal<Record<string, DownloadBrief>>({ kind: 'known', urls });
    if (!still() || !list) return;
    this.drop = dropStateOf(urls.map((u) => ({ mine: mine.includes(u), download: list[u] })));
    this.draw();
    // Asked again while it can still change, and only while the drop shows.
    const live = this.drop.kind === 'running' || this.drop.kind === 'waiting' || (mine.length > 0 && this.drop.kind === 'ready');
    if (live && !this.pollTimer) this.pollTimer = setInterval(() => void this.look(), POLL_MS);
    else if (!live) {
      clearInterval(this.pollTimer);
      this.pollTimer = undefined;
    }
  }

  private draw(): void {
    if (!this.host || this.pill.classList.contains('done') || this.pill.classList.contains('err')) return;
    const d = this.drop;
    const count = this.seen?.count ?? 0;
    const small = this.compact ? 13 : 16;
    const inner =
      d.kind === 'running' ? num(percent(d.level * 100))
      : d.kind === 'waiting' ? badge(icons.pause(small))
      : d.kind === 'finished' ? badge(icons.check(small))
      : d.kind === 'have' ? badge(icons.folder(small))
      : count > 1 && !this.seen?.site ? num(count > 99 ? '99+' : String(count))
      : badge(icons.download(small));
    const face = this.pill.querySelector('.in')!;
    if (face.innerHTML !== inner) face.innerHTML = inner;
    // Something to take fills it a little over half; nothing found leaves clear glass.
    const idle = this.seen && (this.seen.site || this.seen.count > 0 || this.seen.best) ? 0.56 : 0.12;
    setLevel(this.pill, d.kind === 'ready' ? idle : d.level);
    this.pill.title = d.kind === 'have' ? `${t('haveAlready')}: ${d.name}` : t('downloadThisVideo');
    if (this.wrap.classList.contains('open')) this.renderPetals();
  }

  // ---- petals ---------------------------------------------------------------------------

  private openPetals(): void {
    if (this.menuOpen || !this.current || this.fullscreen.active) return;
    if (this.pill.parentElement!.querySelector('.label')!.textContent) return;
    clearTimeout(this.petalsTimer);
    this.renderPetals();
    this.wrap.classList.add('open');
  }

  private closePetals(): void {
    clearTimeout(this.petalsTimer);
    this.wrap?.classList.remove('open');
  }

  private renderPetals(): void {
    const list: Array<[string, string, string]> = [];
    const d = this.drop;
    if (d.id && d.kind === 'running') list.push(['pause', icons.pause(18), t('pause')]);
    if (d.id && d.kind === 'waiting') list.push(['resume', icons.play(18), t('resume')]);
    if (d.id && (d.kind === 'finished' || d.kind === 'have')) list.push(['reveal', icons.folder(18), t('showInFolder')]);
    const page = this.current ? this.bestTarget(this.context()) : undefined;
    if (page) {
      list.push(['best', icons.film(18), t('bestQuality')]);
      if (this.seen?.parts) {
        list.push(['audio', icons.audio(18), t('audioOnly')], ['subs', icons.subtitles(18), t('withSubtitles')], ['part', icons.cut(18), t('takePart')]);
      }
    } else if (this.seen?.best) list.push(['stream', icons.film(18), `${t('bestQuality')} · ${this.seen.best.label.replace(`${t('video')} · `, '')}`]);
    list.push(['all', icons.list(18), t('allQualities')]);
    const html = list.map(([id, icon, label]) => `<button class="petal" type="button" role="menuitem" data-id="${id}">${icon}<span>${esc(label)}</span></button>`).join('');
    // Drawn again only when it changes: a new element under the pointer would lose a click.
    if (this.petals.dataset.html === html) return;
    this.petals.dataset.html = html;
    this.petals.innerHTML = html;
  }

  private petal(id: string): void {
    if (!this.current || this.fullscreen.active) return;
    const ctx = this.context();
    const page = this.bestTarget(ctx);
    const best = (formatId: 'best' | 'audio', label: string): VideoOption => ({ id: `fmt:${formatId}`, label, group: formatId === 'audio' ? 'audio' : 'video', formatId });
    switch (id) {
      case 'pause':
      case 'resume':
      case 'reveal':
        if (this.drop.id) void sendInternal({ kind: 'downloadControl', id: this.drop.id, action: id }).then(() => this.look());
        this.closePetals();
        break;
      case 'best':
        if (page) void this.send(best('best', t('bestQuality')), ctx.title, ctx, page);
        break;
      case 'audio':
        if (page) void this.send(best('audio', t('audioOnly')), ctx.title, ctx, page);
        break;
      case 'subs':
        if (page) void this.send(best('best', t('bestQuality')), ctx.title, ctx, page, { subtitles: true });
        break;
      case 'part':
        if (page) this.openPart(ctx, page);
        break;
      case 'stream':
        if (this.seen?.best) void this.send(this.seen.best, ctx.title, ctx);
        break;
      case 'all':
        void this.toggleMenu();
        break;
    }
  }

  /** "Take a part": two sliders on the video's own length, the moment it's at ready as the start. */
  private openPart(ctx: { key: string; title: string; pageUrl: string }, page: string): void {
    const v = this.current;
    if (!v || !this.openMenu()) return;
    const head = `<div class="head">${icons.cut(18)}<span class="t">${t('takePart')}</span></div>`;
    const length = v.duration;
    if (!Number.isFinite(length) || length < 2) {
      this.menu.innerHTML = `${head}<div class="empty">${t('partNotReady')}</div>`;
      return;
    }
    let start = Math.min(v.currentTime, length - 1);
    let end = Math.min(length, start + 30);
    const row = (id: string, label: string) =>
      `<div class="end"><b id="${id}-l">${label}</b><output data-out="${id}"></output><button class="now" type="button" data-now="${id}">${t('partNow')}</button><input type="range" min="0" max="${length}" step="any" data-end="${id}" aria-labelledby="${id}-l"></div>`;
    this.menu.innerHTML = `${head}<div class="part">${row('start', t('partStart'))}${row('end', t('partEnd'))}<button class="get" type="button"></button></div>`;
    const q = <T extends Element>(sel: string) => this.menu.querySelector<T>(sel)!;
    const get = q<HTMLButtonElement>('.get');
    const show = () => {
      for (const [id, at] of [['start', start], ['end', end]] as const) {
        q<HTMLInputElement>(`[data-end="${id}"]`).value = String(at);
        q(`[data-out="${id}"]`).textContent = clock(at);
      }
      get.textContent = t('partGet', clock(end - start));
    };
    // The two ends push each other along, a second apart at least.
    const move = (id: string, at: number) => {
      if (id === 'start') {
        start = Math.min(Math.max(0, at), length - 1);
        end = Math.max(end, start + 1);
      } else {
        end = Math.max(1, Math.min(at, length));
        start = Math.min(start, end - 1);
      }
      show();
    };
    this.menu.querySelectorAll<HTMLInputElement>('[data-end]').forEach((el) => {
      el.addEventListener('input', () => move(el.dataset.end!, Number(el.value)));
    });
    this.menu.querySelectorAll<HTMLButtonElement>('[data-now]').forEach((el) => {
      el.addEventListener('click', () => move(el.dataset.now!, v.currentTime));
    });
    get.addEventListener('click', (e) => {
      if (!e.isTrusted) return;
      this.closeMenu();
      if (ctx.key !== this.context().key) return;
      const part = { start: Math.round(start * 100) / 100, end: Math.round(end * 100) / 100 };
      void this.send({ id: 'fmt:best', label: t('bestQuality'), group: 'video', formatId: 'best' }, ctx.title, ctx, page, { part });
    });
    show();
  }
}
