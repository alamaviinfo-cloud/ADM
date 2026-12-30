// The film player: whether it is there, installing it, and opening a film in it.

import { useEffect } from "react";
import { create } from "zustand";
import { playerTexts } from "../player/texts";
import { api, onAppEvent, onCoreEvent, type PlayerInfo } from "./api";
import { getLanguage, t } from "./i18n";
import { fileExtension } from "./format";
import { kindByName } from "./media";
import { still } from "./motion";
import type { DownloadItem, Progress } from "./types";
import { toast } from "./ui";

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
  film: string | null;
}

export const usePlayer = create<PlayerState>(() => ({ info: null, step: null, wrong: null, film: null }));
const set = usePlayer.setState;

/** Whether this download is a film the player could show, now or once a little of it is there. */
export function watchable(i: DownloadItem): boolean {
  const film = kindByName(i.fileName) === "video" || (i.category === "video" && !fileExtension(i.fileName));
  return film && !i.trashed && (i.status === "completed" || i.kind === "http" || i.kind === "ftp");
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
export async function watch(id: string): Promise<boolean> {
  try {
    await api.watch(id, { lang: getLanguage(), rtl: document.documentElement.dir === "rtl", motion: !still(), texts: playerTexts() });
    return true;
  } catch (e) {
    if (String(e).includes("player-missing")) return true;
    toast(t("Could not open the film"), { kind: "error", body: playerWhy(e) });
    return false;
  }
}

export function offerPlayer(film: string | null) {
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
  if (film) await watch(film);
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
