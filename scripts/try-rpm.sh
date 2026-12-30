#!/usr/bin/env bash
# Installs ADM's rpm in a fresh Fedora, starts it and removes it (scripts/try-install.sh does the rest):
#   docker run --rm -v "$PWD:/adm:ro" fedora:latest bash /adm/scripts/try-rpm.sh /adm/files/<rpm>
set -euo pipefail
dnf install -y -q "$1" xorg-x11-server-Xvfb dbus-daemon python3 procps-ng > /tmp/dnf.txt 2>&1 || { tail -30 /tmp/dnf.txt; echo "FAILED: Fedora doesn't install the rpm"; exit 1; }
. /etc/os-release
grep -q /usr/bin/adm-native-host /etc/opt/chrome/native-messaging-hosts/org.adm.host.json
data=$(mktemp -d)
# A container has no sandbox of its own for the web view.
export ADM_DATA_DIR=$data WEBKIT_DISABLE_SANDBOX_THIS_IS_DANGEROUS=1
xvfb-run -a dbus-run-session -- adm --background > "$data/out.txt" 2>&1 &
for _ in $(seq 120); do [ -f "$data/ipc.json" ] && break; sleep 0.5; done
[ -f "$data/ipc.json" ] || { tail -40 "$data/out.txt" "$data"/logs/* || true; echo "FAILED: the rpm's ADM doesn't start"; exit 1; }
sleep 5
pid=$(python3 -c 'import json,sys; print(json.load(open(sys.argv[1]))["pid"])' "$data/ipc.json")
kill -0 "$pid" || { tail -40 "$data"/logs/*; echo "FAILED: the rpm's ADM ended by itself"; exit 1; }
kill "$pid"
dnf remove -y -q adm > /dev/null 2>&1
[ ! -e /usr/bin/adm ] || { echo "FAILED: the rpm leaves ADM behind"; exit 1; }
[ ! -e /etc/opt/chrome/native-messaging-hosts/org.adm.host.json ] || { echo "FAILED: the browser helper stays registered"; exit 1; }
echo "RPM PASSED on $PRETTY_NAME"
