#!/usr/bin/env python3
"""ADM's releases, made on the Mac that has the update key.

    scripts/release.py check                     is everything in the repository ready?
    scripts/release.py gather <folder>... --out dist-release
                                                 checks, copies and signs the files of all systems
    scripts/release.py draft dist-release        puts them on GitHub as a draft nobody else sees

A draft is made public by hand, never here. The key is read by Tauri's signer from the file that
TAURI_SIGNING_PRIVATE_KEY_PATH names, its password from TAURI_SIGNING_PRIVATE_KEY_PASSWORD.
"""
import argparse
import base64
import hashlib
import json
import os
import pathlib
import re
import shutil
import subprocess
import sys

ROOT = pathlib.Path(__file__).resolve().parent.parent
CONF = ROOT / "app/src-tauri/tauri.conf.json"
NOTES = ROOT / "docs/ADM_RELEASE_NOTES.md"

# What a release may hold: the name of a file, and the platform it updates (in latest.json).
FILES = {
    "ADM_{v}_aarch64.app.tar.gz": "darwin-aarch64",
    "ADM_{v}_x64.app.tar.gz": "darwin-x86_64",
    "ADM_{v}_x64-setup.exe": "windows-x86_64",
    "ADM_{v}_amd64.AppImage": "linux-x86_64",
    "ADM_{v}_aarch64.dmg": None,
    "ADM_{v}_x64.dmg": None,
    "ADM_{v}_x64_en-US.msi": None,
    "ADM-{v}-windows-x64-portable.zip": None,
    "ADM_{v}_amd64.deb": None,
    "ADM-{v}-1.x86_64.rpm": None,
}


class Stop(Exception):
    """Something isn't as a release needs it."""


def updater(conf=None):
    """The public key and the address in the app's config."""
    conf = conf or json.loads(CONF.read_text())
    u = conf["plugins"]["updater"]
    if not u.get("pubkey") or not u.get("endpoints"):
        raise Stop("tauri.conf.json names no update address and key: this ADM would never update")
    return u["pubkey"], u["endpoints"][0]


def repo_of(endpoint):
    m = re.fullmatch(r"https://github\.com/([^/]+/[^/]+)/releases/latest/download/latest\.json", endpoint)
    if not m:
        raise Stop(f"not the address of a GitHub release: {endpoint}")
    return m.group(1)


def version():
    """The version, the same wherever it is written."""
    found = {
        "tauri.conf.json": json.loads(CONF.read_text())["version"],
        "app/package.json": json.loads((ROOT / "app/package.json").read_text())["version"],
        "Cargo.toml": re.search(r'^version = "([^"]+)"', (ROOT / "Cargo.toml").read_text(), re.M).group(1),
    }
    if len(set(found.values())) != 1:
        raise Stop(f"the versions differ: {found}")
    return found["Cargo.toml"]


def notes(v, text=None):
    """What is new in this version."""
    text = text if text is not None else NOTES.read_text(encoding="utf-8")
    for part in ("\n" + text).split("\n## ")[1:]:
        head, _, body = part.partition("\n")
        if head.strip() == v and body.strip():
            return body.strip()
    raise Stop(f'{NOTES.name} has no "## {v}" with text under it')


def key_id(b64):
    """Which key a public key or a signature belongs to (both are minisign's text, in base64)."""
    lines = base64.b64decode(b64).decode().splitlines()
    return base64.b64decode(lines[1])[2:10]


def check_signature(name, sig, pubkey, v):
    if key_id(sig) != key_id(pubkey):
        raise Stop(f"{name} was signed with another key than the one ADM knows")
    said = base64.b64decode(sig).decode().splitlines()[2]
    if f"version:{v}" not in said.removeprefix("trusted comment: ").split("\t"):
        raise Stop(f"the signature of {name} isn't for version {v}")


def sign(path, v):
    subprocess.run(
        [shutil.which("npx"), "--prefix", str(ROOT / "app"), "tauri", "signer", "sign", "--app-version", v, str(path)],
        check=True, stdout=subprocess.DEVNULL, cwd=ROOT / "app",
    )
    sig = path.with_name(path.name + ".sig")
    text = sig.read_text().strip()
    sig.unlink()
    return text


