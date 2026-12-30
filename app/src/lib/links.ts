// Web links: opened in the user's browser (a new tab in the browser preview).

import { inTauri } from "./api";

/** ADM on GitHub. */
export const REPO_URL = "https://github.com/alamaviinfo-cloud/ADM";

/** The project ADM is built on (MIT). */
export const PRISM_URL = "https://github.com/FortoGraphy/prism-download-manager";

/** The invitation to ADM's server on Discord, once there is one. */
export const DISCORD_URL: string | null = null;

export async function openUrl(url: string) {
  if (inTauri) {
    const opener = await import("@tauri-apps/plugin-opener");
    await opener.openUrl(url);
  } else {
    window.open(url, "_blank", "noopener");
  }
}
