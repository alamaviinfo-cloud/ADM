# ADM in your browser

With the extension:

* downloads you click open in ADM instead of the browser (hold **Alt** to leave one to the browser),
* a small **drop** appears on videos: pick the quality, only the sound, or just a part,
* you can draw around several links on a page and download them together,
* the right-click menu and the toolbar button list what the page offers.

ADM itself must be installed: the extension talks to it through a small helper that ADM registers.

## Chrome, Edge, Brave, Opera, Vivaldi

ADM isn't in the Chrome Web Store yet, and browsers don't let an app add an extension by itself. So
it takes two moves, once:

1. In ADM open **Settings → Browser integration** and click **Open Chrome** (or your browser). Its
   extensions page opens and a small helper window stays on top. (On Windows the browser opens with
   the page's address copied: paste it and press Enter.)
2. Turn on **Developer mode** on that page, then drag the card from the helper onto the page.

The helper turns green when the extension is connected.

* **Leave Developer mode on.** Chrome turns off extensions added this way when it is off.
* **Updates:** when ADM updates, the extension notices within a minute and updates itself.
* **Dragging doesn't work, or you use Linux?** Click **Load unpacked** on the page and pick the folder
  ADM shows (**Copy path**).

## Firefox, Zen, Waterfox

ADM isn't in Firefox Add-ons yet. Firefox keeps an extension added by hand only until it restarts:
open `about:debugging#/runtime/this-firefox` → **Load Temporary Add-on…** → pick `manifest.json` in the
`firefox` folder that ADM shows in Settings → Browser integration. ADM hasn't been tested with Firefox yet.

## Together with other download managers

IDM's extension and others compete for the same downloads: turn off all but one. Prism's extension can
stay installed: ADM's drop moves next to Prism's button. Turn off *Capture downloads* in one of the two.

## When something is wrong

| What you see | What to do |
|---|---|
| **Not connected** in the popup | Start ADM, then click **Retry**. Still nothing: ADM → Settings → Browser integration → **Repair**, then restart the browser. |
| The extension is switched off | Turn **Developer mode** back on, then switch the extension on. |
| Downloads stay in the browser | Check *Capture downloads* in the popup and the file types in ADM's settings. Files a page makes itself (`blob:`) can't be handed over. |
| No drop on a video | Reload the page; check *Show video button* in the extension's options. |
| Flatpak browsers on Linux | They can't start helpers. Use the deb or rpm version of the browser. |

## Privacy

The extension sends a download's address, its page, the browser's name and that site's cookies **only to
ADM on your own computer**, so that downloads that need your login work. For sites that lock accounts over
this (LinkedIn, Instagram and others) it never sends cookies.
