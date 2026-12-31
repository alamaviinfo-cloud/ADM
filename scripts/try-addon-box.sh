#!/usr/bin/env bash
# The closed box of add-ons in the files people install: the tests of prism-addon-box with the
# program out of each file as the box (GitHub's runner). Beside its own lock it has to find its
# libraries there, although it gets nothing of ADM's environment.
#   bash scripts/try-addon-box.sh <folder with the files>
set -euo pipefail
files=$(cd "$1" && pwd)

as_box() { # name, program
  echo "== the box of $1: $2"
  ADDON_BOX_EXE=$2 cargo test -p prism-addon-box --test process
}

if [ "$RUNNER_OS" = Windows ]; then
  setup=$(cygpath -w "$(ls "$files"/*-setup.exe)")
  dir="$LOCALAPPDATA\\ADM"
  powershell -NoProfile -Command "Start-Process -Wait '$setup' -ArgumentList '/S'"
  as_box setup "$dir\\adm.exe"
  powershell -NoProfile -Command "Start-Process -Wait '$dir\\uninstall.exe' -ArgumentList '/S'"
else
  work=$(mktemp -d); cd "$work"
  dpkg-deb -x "$files"/*.deb deb
  cp "$files"/*.AppImage ADM.AppImage && chmod +x ADM.AppImage && ./ADM.AppImage --appimage-extract > /dev/null
  cd - > /dev/null
  as_box deb "$work/deb/usr/bin/adm"
  as_box AppImage "$work/squashfs-root/usr/bin/adm"
fi
echo "ADD-ON BOX PASSED"
