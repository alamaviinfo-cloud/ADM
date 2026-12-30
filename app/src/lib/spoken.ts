// "Search inside videos": opening the window with files, and marking the words found.

import { api } from "./api";
import { attempt } from "./ui";

const WAITING = "adm.find.files";

/** Opens the window; `paths` are made searchable there (it asks first if the recognizer has to be
 *  downloaded). The window may be open already, so they wait in the storage all windows share. */
export async function openFind(paths: string[] = []) {
  if (paths.length) localStorage.setItem(WAITING, JSON.stringify(paths));
  await attempt(api.openWindow("find"));
}

/** The files left by [`openFind`], once. */
export function takeWaiting(): string[] {
  try {
    const v: unknown = JSON.parse(localStorage.getItem(WAITING) ?? "[]");
    localStorage.removeItem(WAITING);
    return Array.isArray(v) ? v.filter((p): p is string => typeof p === "string") : [];
  } catch {
    return [];
  }
}

/** One letter as the search compares it (prism-core `transcripts::fold`): small, no accents. */
const foldChar = (c: string) =>
  c
    .toLowerCase()
    .normalize("NFD")
    .replace(/\p{M}/gu, "")
    .replace("ı", "i")
    .replace("ł", "l")
    .replace("ø", "o")
    .replace("’", "'");

/** `text` cut into pieces, with the words of `query` marked. */
export function markWords(text: string, query: string): { text: string; hit: boolean }[] {
  const chars = [...text];
  let folded = "";
  const at: number[] = [];
  chars.forEach((c, i) => {
    for (const f of foldChar(c)) {
      folded += f;
      for (let k = 0; k < f.length; k++) at.push(i);
    }
  });
  const hit = new Array<boolean>(chars.length).fill(false);
  for (const word of [...query].map(foldChar).join("").split(/\s+/).filter(Boolean)) {
    for (let p = folded.indexOf(word); p >= 0; p = folded.indexOf(word, p + word.length)) {
      for (let k = p; k < p + word.length; k++) hit[at[k]] = true;
    }
  }
  const out: { text: string; hit: boolean }[] = [];
  chars.forEach((c, i) => {
    const last = out[out.length - 1];
    if (last && last.hit === hit[i]) last.text += c;
    else out.push({ text: c, hit: hit[i] });
  });
  return out;
}
