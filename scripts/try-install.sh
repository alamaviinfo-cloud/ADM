#!/usr/bin/env bash
# Installs ADM's Linux packages one after the other, starts each and removes it (GitHub's runner;
# needs a display and sudo). The .rpm is only looked into; scripts/try-rpm.sh installs it.
#   bash scripts/try-install.sh <deb> <rpm> <AppImage>
# ADM_LOOK names a folder for pictures of the window, so that somebody can see it.
set -euo pipefail
deb=$1 rpm=$2 appimage=$3
ID=chrome-extension://fdmhgkhlbjbbhkcmnjhgbmpcjdpigblm/

starts() { # name, program
  local data; data=$(mktemp -d)
  ADM_DATA_DIR=$data "$2" --background > "$data/out.txt" 2>&1 &
  for _ in $(seq 120); do [ -f "$data/ipc.json" ] && break; sleep 0.5; done
  if ! [ -f "$data/ipc.json" ]; then echo "FAILED: $1 doesn't start"; tail -40 "$data/out.txt" "$data"/logs/* || true; exit 1; fi
  sleep 5
  local pid; pid=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["pid"])' "$data/ipc.json")
  kill -0 "$pid" || { echo "FAILED: $1 ended by itself"; tail -40 "$data"/logs/*; exit 1; }
  if [ -n "${3:-}" ]; then
    # What the browser does: the helper answers and reaches the running app.
    ADM_DATA_DIR=$data python3 - "$3" "$ID" <<'PY'
import json, struct, subprocess, sys
h = subprocess.Popen(sys.argv[1:], stdin=subprocess.PIPE, stdout=subprocess.PIPE)
m = json.dumps({"id": "1", "type": "hello", "protocol": 1, "browser": "chrome"}).encode()
h.stdin.write(struct.pack("=I", len(m)) + m); h.stdin.flush()
r = json.loads(h.stdout.read(struct.unpack("=I", h.stdout.read(4))[0]))
assert r["ok"], r
PY
  fi
  kill "$pid"; for _ in $(seq 40); do kill -0 "$pid" 2>/dev/null || break; sleep 0.5; done
  echo "$1: starts and stops"
}

look() { # name, program
  [ -n "${ADM_LOOK:-}" ] || return 0
  mkdir -p "$ADM_LOOK"
  local data; data=$(mktemp -d)
  ADM_DATA_DIR=$data "$2" > "$data/out.txt" 2>&1 &
  sleep 20
  import -window root "$ADM_LOOK/$1.png"
  kill "$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["pid"])' "$data/ipc.json")"
  sleep 3
}

sudo apt-get install -y "$(realpath "$deb")"
[ "$(dpkg-query -W -f '${Status}' adm)" = "install ok installed" ]
grep -q /usr/bin/adm-native-host /etc/opt/chrome/native-messaging-hosts/org.adm.host.json
grep -q x-scheme-handler/magnet /usr/share/applications/*.desktop
starts deb /usr/bin/adm /usr/bin/adm-native-host
look linux-deb /usr/bin/adm
sudo apt-get remove -y adm
[ ! -e /usr/bin/adm ] || { echo "FAILED: the deb leaves ADM behind"; exit 1; }
[ ! -e /etc/opt/chrome/native-messaging-hosts/org.adm.host.json ] || { echo "FAILED: the browser helper stays registered"; exit 1; }
echo "deb: installed and removed"

rpm -qlp "$rpm" | grep -qx /usr/bin/adm
rpm -qlp "$rpm" | grep -qx /usr/bin/adm-native-host
echo "rpm: has its files"

chmod +x "$appimage"
starts AppImage "$(realpath "$appimage")"
look linux-appimage "$(realpath "$appimage")"
echo "LINUX INSTALL PASSED"
