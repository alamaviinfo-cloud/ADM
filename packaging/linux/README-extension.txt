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

  The folders:
      deb / rpm   /usr/lib/ADM/extension
      AppImage    ~/.local/share/adm/extension (ADM copies it there: the AppImage's own
                  files move to a new place every time it starts)

ADM registers its native messaging host automatically. Open ADM -> Settings ->
Browser integration to check the status or repair it with one click.
