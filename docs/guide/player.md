# Watching films

[Türkçe](player.tr.md)

A film can be watched while it is still being downloaded. The player is optional, and for the Mac only as yet.

## Installing it

*Add-ons › ADM's own › Film player › Install*. ADM fetches VLC's engine from [VideoLAN](https://www.videolan.org),
its makers, or one of its mirrors (57 MB), checks that it is really theirs, and tries it out once; that takes about a minute. It goes into
ADM's own folder: a VLC in your *Applications* is neither needed nor touched. *Remove* deletes it; your films and
the places you left them at stay. A new version is offered in the same place and never installed by itself.

## Watching

*Watch* is in the menu of a download (right-click), in its details, and on the card of a finished one. It is there for
single files, for videos whose picture and sound come separately (YouTube and the like), for streams (HLS, DASH) and
for torrents. A torrent with several films asks which one; *Choose files…* has a button beside each film, too.

- The filled parts of the line are there already, picture and sound. Jump anywhere: ADM fetches that place first.
- When the download is slower than the film, the window says how long to wait to watch without breaks.
- When the download is paused or fails, what is there can be watched; *Resume* or *Try again* is in the window.
- Subtitles inside the film, beside it with the same name (`Film.srt`, `Film.tr.srt`), or any file you choose.
- When the download ends while you watch, the film just goes on. For a video or stream that is put together at the
  end, its parts take up room beside the finished file until you close the window.
- The next time it opens where you left it. The last 200 films are remembered.

| Key | |
|---|---|
| Space, or a click on the picture | pause, go on |
| ← → | 10 seconds back, forward |
| ↑ ↓ | volume |
| M | mute |
| F, or a double click | full screen |
| Esc | leave full screen |
| ⌘W | close |

## What can't be watched yet

These have no *Watch* until they are finished, because nothing of them could be shown well before that:

- Videos that yt-dlp fetches all by itself: live streams, sites that offer nothing but streams, and *SponsorBlock ›
  Remove*. Their sound comes only after the whole picture.
- A part cut out of a longer video.
- DASH streams in WebM or in a single piece.

Besides:

- Some sites only send a file from its beginning. Then you can move within what is there.
- Copy-protected films (DRM) aren't opened.

## How it is kept safe

The window is a program of its own. If a broken film makes VLC fall over, the downloads go on. On the Mac it is
shut in as well: it can change none of your files, start or open no programs, reach no other computer, and read
none of your files but subtitles. The film comes to it from ADM over an address on this computer that nobody else knows and that ends with
the window.

VLC's engine is under the [LGPL](https://www.videolan.org/legal.html), some of its plugins under the GPL. ADM loads
it unchanged; its source code is [at VideoLAN](https://www.videolan.org/vlc/download-sources.html).
