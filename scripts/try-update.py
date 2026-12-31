#!/usr/bin/env python3
"""Watches an ADM update itself, from the version that is installed to the one in --bundle.

Both must be builds made for this (ADM_TRY_UPDATE set while compiling, so that nobody has to press
the button) whose config names http://127.0.0.1:<port>/latest.json and the public half of --key.
A download is running meanwhile: it has to go on in the new version and end up whole.

    scripts/try-update.py --app <program> --host <adm-native-host> --bundle <update file>
        --platform darwin-aarch64 --version 99.0.0 --key <private key> [--other-key <key>]

On Windows the installer starts the new version without this program's surroundings, so the trial has to use ADM's own
data folder there; it stops if there is one already.

With --other-key, files signed with it, or for another version, are offered first and must be refused.
"""
import argparse
import hashlib
import http.server
import json
import os
import pathlib
import shutil
import sqlite3
import struct
import subprocess
import sys
import tempfile
import threading
import time

sys.path.insert(0, str(pathlib.Path(__file__).resolve().parent))
import release

SIZE = 40 << 20
BLOCK = bytes(range(251)) * 4177  # nothing in it repeats at a round length
FILE = (BLOCK * (SIZE // len(BLOCK) + 1))[:SIZE]
WINDOWS = os.name == "nt"


class Site(http.server.BaseHTTPRequestHandler):
    """Serves the update, and a slow file that can be continued."""
    protocol_version = "HTTP/1.1"
    manifest = b""
    bundle = b""
    slow = 1.0

    def log_message(self, *a):
        pass

    def do_HEAD(self):
        self.answer(False)

    def do_GET(self):
        self.answer(True)

    def answer(self, body):
        path = self.path.split("?")[0]
        data = {"/latest.json": self.manifest, "/bundle": self.bundle, "/file.bin": FILE}.get(path)
        if data is None:
            return self.send_error(404)
        start, end, status = 0, len(data) - 1, 200
        r = self.headers.get("Range", "")
        if r.startswith("bytes=") and path == "/file.bin":
            a, _, b = r[6:].partition("-")
            start, end, status = int(a or 0), int(b) if b else end, 206
        self.send_response(status)
        self.send_header("Content-Length", str(end - start + 1))
        self.send_header("ETag", '"adm"')
        if path == "/file.bin":
            self.send_header("Accept-Ranges", "bytes")
        if status == 206:
            self.send_header("Content-Range", f"bytes {start}-{end}/{len(data)}")
        self.end_headers()
        if not body:
            return
        try:
            for at in range(start, end + 1, 65536):
                self.wfile.write(data[at:min(at + 65536, end + 1)])
                if path == "/file.bin":
                    time.sleep(0.12 * Site.slow)
        except OSError:
            self.close_connection = True


def until(what, check, seconds=90):
    end = time.time() + seconds
    while time.time() < end:
        got = check()
        if got:
            return got
        time.sleep(0.3)
    if WINDOWS:
        ask = "Get-Process adm*, *setup* | Format-Table Id, Name, Path; (Get-Item '%s').VersionInfo | Format-List FileVersion; Get-ChildItem $env:APPDATA/ADM" % a.app
        subprocess.run(["powershell", "-NoProfile", "-Command", ask])
    raise SystemExit(f"FAILED: {what} (waited {seconds} s)\n{logs()[-3000:]}")


def logs():
    return "".join(f.read_text(errors="replace") for f in sorted((DATA / "logs").glob("*")))


def stop():
    """Ends the ADM of this trial and no other."""
    try:
        pid = json.loads((DATA / "ipc.json").read_text())["pid"]
    except (OSError, ValueError):
        return
    if WINDOWS:
        subprocess.run(["taskkill", "/F", "/PID", str(pid)], capture_output=True)
    else:
        subprocess.run(["kill", str(pid)], capture_output=True)
    time.sleep(2)


p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
for name in ("app", "host", "bundle", "platform", "version", "key"):
    p.add_argument(f"--{name}", required=True)
p.add_argument("--other-key")
p.add_argument("--port", type=int, default=18790)
a = p.parse_args()

work = pathlib.Path(tempfile.mkdtemp(prefix="adm-update-"))
DATA, DOWNLOADS = work / "data", work / "downloads"
env = dict(os.environ, ADM_DATA_DIR=str(DATA))
if WINDOWS:
    DATA = pathlib.Path(os.environ["APPDATA"]) / "ADM"
    del env["ADM_DATA_DIR"]
    # The installer makes the folder: the browser helper keeps its log there.
    if (DATA / "prism.db").exists():
        sys.exit(f"FAILED: {DATA} is there already; this is only for a computer without ADM")
for d in (DATA, DOWNLOADS, work / "home"):
    d.mkdir(exist_ok=True)
if sys.platform == "darwin":
    env["HOME"] = str(work / "home")
Site.bundle = pathlib.Path(a.bundle).read_bytes()
site = http.server.ThreadingHTTPServer(("127.0.0.1", a.port), Site)
threading.Thread(target=site.serve_forever, daemon=True).start()
base = f"http://127.0.0.1:{a.port}"


def offer(key, signed_for):
    copy = work / "bundle"
    shutil.copyfile(a.bundle, copy)
    os.environ["TAURI_SIGNING_PRIVATE_KEY_PATH"] = str(pathlib.Path(key).resolve())
    sig = release.sign(copy, signed_for)
    Site.manifest = json.dumps({"version": a.version, "notes": "", "platforms": {a.platform: {"signature": sig, "url": f"{base}/bundle"}}}).encode()


def start():
    (DATA / "ipc.json").unlink(missing_ok=True)
    subprocess.Popen([a.app, "--background"], env=env, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    until("ADM starts", (DATA / "ipc.json").exists)


runs = lambda: logs().count("trying updates: this is version")
refused = lambda: logs().count("trying updates: refused")
try:
    start()
    until("it says its version", runs)
    if f"this is version {a.version}" in logs():
        raise SystemExit("FAILED: the installed ADM has the new version already")
    stop()
    db = sqlite3.connect(DATA / "prism.db")
    own = {"general": {"showCaptureDialog": False, "showCompletionDialog": False}, "downloads": {"defaultDir": str(DOWNLOADS), "useCategoryFolders": False}, "onboardingDone": True}
    db.execute("INSERT OR REPLACE INTO settings(key, value) VALUES ('settings', ?)", (json.dumps(own),))
    db.commit()
    db.close()
    start()
    until("it starts again", lambda: runs() == 2)

    if a.other_key:
        for what, key, v in (("another key", a.other_key, a.version), ("another version", a.key, "1.0.0")):
            n = refused()
            offer(key, v)
            (DATA / "try-update").touch()
            until(f"a file signed with {what} is refused", lambda: refused() > n)
            print(f"refused: signed with {what}: {logs().rsplit('trying updates: refused: ', 1)[1].splitlines()[0]}")
        if runs() != 2:
            raise SystemExit("FAILED: it restarted although the file was refused")

    host = subprocess.Popen([a.host, "chrome-extension://fdmhgkhlbjbbhkcmnjhgbmpcjdpigblm/"], stdin=subprocess.PIPE, stdout=subprocess.PIPE, env=env)

    def ask(msg):
        data = json.dumps(msg).encode()
        host.stdin.write(struct.pack("=I", len(data)) + data)
        host.stdin.flush()
        return json.loads(host.stdout.read(struct.unpack("=I", host.stdout.read(4))[0]))

    assert ask({"id": "1", "type": "hello", "protocol": 1, "browser": "chrome"})["ok"]
    r = ask({"id": "2", "type": "download", "url": f"{base}/file.bin", "referrer": f"{base}/", "filename": "file.bin", "method": "GET"})
    assert r["accepted"], r
    host.stdin.close()
    file = DOWNLOADS / "file.bin"
    until("the download begins", lambda: any(DOWNLOADS.iterdir()), 30)
    time.sleep(2)

    offer(a.key, a.version)
    (DATA / "try-update").touch()
    t = time.time()
    until("the new version starts", lambda: f"this is version {a.version}" in logs(), 240)
    print(f"updated to {a.version} in {time.time() - t:.0f} s")
    if file.exists() and hashlib.sha256(file.read_bytes()).digest() == hashlib.sha256(FILE).digest():
        raise SystemExit("FAILED: the download was over before the update, nothing was tried")
    Site.slow = 0.05
    until("the download goes on and ends", lambda: file.exists() and file.stat().st_size == SIZE and len(list(DOWNLOADS.iterdir())) == 1, 120)
    if hashlib.sha256(file.read_bytes()).digest() != hashlib.sha256(FILE).digest():
        raise SystemExit("FAILED: the downloaded file isn't whole")
    print("the download went on after the update and is whole")
    print("UPDATE PASSED")
finally:
    stop()
    site.shutdown()
    shutil.rmtree(work, ignore_errors=True)
    if WINDOWS:
        shutil.rmtree(DATA, ignore_errors=True)
