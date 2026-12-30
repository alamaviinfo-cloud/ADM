/**
 * "The right file": on a page that offers one file for each kind of computer, which one is for
 * this one (pure, tested). Goes by the names of the files alone; nothing is fetched.
 */
export const FILE_HELPER_KEY = 'prism.fileHelper';

export type System = 'mac' | 'windows' | 'linux' | 'android';
export type Chip = 'arm' | 'x64' | 'x86' | 'any';

export interface Machine {
  system: System;
  /** Undefined: the browser doesn't say. */
  chip?: 'arm' | 'x64' | 'x86';
}

export interface Installer {
  url: string;
  name: string;
  system: System;
  /** Undefined: the name doesn't say. */
  chip?: Chip;
  /** Rank of its format on its system: an installer before an archive. */
  format: number;
}

const FORMATS: Array<[RegExp, System | undefined, number]> = [
  [/\.dmg$/, 'mac', 10],
  [/\.pkg$/, 'mac', 8],
  [/\.exe$/, 'windows', 10],
  [/\.msi$/, 'windows', 8],
  [/\.msix(?:bundle)?$/, 'windows', 6],
  [/\.appimage$/, 'linux', 10],
  [/\.deb$/, 'linux', 8],
  [/\.rpm$/, 'linux', 6],
  [/\.apk$/, 'android', 10],
  // Archives belong to the system their name says.
  [/\.(?:zip|7z|tar\.(?:gz|xz|bz2|zst)|tgz)$/, undefined, 3],
];

/** Offered beside the programs, for other purposes. */
const NOT_A_PROGRAM = /(?:^|[-_.])(?:src|source|sources|symbols?|debug|dbg|dbgsym|dbsym|pdbs?|dsyms?|headers|sdk|docs?)(?:[-_.]|$)/;

function systemOf(name: string): System | undefined {
  if (/android/.test(name)) return 'android';
  if (/darwin|mac(?:os|osx)?(?![a-z])|osx|apple/.test(name)) return 'mac';
  if (/windows|(?:^|[-_.])win(?:32|64|dows)?(?:[-_.]|$)|win(?:32|64)/.test(name)) return 'windows';
  if (/linux/.test(name)) return 'linux';
  return undefined;
}

function chipOf(name: string): Chip | undefined {
  if (/universal|x64[-_.]arm64|arm64[-_.]x64/.test(name)) return 'any';
  if (/arm64|aarch64|apple(?![a-z])|(?:^|[-_.])(?:m1|arm)(?:[-_.]|$)/.test(name)) return 'arm';
  if (/x86[-_]64|x64|amd64|win64|intel|64[-_ ]?bit/.test(name)) return 'x64';
  if (/x86|i[36]86|ia32|win32|32[-_ ]?bit|armv[67]|armhf/.test(name)) return 'x86';
  return undefined;
}

export function installerOf(url: string): Installer | undefined {
  let name: string;
  try {
    const u = new URL(url);
    if (!/^https?:$/.test(u.protocol)) return undefined;
    // SourceForge: .../files/<name>/download
    name = decodeURIComponent(u.pathname.replace(/\/download\/?$/, '').split('/').pop() ?? '');
  } catch {
    return undefined;
  }
  const low = name.toLowerCase();
  const f = FORMATS.find(([re]) => re.test(low));
  if (!f || NOT_A_PROGRAM.test(low)) return undefined;
  const system = f[1] ?? systemOf(low);
  if (!system) return undefined;
  const chip = chipOf(low);
  return { url, name, system, ...(chip ? { chip } : {}), format: f[2] - (/portable/.test(low) ? 3 : 0) };
}

export interface RightFile {
  file: Installer;
  /** Every file of the same release, the right one first. */
  all: Installer[];
  /** The Mac's chip isn't known and there is a file for each: newer Macs have Apple's. */
  unsure: boolean;
}

/** How well a file runs here; 0: not at all. */
function fit(chip: Chip | undefined, m: Machine): number {
  if (chip === 'any') return 35;
  if (!chip) return 25;
  const own = m.chip ?? (m.system === 'mac' ? 'arm' : 'x64');
  if (chip === own) return 40;
  // Apple's and Windows' ARM computers run Intel programs; 64-bit ones run 32-bit Windows ones.
  if (own === 'arm' && chip === 'x64') return m.system === 'linux' ? 0 : 15;
  if (own !== 'arm' && chip === 'x86') return m.system === 'windows' ? 10 : 0;
  return 0;
}

/** One release of a page that lists several: GitHub's and GitLab's addresses name it. */
const releaseOf = (url: string): string => /^(.*\/releases\/(?:download\/)?[^/]+\/)/.exec(url)?.[1] ?? '';

/** Undefined unless the page has files for two systems at least: that is what makes choosing hard. */
export function rightFile(urls: string[], m: Machine): RightFile | undefined {
  const seen = new Set<string>();
  const found: Installer[] = [];
  for (const u of urls) {
    const i = seen.has(u) ? undefined : installerOf(u);
    seen.add(u);
    if (i) found.push(i);
  }
  // The first release that has anything for this system: pages list the newest first.
  const first = found.find((i) => i.system === m.system && fit(i.chip, m));
  if (!first) return undefined;
  const all = found.filter((i) => releaseOf(i.url) === releaseOf(first.url));
  if (new Set(all.map((i) => i.system)).size < 2) return undefined;
  const rank = (i: Installer) => (i.system === m.system && fit(i.chip, m) ? fit(i.chip, m) + i.format : 0);
  const sorted = [...all].sort((a, b) => rank(b) - rank(a));
  const file = sorted[0]!;
  const mine = all.filter((i) => i.system === m.system);
  const unsure = m.system === 'mac' && !m.chip && file.chip === 'arm' && mine.some((i) => i.chip === 'x64');
  return { file, all: sorted, unsure };
}

/** From what the browser tells: `userAgentData` (Chromium, https pages), else the user agent. */
export function machineOf(ua: string, hints?: { platform?: string; architecture?: string; bitness?: string }): Machine | undefined {
  const p = `${hints?.platform ?? ''} ${ua}`;
  const system: System | undefined = /android/i.test(p) ? 'android' : /iphone|ipad|cros/i.test(p) ? undefined : /mac/i.test(p) ? 'mac' : /win/i.test(p) ? 'windows' : /linux/i.test(p) ? 'linux' : undefined;
  if (!system) return undefined;
  const a = hints?.architecture;
  // A Mac's user agent says "Intel" on every Mac: it tells nothing.
  const chip = a === 'arm' ? 'arm' : a === 'x86' ? (hints?.bitness === '32' ? 'x86' : 'x64') : system === 'mac' ? undefined : /aarch64|arm64/i.test(ua) ? 'arm' : /x86_64|x64|win64|wow64/i.test(ua) ? 'x64' : undefined;
  return { system, ...(chip ? { chip } : {}) };
}
