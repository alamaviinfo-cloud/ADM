/** Content script (all frames, document_start): bypass modifier, the drop over videos, the file helper. */
import { api } from '../shared/api';
import { MOVABLE_KEY, POSITIONS_KEY, normalizeSpots, siteHost, spotFor, withSpot } from '../shared/button-position';
import { setLanguage, t } from '../shared/i18n';
import { FILE_HELPER_KEY } from '../shared/right-file';
import { isExcluded } from '../shared/rules';
import { PDF_DIRECT_KEY } from '../shared/shown-file';
import { STATE_KEY, activeSettings, normalizeState } from '../shared/settings';
import { initBypass, setBypassKey } from './bypass';
import { FileHelper } from './file-helper';
import { initPdfLinks, setPdfDirect } from './pdf-links';
import { VideoButton } from './video-button';

declare global {
  interface Window {
    __prismContentLoaded?: boolean;
  }
}

if (!window.__prismContentLoaded) {
  window.__prismContentLoaded = true;
  initBypass();
  const button = new VideoButton();
  // Pages of files are read in the tab itself, not in every advert's frame.
  const helper = window === window.top ? new FileHelper() : null;
  initPdfLinks();
  let helperOn = true;
  let excluded = false;
  let pdfDirect = false;

  const apply = (raw: unknown) => {
    const st = normalizeState(raw);
    setLanguage(st.language);
    button.refreshLanguage();
    setBypassKey(st.settings.bypassKey);
    button.setVideoSites(st.settings.videoSites);
    button.setStyle(st.settings.videoButtonStyle);
    excluded = isExcluded([location.href], activeSettings(st).excludedSites);
    setPdfDirect(pdfDirect && !excluded);
    const enable = () => {
      button.setEnabled(st.settings.showVideoButton && !excluded);
      helper?.setEnabled(helperOn && !excluded);
    };
    if (document.documentElement) enable();
    else document.addEventListener('DOMContentLoaded', enable, { once: true });
  };

  // "Let me move the video button" (#366): the place is kept for the top-level page's site.
  const site = siteHost(location);
  let movable = false;
  const applyMovable = (on: unknown, spots: unknown) => {
    movable = on === true;
    button.setMovable(movable, movable ? spotFor(normalizeSpots(spots), site) : null);
  };
  button.onMoved((spot) => {
    if (!movable) return;
    // Read right before writing, so a place stored meanwhile for another site is kept.
    api.storage.local
      .get(POSITIONS_KEY)
      .then((r) => api.storage.local.set({ [POSITIONS_KEY]: withSpot(normalizeSpots(r[POSITIONS_KEY]), site, spot, Date.now()) }))
      .catch(() => {});
  });

  api.storage.local
    .get([STATE_KEY, MOVABLE_KEY, FILE_HELPER_KEY, PDF_DIRECT_KEY])
    .then(async (r) => {
      helperOn = r[FILE_HELPER_KEY] !== false;
      pdfDirect = r[PDF_DIRECT_KEY] === true;
      apply(r[STATE_KEY]);
      if (r[MOVABLE_KEY] === true) applyMovable(true, (await api.storage.local.get(POSITIONS_KEY))[POSITIONS_KEY]);
    })
    .catch(() => apply(undefined));
  api.storage.onChanged.addListener((changes, area) => {
    if (area !== 'local') return;
    if (changes[STATE_KEY]) apply(changes[STATE_KEY].newValue);
    if (changes[PDF_DIRECT_KEY]) {
      pdfDirect = changes[PDF_DIRECT_KEY].newValue === true;
      setPdfDirect(pdfDirect && !excluded);
    }
    if (changes[FILE_HELPER_KEY]) {
      helperOn = changes[FILE_HELPER_KEY].newValue !== false;
      helper?.setEnabled(helperOn && !excluded);
    }
    if (changes[MOVABLE_KEY] || (movable && changes[POSITIONS_KEY])) {
      const on = changes[MOVABLE_KEY] ? changes[MOVABLE_KEY].newValue : movable;
      if (on !== true) applyMovable(false, undefined);
      else if (changes[POSITIONS_KEY]) applyMovable(true, changes[POSITIONS_KEY].newValue);
      else void api.storage.local.get(POSITIONS_KEY).then((r) => applyMovable(true, r[POSITIONS_KEY]));
    }
  });
  // Context menu "Download with Prism" on a video that has no downloadable URL (blob:).
  api.runtime.onMessage.addListener((msg: { kind?: string; count?: number; name?: string } | undefined, _sender, sendResponse) => {
    if (msg?.kind === 'pdfHeard') helper?.fileHeard();
    if (msg?.kind === 'browserTook') helper?.say(t('browserTook'), (msg.count ?? 1) > 1 ? t('browserTookMany', String(msg.count)) : t('browserTookOne'));
    if (msg?.kind === 'browserRefused') helper?.say(t('browserRefused'), t('browserRefusedHint', msg.name ?? ''));
    if (msg?.kind !== 'showVideoMenu') return false;
    sendResponse({ ok: button.openForContextMenu() });
    return false;
  });
}
