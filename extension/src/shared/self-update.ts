// An extension added by hand ("Load unpacked") doesn't update by itself: when ADM is updated it
// refreshes the folder the browser loaded it from, but the browser goes on running the old files
// until someone clicks ↻ on the extensions page. So the extension looks at the folder itself.

/** The file `build.mjs` writes the build's id to, next to `background.js`. */
export const BUILD_FILE = 'build.txt';

/**
 * Whether the files in the folder are another build than the one running. `tried` is the build
 * the extension last reloaded for: a reload that didn't bring it must not be repeated for ever.
 */
export function newBuild(running: string, inFolder: string | undefined, tried: string | undefined): string | undefined {
  const found = inFolder?.trim();
  if (!found || !/^[0-9a-f]{16}$/.test(found)) return undefined;
  return found !== running && found !== tried ? found : undefined;
}
