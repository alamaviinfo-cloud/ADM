# Installing ADM

ADM has no public release yet. Until then, build it as described in [BUILD.md](../../BUILD.md); on a Mac
`scripts/build-mac.sh` puts a disk image into `packaging/out/`.

## macOS

Open the `.dmg` and drag **ADM** onto **Applications**. ADM isn't signed with a paid Apple certificate, so macOS stops it
the first time. Open it once, press **Done**, then go to **System Settings → Privacy & Security** and press **Open Anyway** (the
button is there for about an hour). If it isn't, run this in Terminal:

```bash
xattr -dr com.apple.quarantine /Applications/ADM.app
```

`aarch64` is for Macs with Apple silicon (M1 and later), `x64` for Intel.

## Windows

Run `ADM_<version>_x64-setup.exe`. Windows says *Windows protected your PC*, because the file isn't signed: **More info →
Run anyway**. The `.msi` is for administrators; it doesn't update itself. The portable zip needs no installation and keeps its
data next to `adm.exe`.

## Linux

* **AppImage**: make it executable and start it. It updates itself.
* **deb** (Debian, Ubuntu 22.04 and later) and **rpm** (Fedora): your package manager installs them; ADM tells you when
  there is a new one.

## Updates

ADM looks for a new version when it starts and once a day, and asks before it installs one. It only fetches a list of
versions and sends nothing about you. Every update is checked against ADM's own signature. Turn the check off in
**Settings → General → Updates**.

## Then

* Add the [browser extension](browser-extension.md).
* For video sites ADM fetches yt-dlp and ffmpeg itself (Settings → Video & streams).
* ADM can stay installed next to Prism; they share nothing.

## Removing it

Delete the app, or uninstall it as any other program. On macOS its settings and history are in
`~/Library/Application Support/ADM`. Then remove the extension in the browser.
