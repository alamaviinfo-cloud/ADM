<p align="center">
  <img src="docs/media/adm/streams.svg" width="150" alt="ADM: three streams joining into one arrow">
</p>

<h1 align="center">ADM</h1>

<p align="center">
  <b>A free, open-source download manager.</b><br>
  Files, videos, torrents and the world's open archives, in one window.
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-1f70dc" alt="MIT license"></a>
  <img src="https://img.shields.io/badge/macOS%20%C2%B7%20Windows%20%C2%B7%20Linux-4b4b50" alt="macOS, Windows, Linux">
  <img src="https://img.shields.io/badge/languages-20-6fd3bb" alt="20 languages">
  <a href="https://github.com/FortoGraphy/prism-download-manager"><img src="https://img.shields.io/badge/built%20on-Prism-ffab80" alt="Built on Prism"></a>
</p>

<p align="center">
  <a href="README.tr.md">Türkçe</a> ·
  <a href="#what-it-does">What it does</a> ·
  <a href="#where-it-runs">Where it runs</a> ·
  <a href="#build-it">Build it</a> ·
  <a href="#built-on-prism">Built on Prism</a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/adm-hero-dark.png">
    <img src="docs/screenshots/adm-hero-light.png" width="960" alt="ADM's main window, and the details of a file coming in over sixteen connections">
  </picture>
</p>

No ads, no account, no telemetry. Anyone may use the code, change it and build on it.

## What it does

**Downloads fast, and picks up where it stopped.** A file is split over up to 32 connections. The work is shared by each
connection's speed, so the fast and the slow ones finish together. A lost connection or a restart costs you nothing.

<table>
<tr>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/adm-video-dark.png">
  <img src="docs/screenshots/adm-video-light.png" alt="Choosing the quality of a video">
</picture>

**Videos in the quality you want.** YouTube and
[the other sites yt-dlp knows](https://github.com/yt-dlp/yt-dlp/blob/master/supportedsites.md): the whole video, a part
of it, or only the sound.
</td>
<td width="50%" valign="top">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/screenshots/adm-discover-dark.png">
  <img src="docs/screenshots/adm-discover-light.png" alt="Finding a program in Discover">
</picture>

**Type what you want instead of a link.** Discover looks in open archives and program catalogues, shows what the license
allows, and picks the file that fits your computer. Follow a topic and new works download by themselves.
</td>
</tr>
</table>

<table>
<tr><td width="24%"><b>In your browser</b></td><td>A small drop appears on videos. The extension takes over downloads, catches PDFs and books, and fetches all the links you draw around. <a href="docs/guide/browser-extension.md">Guide</a></td></tr>
<tr><td width="24%"><b>Streams and torrents</b></td><td>HLS, DASH, FTP, BitTorrent and magnet links.</td></tr>
<tr><td width="24%"><b>Watch while it downloads</b></td><td>On the Mac an optional player opens a film as soon as its first part is there: plain files, YouTube videos, HLS and DASH streams, and torrents. <a href="docs/guide/player.md">Guide</a></td></tr>
<tr><td width="24%"><b>Add-ons</b></td><td>Anyone can write one. Its code runs in a closed box that can't reach your files. <a href="docs/guide/addons.md">Guide</a></td></tr>
<tr><td width="24%"><b>Search inside videos</b></td><td>Find the second a word was said, follow channels, save the pictures of a post.</td></tr>
<tr><td width="24%"><b>Floating drop</b></td><td>It fills on top of your other windows while files come in, and hides when nothing does.</td></tr>
<tr><td width="24%"><b>Keep a page</b></td><td>Freezes a web page into one file that opens without the internet.</td></tr>
<tr><td width="24%"><b>Queues and limits</b></td><td>Schedules, speed limits, categories, batch lists, and sleep when it's done.</td></tr>
<tr><td width="24%"><b>Scripts and AI agents</b></td><td>A command line and an MCP server, off until you turn them on. <a href="docs/guide/agents-and-command-line.md">Guide</a></td></tr>
</table>

Please download only what you have the right to download.

## Where it runs

ADM is young. The first ready-made release is on its way; until then you [build it yourself](#build-it).

| | How it stands today |
|---|---|
| **macOS**, Apple silicon | Used every day. |
| **macOS**, Intel | Installs and starts in automatic tests. We'd love to hear from people who use it. |
| **Windows** (x64) | Installing, updating and removing pass automatic tests. Not used every day yet. |
| **Linux** (deb, rpm, AppImage) | As on Windows. |
| **Android** | In the making: an app with a browser of its own inside. |

## Build it

You need [Rust](https://rustup.rs), Node.js 24, and the tools listed in [BUILD.md](BUILD.md) (Windows, Linux) or
[docs/BUILD_MACOS.md](docs/BUILD_MACOS.md).

```bash
git clone https://github.com/alamaviinfo-cloud/ADM
cd ADM
npm ci --prefix app && npm ci --prefix extension
npm run build --prefix extension
cd app && npm run tauri:build
```

## Built on Prism

ADM is a fork of **[Prism Download Manager](https://github.com/FortoGraphy/prism-download-manager)** 1.4.4 by Jan Sechovec
and the Prism contributors. The download engine, the video, torrent and browser parts, and most of the features are their
work. Thank you! If you like ADM, please [leave them a star too](https://github.com/FortoGraphy/prism-download-manager).

What ADM adds, mainly: a new, plain interface that feels at home on the Mac, its own browser extension with the drop on
videos, work shared by each connection's speed, Discover and followed topics, add-ons, the film player, frozen pages,
links from a phone, and the floating drop.

The two projects are separate: please report ADM's problems [here](https://github.com/alamaviinfo-cloud/ADM/issues), not to Prism.
The crates are still called `prism-*`, so that Prism's fixes can be merged easily.

## Take part

Bug reports, translations, add-ons and code are all welcome. Start with [CONTRIBUTING.md](CONTRIBUTING.md); how the parts
fit together is in [ARCHITECTURE.md](ARCHITECTURE.md). Report security problems privately, see [SECURITY.md](SECURITY.md).

## License

[MIT](LICENSE): use it, change it, sell it; keep the copyright notice. Bundled and downloaded parts keep their own
licenses, see [THIRD_PARTY.md](THIRD_PARTY.md).
