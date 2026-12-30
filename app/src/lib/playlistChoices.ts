import type { VideoChoice } from "./api";
import { tk } from "./i18n";

/** Quality presets applied to every entry of a playlist (the core resolves them per video). */
const preset = (id: string, kind: "video" | "audio", label: string, subLabel: string, extra: Partial<VideoChoice> = {}): VideoChoice => ({
  id,
  kind,
  label,
  subLabel,
  hdr: false,
  container: "mp4",
  accelerable: false,
  ...extra,
});

export const PLAYLIST_CHOICES: VideoChoice[] = [
  preset("best", "video", tk("Best available"), tk("Highest resolution per video")),
  preset("v1080", "video", "1080p", tk("or the closest below"), { height: 1080 }),
  preset("v720", "video", "720p", tk("smaller files"), { height: 720 }),
  preset("v480", "video", "480p", tk("smaller files"), { height: 480 }),
  preset("v360", "video", "360p", tk("smaller files"), { height: 360 }),
  preset("a-mp3", "audio", "MP3", "320 kbps", { audioFormat: "mp3", audioBitrateKbps: 320 }),
  preset("a-m4a", "audio", "M4A", "", { audioFormat: "m4a" }),
  preset("a-opus", "audio", "Opus", "", { audioFormat: "opus" }),
  preset("a-flac", "audio", "FLAC", "", { audioFormat: "flac" }),
];
