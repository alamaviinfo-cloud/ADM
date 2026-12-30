import { t } from "../lib/i18n";

/** The film window's texts in the app's language: the window itself has no catalogs. */
export const playerTexts = () => ({
  preparing: t("Getting ready"),
  here: t("Downloading from here"),
  paused: t("The download is paused"),
  resume: t("Resume"),
  failed: t("The download stopped"),
  retry: t("Try again"),
  gone: t("This file is no longer there"),
  cantOpen: t("This video couldn't be opened"),
  show: t("Show in folder"),
  slow: t("The download is slower than the film. Wait {time} to watch it without breaks."),
  noSeek: t("This site doesn't allow jumping ahead; you can move within what is there."),
  play: t("Play"),
  pause: t("Pause"),
  again: t("Play again"),
  mute: t("Mute"),
  unmute: t("Unmute"),
  volume: t("Volume"),
  place: t("Place in the film"),
  audio: t("Audio track"),
  subs: t("Subtitles"),
  off: t("Off"),
  pick: t("Choose a file…"),
  speed: t("Playback speed"),
  full: t("Full screen"),
  exitFull: t("Exit full screen"),
});

export type Texts = ReturnType<typeof playerTexts>;
