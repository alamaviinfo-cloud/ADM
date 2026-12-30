/**
 * Background entry (Chromium service worker / Firefox event page).
 * All listeners are registered synchronously at top level.
 */
import { IS_FIREFOX, api } from '../shared/api';
import type { NativeError } from '../shared/correlator';
import type { ActionResult, InternalMessage, PopupState } from '../shared/messages';
import { streamRowCount, visibleMedia } from '../shared/media';
import { initLanguage, onLanguageChange } from '../shared/i18n';
import { PROTOCOL_VERSION } from '../shared/protocol';
import { BUILD_FILE, newBuild } from '../shared/self-update';
import { normalizeSettings, withSite } from '../shared/settings';
import { reflectConnection, setTabCount } from './badge';
import { bypass, initChromiumCapture, initFirefoxCapture, lastCapture } from './capture';
import { collectAndSend } from './collect';
import { EXTENSION_VERSION, actionTimeout, detectBrowser, tabInfo, userAgent } from './context';
import { freezePage } from './freeze';
import { addSource, hasSource, lookAtSite, showResults, startSource, teachSite } from './source';
import { createMenus, handleMenuClick, initMenus, sendSingleLink } from './menus';
import { native } from './native';
import { initRequestTracking } from './requests';
import { clearTab, getTabMedia, initSniffer, onTabMediaChanged } from './sniffer';
import { applyAppSettings, getConnection, getState, markConnected, markFailure, onConnectionChange, updateState } from './state';
import { isAllowedSender, isOwnPage } from './sender';
import { downloadMedia, glance, sendVideo, videoOptions } from './video';
import { control, known, running } from './list';
import { clicked, openFile } from './open-file';
import { initRefused } from './refused';
import { getFile, getPicked, pageContent, sizes, startLasso } from './pick';

export { isAllowedSender };

// ---- wiring -------------------------------------------------------------------

native.onResult((ok, err, reply) => {
  if (ok) {
    const app = reply?.app as { version?: string } | undefined;
    markConnected(app?.version);
  } else if (err) {
    markFailure(err);
  }
});
onConnectionChange(reflectConnection);
onLanguageChange(() => {
  void createMenus();
  reflectConnection(getConnection());
});
void initLanguage();

initRequestTracking();
initSniffer();
// An open popup follows the page: streams arriving while it's open, a navigation clearing the list.
onTabMediaChanged((tabId) => {
  api.runtime.sendMessage({ kind: 'mediaChanged', tabId }).catch(() => {});
});
if (IS_FIREFOX) initFirefoxCapture();
else initChromiumCapture();
initMenus();
initRefused();

// ---- hello / watchdog -----------------------------------------------------------

declare const __BUILD_ID__: string;

let installTypeOnce: Promise<string | undefined> | undefined;
/** `management.getSelf()` needs no permission (Chromium and Firefox). */
function installType(): Promise<string | undefined> {
  installTypeOnce ??= Promise.resolve()
    .then(() => api.management?.getSelf?.())
    .then((self) => self?.installType, () => undefined);
  return installTypeOnce;
}

async function hello(noLaunch = true, forceSettings = false): Promise<void> {
  const kind = await installType();
  const reply = await native.request(
    { type: 'hello', protocol: PROTOCOL_VERSION, version: EXTENSION_VERSION, browser: detectBrowser(), userAgent: userAgent(), ...(kind ? { installType: kind } : {}) },
    { noLaunch, timeoutMs: noLaunch ? 4000 : 12000 },
  );
  await applyAppSettings(reply.settings, reply.app?.version, forceSettings, reply.language, reply.features);
}

const TRIED_BUILD = 'triedBuild';

/** Reloads an extension added by hand once ADM has put a newer build in its folder. */
async function loadNewBuild(): Promise<void> {
  if ((await installType()) !== 'development') return;
  // An unpacked extension's own address serves the file as it is on disk now.
  const inFolder = await fetch(api.runtime.getURL(BUILD_FILE), { cache: 'no-store' }).then(
    (r) => (r.ok ? r.text() : undefined),
    () => undefined,
  );
  const tried = (await api.storage.local.get(TRIED_BUILD))[TRIED_BUILD] as string | undefined;
  const build = newBuild(__BUILD_ID__, inFolder, tried);
  if (!build) return;
  await api.storage.local.set({ [TRIED_BUILD]: build });
  console.info('[prism] a newer build is in the folder, reloading');
  api.runtime.reload();
}

function helloQuietly(): void {
  loadNewBuild().catch((e: Error) => console.debug('[prism] update check failed:', e.message));
  hello().catch((e: NativeError) => console.debug('[prism] hello failed:', e.code, e.message));
}

api.runtime.onInstalled.addListener(() => {
  void createMenus();
  helloQuietly();
});
api.runtime.onStartup.addListener(() => {
  void createMenus();
  helloQuietly();
});
api.alarms?.create('prism-watchdog', { periodInMinutes: 1 });
api.alarms?.onAlarm.addListener((a) => {
  if (a.name === 'prism-watchdog') helloQuietly();
});
// Worker (re)start: open the port right away so the first capture is warm.
helloQuietly();

// ---- internal messages ------------------------------------------------------------

