"""python3 -m unittest scripts/test_release.py (Tauri's own signer and a throwaway key are used)."""
import json
import os
import pathlib
import subprocess
import tempfile
import unittest

import release

URL = "https://github.com/a/adm-releases/releases/latest/download/latest.json"


def new_key(folder, name):
    key = pathlib.Path(folder) / name
    subprocess.run(["npx", "tauri", "signer", "generate", "--ci", "-p", "test", "-w", str(key)], check=True, capture_output=True, cwd=release.ROOT / "app")
    return key, key.with_name(name + ".pub").read_text().strip()


class Release(unittest.TestCase):
    @classmethod
    def setUpClass(cls):
        cls.dir = tempfile.TemporaryDirectory()
        cls.key, cls.pub = new_key(cls.dir.name, "own")
        cls.other, cls.other_pub = new_key(cls.dir.name, "other")
        os.environ["TAURI_SIGNING_PRIVATE_KEY_PASSWORD"] = "test"

    @classmethod
    def tearDownClass(cls):
        cls.dir.cleanup()

    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.addCleanup(self.tmp.cleanup)
        self.src, self.out = pathlib.Path(self.tmp.name) / "in", pathlib.Path(self.tmp.name) / "out"
        self.src.mkdir()
        os.environ["TAURI_SIGNING_PRIVATE_KEY_PATH"] = str(self.key)

    def put(self, *names):
        for n in names:
            (self.src / n).write_bytes(n.encode())

    def gather(self, v="2.0.0", **kw):
        return release.gather([self.src], self.out, v, self.pub, URL, "News", **kw)

    def test_files_are_signed_and_listed(self):
        self.put("ADM_2.0.0_aarch64.app.tar.gz", "ADM_2.0.0_aarch64.dmg", "ADM_2.0.0_x64-setup.exe", "notes.txt")
        have, missing = self.gather()
        self.assertEqual(have, ["darwin-aarch64", "windows-x86_64"])
        self.assertEqual(missing, ["darwin-x86_64", "linux-x86_64"])
        made = json.loads((self.out / "latest.json").read_text())
        self.assertEqual((made["version"], made["notes"], sorted(made["platforms"])), ("2.0.0", "News", have))
        mac = made["platforms"]["darwin-aarch64"]
        self.assertEqual(mac["url"], "https://github.com/a/adm-releases/releases/download/v2.0.0/ADM_2.0.0_aarch64.app.tar.gz")
        release.check_signature("x", mac["signature"], self.pub, "2.0.0")
        self.assertEqual(
            sorted(p.name for p in self.out.iterdir()),
            ["ADM_2.0.0_aarch64.app.tar.gz", "ADM_2.0.0_aarch64.dmg", "ADM_2.0.0_x64-setup.exe", "SHA256SUMS.txt", "latest.json"],
        )
        self.assertEqual(subprocess.run(["shasum", "-a", "256", "-c", "SHA256SUMS.txt"], cwd=self.out, capture_output=True).returncode, 0)

    def test_what_does_not_belong_stops_it(self):
        for wrong in ["ADM_1.9.0_x64.dmg", "Prism_2.0.0_aarch64.dmg", "ADM_2.0.0_arm64-setup.exe"]:
            self.put("ADM_2.0.0_aarch64.app.tar.gz", wrong)
            with self.assertRaisesRegex(release.Stop, "is no file of ADM 2.0.0"):
                self.gather()
            (self.src / wrong).unlink()
            self.assertFalse(self.out.exists())
        (self.src / "ADM_2.0.0_aarch64.app.tar.gz").unlink()
        self.put("ADM_2.0.0_aarch64.dmg")
        with self.assertRaisesRegex(release.Stop, "nothing to update from"):
            self.gather()

    def test_another_key_is_noticed(self):
        self.put("ADM_2.0.0_aarch64.app.tar.gz")
        os.environ["TAURI_SIGNING_PRIVATE_KEY_PATH"] = str(self.other)
        with self.assertRaisesRegex(release.Stop, "another key"):
            self.gather()

    def test_a_signature_for_another_version_is_noticed(self):
        self.put("ADM_2.0.0_aarch64.app.tar.gz")
        with self.assertRaisesRegex(release.Stop, "isn't for version 2.0.0"):
            self.gather(signer=lambda p, v: release.sign(p, "1.0.0"))

    def test_only_a_github_release_is_an_address(self):
        self.assertEqual(release.repo_of(URL), "a/adm-releases")
        for bad in ["http://github.com/a/b/releases/latest/download/latest.json", "https://github.com.evil.net/a/b/releases/latest/download/latest.json"]:
            self.assertRaises(release.Stop, release.repo_of, bad)
        self.assertRaises(release.Stop, release.updater, {"plugins": {"updater": {"pubkey": "", "endpoints": []}}})

    def test_notes_of_one_version(self):
        text = "# ADM\n\n## 2.0.0\n\n* New.\n\n### More\n\nx\n\n## 1.0.0\n\nOld.\n"
        self.assertEqual(release.notes("2.0.0", text), "* New.\n\n### More\n\nx")
        self.assertEqual(release.notes("1.0.0", text), "Old.")
        self.assertRaises(release.Stop, release.notes, "2.0", text)

    def test_the_repository_agrees_on_its_version(self):
        self.assertRegex(release.version(), r"^\d+\.\d+\.\d+$")


if __name__ == "__main__":
    unittest.main()
