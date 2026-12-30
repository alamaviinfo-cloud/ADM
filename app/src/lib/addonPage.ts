// The page of an add-on that is open. The add-on says what is on it for a state; the state and the
// way back are kept here.

import { create } from "zustand";
import { why, type Wrong } from "./addons";
import { type AddonPart, api, type PageState } from "./api";

interface Place {
  screen: string;
  state: PageState;
}

interface Page extends Place {
  addon: string;
  /** Where it came from, with what was there. */
  past: (Place & { parts: AddonPart[] | null })[];
  parts: AddonPart[] | null;
  busy: boolean;
  wrong: Wrong | null;
}

/** Steps back that are remembered. */
const PAST = 50;

export const usePage = create<Page>(() => ({ addon: "", screen: "", state: {}, past: [], parts: null, busy: false, wrong: null }));

const set = usePage.setState;
// Only the answer to what was asked last counts.
let turn = 0;

/** Asks what is on the page now. */
export async function again() {
  const { addon, screen, state } = usePage.getState();
  const mine = ++turn;
  set({ busy: true, wrong: null });
  try {
    const parts = await api.addonScreen(addon, screen, state);
    if (mine === turn) set({ parts, busy: false });
  } catch (e) {
    if (mine === turn) set({ wrong: why(e), busy: false });
  }
}

/** Opens an add-on's page; one that is open already stays as it is. */
export async function openPage(addon: string, screen: string) {
  if (usePage.getState().addon === addon) return;
  set({ addon, screen, state: {}, past: [], parts: null });
  await again();
}

async function go(to: Place) {
  const { screen, state, past, parts, busy, wrong } = usePage.getState();
  // What is shown while an answer is awaited belongs to the place before.
  const was = { screen, state, parts: busy || wrong ? null : parts };
  set({ ...to, past: [...past, was].slice(-PAST) });
  await again();
}

/** Lays a change over the state, as a button or a field asks for it. */
export const lay = (change: PageState) => go({ screen: usePage.getState().screen, state: { ...usePage.getState().state, ...change } });

/** Another page of the same add-on. */
export async function turnTo(screen: string) {
  if (usePage.getState().screen === screen) return;
  const asked = go({ screen, state: {} });
  set({ parts: null });
  await asked;
}

export async function back() {
  const { past } = usePage.getState();
  const last = past.at(-1);
  if (!last) return;
  set({ ...last, past: past.slice(0, -1) });
  if (!last.parts) return again();
  turn++;
  set({ busy: false, wrong: null });
}

/** Forgets the page, so that it starts anew: its add-on was changed or is gone. */
export function forgetPage(addon: string) {
  if (usePage.getState().addon !== addon) return;
  turn++;
  set(usePage.getInitialState(), true);
}
