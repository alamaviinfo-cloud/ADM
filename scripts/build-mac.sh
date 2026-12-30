#!/usr/bin/env bash
# ADM's files for the Mac: the app, a disk image with the browser extension beside it, and the
# archive that updates are made of. Nothing is signed for updates here; `release.py gather` does.
#   scripts/build-mac.sh [aarch64|x86_64]      (this Mac's own processor if none is named)
# ADM_CONFIG: more for tauri.conf.json, as JSON (scripts/try-update.py makes test copies with it).
# ADM_DEBUG=1: a quick build that is only good for trying.
set -euo pipefail
cd "$(dirname "$0")/.."
arch=${1:-$(uname -m | sed 's/arm64/aarch64/')}
target=$arch-apple-darwin
name=$([ "$arch" = aarch64 ] && echo aarch64 || echo x64)
out=packaging/out; mkdir -p "$out"
root=${CARGO_TARGET_DIR:-$PWD/target}
kind=release; flag=
config=${ADM_CONFIG:-}; [ -n "$config" ] || config='{}'
if [ "${ADM_DEBUG:-}" = 1 ]; then kind=debug; flag=--debug; fi

[ -d app/node_modules ] || npm ci --prefix app
[ -d extension/node_modules ] || npm ci --prefix extension
[ -n "${ADM_KEEP_EXTENSION:-}" ] || npm run build --prefix extension
node scripts/build-sidecar.mjs $flag --target "$target"
node scripts/build-player.mjs $flag --target "$target"
(cd app && npx tauri build $flag --target "$target" --bundles app --config "$config")

app=$(ls -d "$root/$target/$kind/bundle/macos/"*.app)
[ "$(echo "$app" | wc -l)" -eq 1 ] || { echo "more than one app in $root/$target/$kind/bundle/macos" >&2; exit 1; }
version=$(/usr/libexec/PlistBuddy -c "Print CFBundleShortVersionString" "$app/Contents/Info.plist")
codesign --verify --deep --strict "$app"

# The Mac's own extra files (._*) would end up inside the app.
COPYFILE_DISABLE=1 tar --no-xattrs --no-mac-metadata -czf "$out/ADM_${version}_$name.app.tar.gz" -C "$(dirname "$app")" "$(basename "$app")"

stage=$(mktemp -d)/ADM
mkdir -p "$stage/Browser Extension"
cp -R "$app" "$stage/"
ln -s /Applications "$stage/Applications"
cp -R extension/build/chromium "$stage/Browser Extension/Chrome, Edge, Brave"
cp -R extension/build/firefox "$stage/Browser Extension/Firefox"
cp packaging/macos/README-extension.txt "$stage/Browser Extension/How to install.txt"
rm -f "$out/ADM_${version}_$name.dmg"
hdiutil create -quiet -volname ADM -srcfolder "$stage" -format UDZO "$out/ADM_${version}_$name.dmg"
rm -rf "$(dirname "$stage")"
# Left lying there it shows up in Spotlight as another ADM.
/System/Library/Frameworks/CoreServices.framework/Frameworks/LaunchServices.framework/Support/lsregister -u "$app" || true
rm -rf "$app"
ls -la "$out"/ADM_"$version"_"$name".*