def sha256(path):
    h = hashlib.sha256()
    with path.open("rb") as f:
        for part in iter(lambda: f.read(1 << 20), b""):
            h.update(part)
    return h.hexdigest()


def collect(folders, v):
    """The files of this version. Anything else that looks like a bundle stops the release."""
    names = {n.format(v=v): p for n, p in FILES.items()}
    ends = (".tar.gz", ".dmg", ".exe", ".msi", ".zip", ".deb", ".rpm", ".AppImage")
    found = {}
    for folder in folders:
        if not pathlib.Path(folder).is_dir():
            raise Stop(f"no folder {folder}")
        for f in sorted(pathlib.Path(folder).rglob("*")):
            if not f.is_file() or not f.name.endswith(ends):
                continue
            if f.name not in names:
                raise Stop(f"{f} is no file of ADM {v}")
            if f.name in found:
                raise Stop(f"{f.name} is there twice")
            found[f.name] = f
    if not any(names[n] for n in found):
        raise Stop("there is nothing to update from")
    return {n: (f, names[n]) for n, f in sorted(found.items())}


def gather(folders, out, v, pubkey, endpoint, text, signer=sign):
    files = collect(folders, v)
    out = pathlib.Path(out)
    if out.exists() and any(out.iterdir()):
        raise Stop(f"{out} isn't empty")
    out.mkdir(parents=True, exist_ok=True)
    base = f"https://github.com/{repo_of(endpoint)}/releases/download/v{v}/"
    platforms, sums = {}, []
    for name, (src, platform) in files.items():
        to = out / name
        shutil.copyfile(src, to)
        if platform:
            sig = signer(to, v)
            check_signature(name, sig, pubkey, v)
            platforms[platform] = {"signature": sig, "url": base + name}
        sums.append(f"{sha256(to)}  {name}")
    (out / "latest.json").write_text(json.dumps({"version": v, "notes": text, "platforms": platforms}, indent=2, ensure_ascii=False) + "\n")
    (out / "SHA256SUMS.txt").write_text("\n".join(sums) + "\n")
    missing = [p for p in FILES.values() if p and p not in platforms]
    return sorted(platforms), missing


def draft(out, v, endpoint, text):
    out = pathlib.Path(out)
    made = json.loads((out / "latest.json").read_text())["version"]
    if made != v:
        raise Stop(f"{out} holds version {made}, the repository is at {v}")
    repo, tag = repo_of(endpoint), f"v{v}"
    files = sorted(str(f) for f in out.iterdir())
    subprocess.run(["gh", "release", "create", tag, "--repo", repo, "--draft", "--title", f"ADM {v}", "--notes", text, *files], check=True)
    print(f"A draft only you can see: https://github.com/{repo}/releases\nTo publish it: gh release edit {tag} --repo {repo} --draft=false --latest")


def main():
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    s = p.add_subparsers(dest="do", required=True)
    s.add_parser("check")
    g = s.add_parser("gather")
    g.add_argument("folders", nargs="+")
    g.add_argument("--out", default="dist-release")
    s.add_parser("draft").add_argument("out")
    a = p.parse_args()
    v = version()
    pubkey, endpoint = updater()
    text, repo = notes(v), repo_of(endpoint)
    if a.do == "check":
        print(f"ADM {v} can be released to {repo}")
    elif a.do == "gather":
        if not os.environ.get("TAURI_SIGNING_PRIVATE_KEY_PATH"):
            raise Stop("TAURI_SIGNING_PRIVATE_KEY_PATH names no key")
        have, missing = gather(a.folders, a.out, v, pubkey, endpoint, text)
        print("updates for:", ", ".join(have))
        if missing:
            print("NOT in this release:", ", ".join(missing))
    else:
        draft(a.out, v, endpoint, text)


if __name__ == "__main__":
    try:
        main()
    except Stop as e:
        sys.exit(f"release: {e}")
