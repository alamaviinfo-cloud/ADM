/** The name shown for the app. The texts in `locales/` keep Prism's wording, so its translations can
 *  still be merged; `t()` puts this name in their place. */
export const APP_NAME = "ADM";

/** The text with the app's own name in it. */
export const branded = (text: string): string => text.replace(/\bPrism\b/g, APP_NAME);

/** ADM's page in the Chrome Web Store and in Firefox Add-ons, once it has them. Until then the
 *  extension is added by hand from the folder the app keeps (see `integration.rs`, same two). */
export const EXTENSION_STORE_URL: string | null = null;
export const FIREFOX_ADDON_URL: string | null = null;

/** Whether ADM has a feed of announcements (`announcements.rs`). Without it its setting isn't shown.
 *  Whether it has updates is up to `tauri.conf.json` (`updateSource` in api.ts). */
export const HAS_ANNOUNCEMENTS: boolean = false;
