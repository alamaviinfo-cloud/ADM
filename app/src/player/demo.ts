// The film window in an ordinary browser, for looking at it:
// `/player.html?lang=tr&as=playing|preparing|here|paused|failed|gone|cantOpen|slow|noseek`.
import { resolveLanguage, setLanguage } from "../lib/i18n";
import type { Adm, Does, Vlc } from "./model";
import type { News } from "./Player";
import { playerTexts } from "./texts";

const q = new URLSearchParams(location.search);
const as = q.get("as") ?? "playing";
const MB = 1024 * 1024;
let on: (n: News) => void = () => {};

const adm: Adm = {
  ranges: [{ start: 0, end: 310 * MB }, { start: 480 * MB, end: 560 * MB }, { start: 990 * MB, end: 1000 * MB }],
  size: 1000 * MB, speed: as === "slow" ? 0.08 * MB : 4 * MB, status: "downloading", error: null, waiting: false,
};
let vlc: Vlc = {
  time: 760_000, length: 5_640_000, state: "playing", shows: true, volume: 80, muted: false, rate: 1, full: false,
  audio: [[-1, "Disable"], [1, "Deutsch"], [2, "English (Commentary)"]], audioId: 1,
  subs: [[-1, "Disable"], [3, "Türkçe"], [4, "العربية"]], subId: 3,
};
if (as === "paused" || as === "failed") Object.assign(adm, { status: as, waiting: true, error: as === "failed" ? "HTTP 403" : null });
if (as === "gone") adm.status = "gone";
if (as === "cantOpen") Object.assign(adm, { status: "done" });
if (as === "here") adm.waiting = true;
if (as === "preparing") Object.assign(vlc, { shows: false, state: "opening", time: 0, length: 0 });
if (as === "cantOpen") Object.assign(vlc, { shows: false, state: "error" });

export const listen = (f: (n: News) => void) => void (on = f);

export function tell(d: Does) {
  if (d.do === "ready") {
    const lang = resolveLanguage(q.get("lang") ?? "en");
    setLanguage(lang);
    document.body.style.background = "linear-gradient(120deg, #35506b, #a5774e 60%, #2a2430)";
    on({ open: { title: "Nosferatu – Eine Symphonie des Grauens (1922)", seekable: as !== "noseek", lang, rtl: lang === "ar" || lang === "fa", motion: q.get("motion") !== "0", texts: playerTexts() } });
    setInterval(() => {
      if (vlc.state === "playing" && !adm.waiting) vlc = { ...vlc, time: vlc.time + 250 * vlc.rate };
      on({ adm: { ...adm } });
      on({ vlc });
    }, 250);
  } else if (d.do === "pause") vlc = { ...vlc, state: d.on ? "paused" : "playing" };
  else if (d.do === "seek") vlc = { ...vlc, time: d.ms };
  else if (d.do === "volume") vlc = { ...vlc, volume: d.to, muted: false };
  else if (d.do === "rate") vlc = { ...vlc, rate: d.to };
  else if (d.do === "mute") vlc = { ...vlc, muted: d.on };
  else if (d.do === "full") vlc = { ...vlc, full: d.on };
  else if (d.do === "audio") vlc = { ...vlc, audioId: d.id };
  else if (d.do === "sub") vlc = { ...vlc, subId: d.id };
}