async function handle(msg: InternalMessage, sender: chrome.runtime.MessageSender): Promise<unknown> {
  switch (msg.kind) {
    case 'bypass':
      bypass.record(msg.url, Date.now());
      return { ok: true };
    case 'videoOptions':
      return videoOptions(msg, sender.tab);
    case 'videoDownload':
      await sendVideo(msg.pageUrl, msg.title, msg.option, sender.tab, {
        ...(msg.part ? { part: msg.part } : {}),
        ...(msg.subtitles ? { subtitles: true } : {}),
      });
      return { ok: true } satisfies ActionResult;
    case 'glance':
      return glance(msg, sender.tab);
    case 'known':
      return known(msg.urls);
    case 'downloadControl':
      await control(msg.id, msg.action);
      return { ok: true } satisfies ActionResult;
    case 'running':
      return running();
    case 'getPicked': {
      // A page's own tab counts, whatever tab the message names; the popup says which it shows.
      const from = isOwnPage(sender, api.runtime.getURL('')) ? msg.tabId : sender.tab?.id;
      const count = await getPicked(from ?? -1, msg.items, msg.start, !!msg.zip);
      return { ok: true, count } satisfies ActionResult;
    }
    case 'sizes':
      return sizes(msg.urls);
    case 'getFile':
      await getFile(msg.url, sender.tab, msg.from, msg.filename);
      return { ok: true } satisfies ActionResult;
    case 'openFile':
      return sender.tab?.id === undefined ? undefined : openFile(sender.tab.id, sender.tab.openerTabId);
    case 'pdfClicked':
      if (sender.tab?.id !== undefined) clicked(msg.url, sender.tab.id);
      return { ok: true } satisfies ActionResult;
    case 'pageContent':
      return pageContent(msg.tabId);
    case 'lasso':
      await startLasso(msg.tabId);
      return { ok: true } satisfies ActionResult;
    case 'setSite':
      await updateState({ offSites: withSite((await getState()).offSites, msg.host, msg.on) });
      return { ok: true } satisfies ActionResult;
    case 'popupState': {
      const [state, media, tab] = await Promise.all([getState(), getTabMedia(msg.tabId), tabInfo(msg.tabId)]);
      const visible = visibleMedia(media);
      setTabCount(msg.tabId, streamRowCount(media));
      return { connection: getConnection(), media: visible, state, ...(tab?.url ? { tabUrl: tab.url } : {}), ...(tab?.incognito ? { private: true } : {}) } satisfies PopupState;
    }
    case 'refreshStatus':
      try {
        const r = await native.request({ type: 'status' }, { noLaunch: true, timeoutMs: 2500 });
        markConnected(r.app?.version);
        // Also refresh settings in the background.
        helloQuietly();
      } catch {
        /* state already updated by onResult */
      }
      return getConnection();
    case 'downloadMedia':
      await downloadMedia(msg.tabId, msg.key);
      return { ok: true } satisfies ActionResult;
    case 'clearMedia':
      clearTab(msg.tabId);
      return { ok: true } satisfies ActionResult;
    case 'collect': {
      const count = await collectAndSend(msg.tabId, msg.mode, msg.frameId);
      return { ok: true, count } satisfies ActionResult;
    }
    case 'freeze':
      await freezePage(msg.tabId);
      return { ok: true } satisfies ActionResult;
    case 'sourceHas':
      return hasSource(msg.tabId);
    case 'sourceStart':
      await startSource(msg.tabId);
      return { ok: true } satisfies ActionResult;
    case 'sourceLook':
      return lookAtSite(sender, msg.searches, !!msg.pageOnly);
    case 'sourceTeach':
      return teachSite(sender, msg.link, msg.searches);
    case 'sourceShow':
      return showResults(sender);
    case 'sourceAdd':
      return addSource(sender, msg.draft);
    case 'setPaused':
      await updateState({ paused: msg.paused });
      return { ok: true };
    case 'openApp':
      await native.request({ type: 'open', page: msg.page ?? 'main' }, { timeoutMs: 12000 });
      return { ok: true };
    case 'syncSettings':
      await hello(false, true);
      return { ok: true, state: await getState() };
    case 'saveSettings':
      await updateState({ settings: normalizeSettings(msg.settings), settingsSource: 'local' });
      return { ok: true, state: await getState() };
    default:
      return { ok: false, error: 'unknown message' };
  }
}

api.runtime.onMessage.addListener((msg: InternalMessage, sender, sendResponse) => {
  if (!msg || typeof msg !== 'object' || !('kind' in msg)) return false;
  // Our own broadcast to the popup (Firefox delivers it to the background page too).
  if ((msg as { kind?: string }).kind === 'mediaChanged') return false;
  if (!isAllowedSender(msg.kind, sender, api.runtime.id, api.runtime.getURL(''))) {
    sendResponse({ ok: false, error: 'unauthorized sender' } satisfies ActionResult);
    return false;
  }
  handle(msg, sender).then(
    (r) => sendResponse(r),
    (e: Error & { code?: string }) => sendResponse({ ok: false, error: e.message, code: e.code } satisfies ActionResult & { code?: string }),
  );
  return true;
});

// ---- debugging / e2e hooks (service worker global) ------------------------------------
Object.assign(globalThis, {
  __prism: {
    native,
    lastCapture,
    bypass,
    getConnection,
    getTabMedia,
    collectAndSend,
    sendSingleLink,
    handleMenuClick,
    hello,
    actionTimeout,
  },
});
