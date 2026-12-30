#!/usr/bin/env bash
# Installs ADM from its disk image, starts it and stops it (GitHub's runner only: it writes to /Applications).
#   bash scripts/try-mac.sh <dmg>
# ADM_LOOK names a folder for a picture of the window, so that somebody can see it.
set -euo pipefail
[ "${GITHUB_ACTIONS:-}" = true ] || { echo "only for GitHub's runner: this would replace the ADM in /Applications" >&2; exit 1; }
at=$(mktemp -d)
hdiutil attach -quiet -nobrowse -mountpoint "$at" "$1"
cp -R "$at/ADM.app" /Applications/
hdiutil detach -quiet "$at"
app=/Applications/ADM.app
codesign --verify --deep --strict "$app"
lipo -archs "$app/Contents/MacOS/adm" | grep -qw "$(uname -m)" || { echo "FAILED: not made for this processor"; exit 1; }

data=$(mktemp -d)
ADM_DATA_DIR=$data "$app/Contents/MacOS/adm" > "$data/out.txt" 2>&1 &
pid=$!
for _ in $(seq 120); do [ -f "$data/ipc.json" ] && break; sleep 0.5; done
[ -f "$data/ipc.json" ] || { echo "FAILED: ADM doesn't start"; tail -40 "$data/out.txt" "$data"/logs/* || true; exit 1; }
sleep 15
kill -0 "$pid" || { echo "FAILED: ADM ended by itself"; tail -40 "$data"/logs/*; exit 1; }
if [ -n "${ADM_LOOK:-}" ]; then mkdir -p "$ADM_LOOK"; screencapture -x "$ADM_LOOK/mac-x64.png" || echo "no picture"; fi
# What the browser does: the helper answers and reaches the running app.
ADM_DATA_DIR=$data python3 - "$app/Contents/MacOS/adm-native-host" chrome-extension://fdmhgkhlbjbbhkcmnjhgbmpcjdpigblm/ <<'PY'
import json, struct, subprocess, sys
h = subprocess.Popen(sys.argv[1:], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
m = json.dumps({"id": "1", "type": "hello", "protocol": 1, "browser": "chrome"}).encode()
h.stdin.write(struct.pack("=I", len(m)) + m); h.stdin.flush()
r = json.loads(h.stdout.read(struct.unpack("=I", h.stdout.read(4))[0]))
assert r["ok"], r
PY
kill "$pid"
echo "MAC INSTALL PASSED"
