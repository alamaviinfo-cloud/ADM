First start of ADM
==================
ADM isn't notarized by Apple (that needs a paid developer account), so macOS blocks it
the first time. Allow it once: in Terminal run

    xattr -dr com.apple.quarantine /Applications/ADM.app

or open ADM, then System Settings -> Privacy & Security -> "Open Anyway".

ADM browser extension
=====================

ADM isn't in the browsers' stores yet, so it is added by hand:

  Chrome / Edge / Brave / Opera / Vivaldi / Helium / Chromium
    1. Open chrome://extensions (Edge: edge://extensions) and turn on "Developer mode".
    2. Click "Load unpacked" and pick the `chromium` folder ADM shows in
       Settings -> Browser integration.
    A copy added this way doesn't update by itself: after an ADM update click the reload
    arrow next to ADM on that page.

  Firefox / Zen
    about:debugging#/runtime/this-firefox -> "Load Temporary Add-on" -> manifest.json in the
    `firefox` folder. Firefox forgets temporary add-ons when it restarts.

  The folders are in ~/Library/Application Support/ADM/extension.

ADM walks you through this on first start, and any time in Settings -> Browser integration.
