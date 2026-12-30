/** Inline SVG icons (drawn for Prism and ADM; no third-party icon sets). */

let gradSeq = 0;

/** ADM's mark: three streams joining into an arrow (app/src/components/AdmMark.tsx). */
export function admMark(size = 18): string {
  const g = `adm-g${++gradSeq}`;
  return `<svg class="adm-mark" width="${size}" height="${size}" viewBox="0 0 64 64" fill="none" aria-hidden="true">
<defs><linearGradient id="${g}t" x1="12" y1="0" x2="52" y2="64" gradientUnits="userSpaceOnUse"><stop stop-color="#e6f2fe"/><stop offset="1" stop-color="#b7d8f8"/></linearGradient>
<linearGradient id="${g}a" x1="32" y1="9" x2="32" y2="56" gradientUnits="userSpaceOnUse"><stop stop-color="#3f93ee"/><stop offset="1" stop-color="#1760c8"/></linearGradient></defs>
<rect x="1" y="1" width="62" height="62" rx="17" fill="url(#${g}t)" stroke="#fff" stroke-width="1.5"/>
<path d="M16.5 13v5c0 9 11.5 10.5 14 22" stroke="#7fd8c3" stroke-width="7.5" stroke-linecap="round"/>
<path d="M47.5 13v5c0 9-11.5 10.5-14 22" stroke="#ffb48c" stroke-width="7.5" stroke-linecap="round"/>
<path d="M28 12.5a3 3 0 0 1 3-3h2a3 3 0 0 1 3 3V38h6.8a2.6 2.6 0 0 1 1.9 4.4L34 54.2a2.7 2.7 0 0 1-4 0L19.3 42.4A2.6 2.6 0 0 1 21.2 38H28z" fill="url(#${g}a)"/></svg>`;
}

const s = (body: string, size = 16) =>
  `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.9" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">${body}</svg>`;

export const icons = {
  download: (n?: number) => s('<path d="M12 4v11"/><path d="m7 10.5 5 5 5-5"/><path d="M5 19.5h14"/>', n),
  chevronDown: (n?: number) => s('<path d="m7 10 5 5 5-5"/>', n),
  check: (n?: number) => s('<path d="m5 12.5 4.5 4.5L19 7.5"/>', n),
  link: (n?: number) =>
    s('<path d="M10 14a4.5 4.5 0 0 0 6.4 0l2.8-2.8a4.5 4.5 0 0 0-6.4-6.4L11.6 6"/><path d="M14 10a4.5 4.5 0 0 0-6.4 0l-2.8 2.8a4.5 4.5 0 0 0 6.4 6.4l1.2-1.2"/>', n),
  image: (n?: number) =>
    s('<rect x="3.5" y="4.5" width="17" height="15" rx="3"/><circle cx="9" cy="10" r="1.6"/><path d="m4 17 4.5-4.5 3.5 3.5 2.5-2.5L20 19"/>', n),
  film: (n?: number) =>
    s('<rect x="3.5" y="5" width="17" height="14" rx="3"/><path d="m10.5 9.5 4 2.5-4 2.5z" fill="currentColor"/>', n),
  audio: (n?: number) => s('<path d="M9 17.5V6l10-2v11.5"/><circle cx="6.5" cy="17.5" r="2.5"/><circle cx="16.5" cy="15.5" r="2.5"/>', n),
  stream: (n?: number) => s('<path d="M4 7h16M4 12h16M4 17h10"/><path d="m17 15 3 2-3 2z" fill="currentColor"/>', n),
  gear: (n?: number) =>
    s('<circle cx="12" cy="12" r="3"/><path d="M19.4 13.5a7.6 7.6 0 0 0 0-3l2-1.6-2-3.4-2.4 1a7.6 7.6 0 0 0-2.6-1.5L14 2.5h-4l-.4 2.5A7.6 7.6 0 0 0 7 6.5l-2.4-1-2 3.4 2 1.6a7.6 7.6 0 0 0 0 3l-2 1.6 2 3.4 2.4-1a7.6 7.6 0 0 0 2.6 1.5l.4 2.5h4l.4-2.5a7.6 7.6 0 0 0 2.6-1.5l2.4 1 2-3.4z"/>', n),
  external: (n?: number) => s('<path d="M14 4.5h5.5V10"/><path d="M19.5 4.5 11 13"/><path d="M18 14v4.5a1 1 0 0 1-1 1H5.5a1 1 0 0 1-1-1V7a1 1 0 0 1 1-1H10"/>', n),
  alert: (n?: number) => s('<path d="M12 4 2.8 19.5h18.4z"/><path d="M12 10v4.2"/><path d="M12 17.2h.01"/>', n),
  refresh: (n?: number) => s('<path d="M19.5 12a7.5 7.5 0 1 1-2.2-5.3"/><path d="M19.5 4.5v4h-4"/>', n),
  close: (n?: number) => s('<path d="m6.5 6.5 11 11M17.5 6.5l-11 11"/>', n),
  pause: (n?: number) => s('<path d="M9 6v12M15 6v12"/>', n),
  play: (n?: number) => s('<path d="M8 5.5v13l10.5-6.5z"/>', n),
  moon: (n?: number) => s('<path d="M19.5 14.2A8 8 0 0 1 9.8 4.5a8 8 0 1 0 9.7 9.7z"/>', n),
  snow: (n?: number) => s('<path d="M12 3v18M4.2 7.5l15.6 9M19.8 7.5l-15.6 9"/><path d="M9.5 4.5 12 7l2.5-2.5M9.5 19.5 12 17l2.5 2.5"/>', n),
  lasso: (n?: number) => s('<path d="M12 4c5 0 8.5 2.2 8.5 5.5S17 15 12 15s-8.5-2.2-8.5-5.5S7 4 12 4z"/><path d="M7 14c-1 2 0 3 1 3.5S8 21 6 21"/>', n),
  folder: (n?: number) => s('<path d="M3.5 7a2 2 0 0 1 2-2H9l2 2.5h7.5a2 2 0 0 1 2 2V17a2 2 0 0 1-2 2h-13a2 2 0 0 1-2-2z"/>', n),
  cut: (n?: number) => s('<circle cx="6" cy="6" r="3"/><circle cx="6" cy="18" r="3"/><path d="M8.5 8 20 18M8.5 16 20 6"/>', n),
  subtitles: (n?: number) => s('<rect x="3" y="5" width="18" height="14" rx="3"/><path d="M7 14.5h4M14 14.5h3M7 10.5h2M12 10.5h5"/>', n),
  list: (n?: number) => s('<path d="M8.5 6.5H20M8.5 12H20M8.5 17.5H20M4.5 6.5h.01M4.5 12h.01M4.5 17.5h.01"/>', n),
  file: (n?: number) => s('<path d="M7 3.5h7l4 4v13H7z"/><path d="M14 3.5V8h4"/>', n),
  search: (n?: number) => s('<circle cx="11" cy="11" r="6.5"/><path d="m16 16 4.5 4.5"/>', n),
  book: (n?: number) => s('<path d="M5 5.5A2 2 0 0 1 7 3.5h12v14H7a2 2 0 0 0-2 2z"/><path d="M5 19.5a2 2 0 0 0 2 1.5h12v-3.5"/>', n),
  back: (n?: number) => s('<path d="m14 6-6 6 6 6"/>', n),
};
