// Builds the film window's program and packs it as a small app of its own:
// app/src-tauri/player/ADM Film.app, which goes into ADM.app/Contents/Helpers.
//
// It is signed here and not by Tauri: Tauri gives every program of the app the same entitlements,
// and only this one may load VLC's engine, which is signed by VideoLAN.
//
// Usage: node scripts/build-player.mjs [--debug] [--target <triple>]   (also universal-apple-darwin)
import { execFileSync } from "node:child_process";
import { copyFileSync, cpSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { dirname, join, resolve } from "node:path";
import { fileURLToPath } from "node:url";

const root = resolve(dirname(fileURLToPath(import.meta.url)), "..");
const args = process.argv.slice(2);
const debug = args.includes("--debug");
const at = args.indexOf("--target");
const host = execFileSync("rustc", ["-vV"], { encoding: "utf8" }).match(/host: (\S+)/)[1];
const triple = at >= 0 ? args[at + 1] : process.env.TAURI_ENV_TARGET_TRIPLE || host;
if (!triple.includes("apple-darwin")) {
  console.log("the film window is only made for the Mac yet");
  process.exit(0);
}
const run = (what, args, cwd = root) => execFileSync(what, args, { cwd, stdio: "inherit" });

const app = join(root, "app");
run(process.execPath, [join(app, "node_modules/vite/bin/vite.js"), "build", "--config", "vite.player.config.ts"], app);
const triples = triple.startsWith("universal") ? ["aarch64-apple-darwin", "x86_64-apple-darwin"] : [triple];
for (const t of triples) run("cargo", ["build", "-p", "adm-player", "--target", t, ...(debug ? [] : ["--release"])]);

const bundle = join(app, "src-tauri/player/ADM Film.app");
const contents = join(bundle, "Contents");
rmSync(bundle, { recursive: true, force: true });
mkdirSync(join(contents, "MacOS"), { recursive: true });
mkdirSync(join(contents, "Resources"));
const target = process.env.CARGO_TARGET_DIR ?? join(root, "target");
const built = triples.map((t) => join(target, t, debug ? "debug" : "release", "adm-player"));
run("lipo", ["-create", ...built, "-output", join(contents, "MacOS/adm-player")]);
cpSync(join(app, "dist-player"), join(contents, "Resources/page"), { recursive: true });
copyFileSync(join(app, "src-tauri/icons/icon.icns"), join(contents, "Resources/icon.icns"));

const { version } = JSON.parse(readFileSync(join(app, "src-tauri/tauri.conf.json"), "utf8"));
const keys = {
  CFBundleDevelopmentRegion: "en",
  CFBundleExecutable: "adm-player",
  CFBundleIconFile: "icon",
  CFBundleIdentifier: "org.adm.manager.film",
  CFBundleInfoDictionaryVersion: "6.0",
  CFBundleName: "ADM Film",
  CFBundlePackageType: "APPL",
  CFBundleShortVersionString: version,
  CFBundleVersion: version,
  LSMinimumSystemVersion: "11.0",
};
const lines = Object.entries(keys).map(([k, v]) => `  <key>${k}</key>\n  <string>${v}</string>`);
writeFileSync(
  join(contents, "Info.plist"),
  `<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
${lines.join("\n")}
  <key>NSHighResolutionCapable</key>
  <true/>
  <key>NSSupportsAutomaticGraphicsSwitching</key>
  <true/>
</dict>
</plist>
`,
);
const identity = process.env.APPLE_SIGNING_IDENTITY || "-";
run("codesign", [
  "--force", "--sign", identity, "--options", "runtime",
  ...(identity === "-" ? [] : ["--timestamp"]),
  "--entitlements", join(root, "packaging/macos/player.entitlements.plist"),
  bundle,
]);
console.log(`player: ${bundle}`);
