// Add-ons: the installed ones, and the card of one that is offered.

import { create } from "zustand";
import { type AddonInfo, type AddonLogLine, type AddonOffer, api, type Community, type HubFile, type HubFound, type HubKind, inTauri, type ListedAddon } from "./api";
import { forgetPage } from "./addonPage";
import { loadSources } from "./hub";
import { getLanguage, t } from "./i18n";
import { IS_WINDOWS } from "./platform";
import { toast } from "./ui";

export interface Wrong {
  text: string;
  /** The core's or the add-on's own words. */
  body?: string;
}

interface AddonsState {
  list: AddonInfo[];
  offer: AddonOffer | null;
  busy: boolean;
  /** It was asked for by a clicked link: the card opens before the add-on is there. */
  clicked: boolean;
  wrong: Wrong | null;
  community: Community | null;
  /** The list is being asked for. */
  asking: boolean;
}

export const useAddons = create<AddonsState>(() => ({ list: [], offer: null, busy: false, clicked: false, wrong: null, community: null, asking: false }));

const set = useAddons.setState;
// Of two add-ons asked for, the one asked for last is shown.
let turn = 0;

/** What went wrong with an add-on, in plain words. */
export function why(e: unknown): Wrong {
  const s = e instanceof Error ? e.message : String(e);
  const after = (code: string) => s.split(`${code}: `)[1];
  if (s.includes("addon-bad")) return { text: t("This isn’t an add-on ADM can use."), body: after("addon-bad") };
  if (s.includes("addon-site")) return { text: t("The add-on asked for a site that isn’t on its card: {site}", { site: after("addon-site") ?? "" }) };
  if (s.includes("addon-newer")) return { text: t("This add-on needs a newer ADM.") };
  if (s.includes("addon-system")) return { text: t("Add-ons with code of their own don’t run on this system yet.") };
  if (s.includes("addon-stopped")) return { text: t("The add-on stopped in the middle.") };
  if (s.includes("addon-slow")) return { text: t("The add-on took too long.") };
  if (s.includes("addon-failed")) return { text: t("There is a mistake in the add-on."), body: after("addon-failed") };
  if (s.includes("addon-value")) return { text: t("“{name}” can’t be this.", { name: after("addon-value") ?? "" }) };
  if (s.includes("addon-off")) return { text: t("This add-on is off or no longer there.") };
  if (s.includes("addon-programs")) return { text: t("A source of programs can’t become an add-on.") };
  if (s.includes("addon-secret")) return { text: t("An address of this source seems to hold a key of yours. Everyone who gets the add-on would get it too.") };
  if (s.includes("addon-blocked")) return { text: t("This add-on was found to be harmful.") };
  if (s.includes("addon-changed")) return { text: t("This isn’t the package the community looked at.") };
  if (s.includes("addon-older")) return { text: t("There is no newer version any more.") };
  if (s.includes("addon-unlisted")) return { text: t("It is no longer on the community’s list.") };
  if (s.includes("source-draft")) return { text: t("This was read too long ago. Open it again.") };
  if (s.includes("source-closed")) return { text: t("The site refused, or wants a login.") };
  if (s.includes("source-missing")) return { text: t("There is nothing at this address.") };
  if (s.includes("source-busy")) return { text: t("The site is busy. Try again in a moment.") };
  return { text: t("No answer") };
}

export async function loadAddons() {
  set({ list: await api.addons() });
}

/** The community's list, and newer versions of what is installed. Both ask at most once a day. */
export async function loadCommunity(anew = false) {
  if (useAddons.getState().asking) return;
  set({ asking: true });
  try {
    // What is known is there at once; the site may be slow or silent.
    if (!useAddons.getState().community) set({ community: await api.addonListKept() });
    set({ community: await api.addonList(anew) });
  } finally {
    set({ asking: false });
  }
  await loadAddons();
  await api.addonLookForUpdates();
  await loadAddons();
}

/** Add-ons were switched off because they were found to be harmful. */
export async function showBlocked(names: string[]) {
  for (const name of names) toast(name, { kind: "error", body: t("It was found to be harmful and is switched off.") });
  await reload();
}

