// The film player: whether it is there, installing it, and opening a film in it.

import { useEffect } from "react";
import { create } from "zustand";
import { playerTexts } from "../player/texts";
import { api, onAppEvent, onCoreEvent, type PlayerInfo } from "./api";
import { getLanguage, t } from "./i18n";
import { fileExtension } from "./format";
import { openMenuAt } from "../components/MenuHost";
import { kindByName } from "./media";
import { still } from "./motion";
import type { DownloadItem, Progress, TorrentFilm } from "./types";
import { type MenuEntry, toast } from "./ui";

export interface InstallStep {
  step: "downloading" | "checking" | "copying" | "done";
  done: number;
  total: number;
}

interface PlayerState {
  info: PlayerInfo | null;
  /** While it is being installed. */
  step: InstallStep | null;
  wrong: string | null;
  /** The film the player is offered for. */
  film: Wanted | null;
}

/** A download, and which of its films when it is a torrent with several. */
export interface Wanted {
  id: string;
  file: number | null;
}

export const usePlayer = create<PlayerState>(() => ({ info: null, step: null, wrong: null, film: null }));
const set = usePlayer.setState;

/** The films of a torrent that are downloaded. */
export function filmsOf(i: DownloadItem): TorrentFilm[] {
  const noted = i.request?.watch;
  const only = i.request?.onlyFiles;
  const all = i.kind === "torrent" && noted && typeof noted === "object" && "files" in noted ? noted.files : [];
  return only ? all.filter((f) => only.includes(f.index)) : all;
}

/** Whether this download is a film the player could show, now or once a little of it is there. */
export function watchable(i: DownloadItem): boolean {
  if (i.trashed) return false;
  if (filmsOf(i).length) return true;
  const sort = kindByName(i.fileName);
  const noted = !!i.request?.watch;
  // A stream is called after its list ("master.m3u8") until it is finished.
  const stream = noted && (i.kind === "hls" || i.kind === "dash") && sort === "other";
  const film = sort === "video" || stream || (i.category === "video" && !fileExtension(i.fileName));
  // The core says which of the films in parts can be followed.
  const follows = i.kind === "http" || i.kind === "ftp" || (i.kind !== "torrent" && noted);
  return film && (i.status === "completed" || follows);
}

/** `live` is its progress: while it comes, the item itself keeps what it began with. */
export const canWatch = (i: DownloadItem, missing = false, live?: Pick<Progress, "downloaded"> | null) =>
  watchable(i) && !missing && (i.status === "completed" || (live?.downloaded ?? i.downloaded) > 0);

export function playerWhy(e: unknown): string {
  const s = e instanceof Error ? e.message : String(e);
  if (s.includes("player-silent")) return t("VideoLAN doesn’t answer. Check the internet connection and try again.");
  if (s.includes("player-not-genuine")) return t("What arrived isn’t what VideoLAN published, so it wasn’t installed.");
  if (s.includes("player-wont-start")) return t("The player doesn’t start on this computer, so it wasn’t installed.");
  if (s.includes("player-open")) return t("Close the film first.");
  if (s.includes("play-early")) return t("Nothing of the film is there yet. Try again in a moment.");
  if (s.includes("play-which")) return t("This torrent has several films. Choose one under “Watch”.");
  if (s.includes("play-kind")) return t("This video comes in parts. You can watch it once it is finished.");
  if (s.includes("play-gone")) return t("This file is no longer there");
  if (s.includes("os error 28")) return t("There isn’t enough space on the disk.");
  return s;
}

/** `look` also asks VideoLAN for the newest version. */
export async function loadPlayer(look = false) {
  const info = await api.playerInfo(look);
  const old = usePlayer.getState().info;
  set({ info: look ? info : { ...info, newest: old?.newest ?? null, bytes: old?.bytes ?? 0 } });
}

/** Opens a film; without a player the main window offers it. Whether one of the two happened. */
export async function watch(id: string, file: number | null = null): Promise<boolean> {
  try {
    await api.watch(id, file, { lang: getLanguage(), rtl: document.documentElement.dir === "rtl", motion: !still(), texts: playerTexts() });
    return true;
  } catch (e) {
    if (String(e).includes("player-missing")) return true;
    toast(t("Could not open the film"), { kind: "error", body: playerWhy(e) });
    return false;
  }
}

/** The films of a torrent as entries of a menu, by their names without the folders. */
export const filmEntries = (i: DownloadItem, then?: (shown: boolean) => void): MenuEntry[] =>
  filmsOf(i).map((f) => ({ label: f.name.split(/[\\/]/).pop()!, onSelect: () => void watch(i.id, f.index).then(then) }));

/** What a Watch button does: opens the film, or asks below the button which one. */
export function watchFrom(button: HTMLElement, i: DownloadItem, then?: (shown: boolean) => void) {
  const films = filmsOf(i);
  if (films.length > 1) openMenuAt(button, [{ heading: t("Watch") }, ...filmEntries(i, then)]);
  else void watch(i.id, films[0]?.index ?? null).then(then);
}

export function offerPlayer(film: Wanted | null) {
  set({ film, wrong: null });
  if (film) void loadPlayer(true).catch(() => {});
}

/** Installs or updates it, and shows the film it was wanted for. */
export async function install(): Promise<boolean> {
  set({ wrong: null, step: { step: "downloading", done: 0, total: 0 } });
  try {
    await api.playerInstall();
  } catch (e) {
    set({ step: null, wrong: playerWhy(e) });
    return false;
  }
  await loadPlayer().catch(() => {});
  const { film } = usePlayer.getState();
  set({ step: null, film: null });
  if (film) await watch(film.id, film.file);
  return true;
}

export async function removePlayer() {
  try {
    await api.playerRemove();
  } catch (e) {
    throw playerWhy(e);
  }
  await loadPlayer();
}

/** In the main window: hears of the installation, and of films that need the player. */
export async function followPlayer(): Promise<() => void> {
  await loadPlayer().catch(() => {});
  const waiting = async () => {
    const film = await api.playerOfferWaiting().catch(() => null);
    if (film) offerPlayer(film);
  };
  const off = await Promise.all([
    onCoreEvent((e) => {
      if (e.type === "playerInstall" && usePlayer.getState().step) set({ step: e.payload });
    }),
    onAppEvent("player-offer", () => void waiting()),
  ]);
  await waiting();
  return () => off.forEach((f) => f());
}

/** In the other windows: whether films can be watched on this computer at all. */
export function useHasPlayer(): boolean {
  useEffect(() => void loadPlayer().catch(() => {}), []);
  return usePlayer((s) => !!s.info?.supported);
}