/** The add-ons of the list that fit what was typed and the kind. */
export function matching(all: ListedAddon[], words: string, kind: HubKind | "all", language: string = getLanguage()): ListedAddon[] {
  const flat = (s: string) => s.toLocaleLowerCase(language).normalize("NFD").replace(/\p{M}/gu, "");
  const parts = flat(words).split(/\s+/).filter(Boolean);
  return all.filter((a) => {
    if (kind !== "all" && !a.kinds.includes(kind)) return false;
    const text = flat([a.name, a.author, aboutOf(a.about, language), ...a.hosts].join(" "));
    return parts.every((p) => text.includes(p));
  });
}

/** After a change: Discover has them as sources. */
async function reload() {
  await Promise.all([loadAddons(), loadSources()]);
}

/** Reads an add-on and shows its card. Nothing is installed by this. */
export async function offerFrom(from: { link: string } | { file: string } | { folder: string } | { listed: string } | { update: string }, clicked = false): Promise<boolean> {
  const mine = ++turn;
  set({ offer: null, busy: true, clicked, wrong: null });
  try {
    const offer = await ("link" in from
      ? api.addonOfferLink(from.link)
      : "file" in from
        ? api.addonOfferFile(from.file)
        : "folder" in from
          ? api.addonOfferFolder(from.folder)
          : "listed" in from
            ? api.addonOfferListed(from.listed)
            : api.addonOfferUpdate(from.update));
    if (mine !== turn) return false;
    set({ offer, busy: false });
    return true;
  } catch (e) {
    if (mine !== turn) return false;
    const wrong = why(e);
    set({ busy: false, clicked: false, wrong });
    // The page that would say it may not be open.
    if (clicked) toast(wrong.text, { kind: "error", body: wrong.body });
    return false;
  }
}

export function closeCard() {
  turn++;
  set({ offer: null, busy: false, clicked: false, wrong: null });
}

/** Installs what the card shows. */
export async function put(): Promise<boolean> {
  const { offer } = useAddons.getState();
  if (!offer) return false;
  set({ busy: true, wrong: null });
  try {
    await api.addonInstall(offer.draft);
  } catch (e) {
    set({ busy: false, wrong: why(e) });
    return false;
  }
  await reload();
  // Its page starts anew, with what the new one has.
  forgetPage(offer.addon.id);
  closeCard();
  return true;
}

export async function switchAddon(id: string, on: boolean) {
  await api.addonSet(id, on);
  await reload();
  forgetPage(id);
}

export async function configure(id: string, values: Record<string, string | boolean>) {
  await api.addonConfigure(id, values);
  await loadAddons();
  forgetPage(id);
}

export async function removeAddon(id: string) {
  await api.addonRemove(id);
  await reload();
  forgetPage(id);
}

/** An add-on link that was clicked in a browser, or before this window was open. */
export async function showClicked() {
  const link = await api.addonLinkWaiting();
  if (link) await offerFrom({ link }, true);
}

const PREFIX = "addon:";
const PICTURES = IS_WINDOWS ? "http://adm-img.localhost/" : "adm-img://localhost/";

/** A work's picture. Those of add-ons come through ADM, which asks only the sites on their card. */
export function pictureOf(work: Pick<HubFound, "source" | "thumb">): string {
  if (!work.thumb || !inTauri || !work.source.startsWith(PREFIX)) return work.thumb;
  return `${PICTURES}${work.source.slice(PREFIX.length)}?u=${encodeURIComponent(work.thumb)}`;
}

/** The icon of an add-on, or of a draft of one. */
export const iconOf = (a: AddonInfo, draft?: string) => (a.icon && inTauri ? `${PICTURES}${draft ?? a.id}?v=${encodeURIComponent(a.version)}` : "");

/** A text an add-on has in several languages. */
export const aboutOf = (about: Record<string, string>, language: string = getLanguage()) => about[language] ?? about.en ?? Object.values(about)[0] ?? "";

/** The sites the files are on that aren't the add-on's own. */
export function elsewhere(files: HubFile[], hosts: string[]): string[] {
  const own = (host: string) => hosts.some((h) => host === h || host.endsWith(`.${h}`));
  const all = files.flatMap((f) => {
    try {
      return [new URL(f.url).hostname];
    } catch {
      return [];
    }
  });
  return [...new Set(all.filter((h) => h && !own(h)))];
}

export const clock = (at: number) => new Date(at).toTimeString().slice(0, 8);
export const tidyLog = (lines: AddonLogLine[]) => lines.map((l) => `${clock(l.at)} ${l.kind.padEnd(7)} ${l.text}`).join("\n");
