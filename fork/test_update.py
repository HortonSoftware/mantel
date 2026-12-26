"""python -B -m unittest test_update, in this folder. Uses throwaway repositories and builds nothing."""

import json
import subprocess
import tempfile
import tomllib
import unittest
from pathlib import Path
from unittest import mock

import update as u

CONFIG = """
[general]
name = "Ola"
welcomed = true
clock = "auto"
[bar]
hide = "covered"
order = ["pill", "apps"]
pins = ["C:\\\\Secret\\\\app.exe"]
icon_size = 26.0
[bar.icons]
app = "C:\\\\x.png"
[weather]
units = "celsius"
[weather.town]
name = "Home"
lat = 51.7
[feeds]
github = "me"
calendars = ["https://calendar.example/private-token/basic.ics"]
clipboard = true
[ai]
sources = ["https://ai.example/key"]
[ai.accounts]
"me@example.com" = "bar"
[future]
flag = true
"""


class Settings(unittest.TestCase):
    def test_nothing_private_is_published(self):
        text = u.public_settings(CONFIG)
        for secret in ["Ola", "welcomed", "Secret", "x.png", "Home", "51.7", "github", "calendar.example", "ai.example", "me@example"]:
            self.assertNotIn(secret, text)
        kept = tomllib.loads(text)
        self.assertEqual(kept["bar"], {"hide": "covered", "order": ["pill", "apps"], "icon_size": 26.0})
        self.assertEqual(kept["feeds"], {"clipboard": True})
        self.assertNotIn("future", kept)


class Looking(unittest.TestCase):
    def setUp(self):
        tmp = tempfile.TemporaryDirectory(ignore_cleanup_errors=True)
        self.addCleanup(tmp.cleanup)
        self.dir = Path(tmp.name)
        self.root = self.dir / "root"
        self.root.mkdir()
        self.config = self.dir / "config.toml"
        self.config.write_text(CONFIG)
        self.upstream = self.work("upstream")
        self.commit(self.upstream, "Cargo.toml", '[workspace.package]\nversion = "0.6.0"\n', "Start")
        self.commit(self.upstream, "a.rs", "one\n", "One")
        self.fork = self.dir / "fork.git"
        u.git(self.dir, "clone", "-q", "--bare", self.upstream, self.fork)
        self.mine = self.dir / "mine"
        u.git(self.dir, "clone", "-q", self.fork, self.mine)
        self.who(self.mine)
        # The updater's own clone commits as whoever uses the PC.
        u.git(self.root, "init", "-q", "source")
        self.who(self.root / "source")
        self.builds = []
        self.broken = False

    def who(self, repo):
        u.git(repo, "config", "user.name", "Test")
        u.git(repo, "config", "user.email", "test@example.com")

    def work(self, name):
        repo = self.dir / name
        u.git(self.dir, "init", "-q", "-b", "main", repo)
        self.who(repo)
        return repo

    def commit(self, repo, name, text, message):
        (repo / name).parent.mkdir(exist_ok=True)
        (repo / name).write_text(text)
        u.git(repo, "add", name)
        u.git(repo, "commit", "-q", "-m", message)
        return u.git(repo, "rev-parse", "HEAD")

    def push(self, name, text, message):
        u.git(self.mine, "pull", "-q", "--rebase", "origin", "main")
        self.commit(self.mine, name, text, message)
        u.git(self.mine, "push", "-q", "origin", "HEAD:main")

    def builder(self, root, repo, version):
        self.builds.append(version)
        if self.broken:
            raise RuntimeError("no")
        exe = root / "built.exe"
        exe.write_text(version)
        return exe

    def look(self, **more):
        with open(self.dir / "log", "a") as log, u.contextlib.redirect_stdout(log), u.contextlib.redirect_stderr(log):
            return u.update(self.root, str(self.fork), str(self.upstream), self.config, self.builder, **more)

    def tip(self):
        return u.git(self.fork, "rev-parse", "main")

    def test_the_original_is_merged_built_and_pushed(self):
        first = self.look()
        self.assertEqual((first["trouble"], first["ready"]["commit"], len(self.builds)), (None, self.tip(), 1))
        self.assertIn("covered", u.git(self.fork, "show", "main:" + u.SETTINGS))
        self.assertEqual(self.look()["ready"], first["ready"])
        self.push("mine.rs", "mine\n", "Mine")
        new = self.commit(self.upstream, "a.rs", "two\n", "Two")
        second = self.look()
        self.assertTrue(u.holds(self.fork, "merge-base", "--is-ancestor", new, "main"))
        self.assertEqual(u.git(self.fork, "show", "main:mine.rs"), "mine")
        self.assertEqual(second["ready"]["notes"], ["# From your fork", "Mine", "# From Smooth", "Two"])
        number = [int(v.split(".")[2]) for v in self.builds]
        self.assertEqual((len(number), number[0] < number[1]), (2, True))
        self.assertEqual((self.root / "ready/smooth.exe").read_text(), self.builds[1])

    def test_settings_are_pushed_without_a_build(self):
        self.look()
        before = self.tip()
        self.config.write_text(CONFIG.replace("covered", "always"))
        self.look()
        self.assertEqual((len(self.builds), self.tip() != before), (1, True))
        self.assertIn('hide = "always"', u.git(self.fork, "show", "main:" + u.SETTINGS))

    def test_with_a_conflict_the_fork_still_builds(self):
        self.look()
        self.push("a.rs", "mine\n", "Mine")
        self.commit(self.upstream, "a.rs", "theirs\n", "Theirs")
        s = self.look()
        self.assertIn("a.rs", s["trouble"])
        self.assertEqual((len(self.builds), s["ready"]["notes"]), (2, ["# From your fork", "Mine"]))
        self.assertEqual(u.git(self.fork, "show", "main:a.rs"), "mine")
        self.commit(self.upstream, "a.rs", "mine\n", "The same")
        self.assertIsNone(self.look()["trouble"])

    def test_what_does_not_build_is_not_pushed_and_not_tried_again(self):
        good = self.look()
        before = self.tip()
        self.commit(self.upstream, "a.rs", "bad\n", "Bad")
        self.broken = True
        s = self.look()
        self.assertEqual((bool(s["trouble"]), s["ready"], self.tip(), len(self.builds)), (True, good["ready"], before, 2))
        # Settings and changes of the fork go on without the original.
        self.config.write_text(CONFIG.replace("covered", "always"))
        self.assertEqual((bool(self.look()["trouble"]), len(self.builds)), (True, 2))
        self.assertIn('hide = "always"', u.git(self.fork, "show", "main:" + u.SETTINGS))
        self.assertEqual(u.git(self.fork, "show", "main:a.rs"), "one")
        self.broken = False
        self.assertIsNone(self.look(again=True)["trouble"])
        self.assertEqual(u.git(self.fork, "show", "main:a.rs"), "bad")

    def test_a_failed_build_is_tried_again_the_next_day(self):
        self.broken = True
        self.look()
        self.broken = False
        self.assertIsNotNone(self.look()["trouble"])
        status = u.load(self.root)
        status["failed"] = {k: t - u.REST for k, t in status["failed"].items()}
        u.write(self.root / "status.json", json.dumps(status))
        self.assertIsNone(self.look()["trouble"])

    def test_it_goes_on_after_a_shutdown_in_the_middle(self):
        self.look()
        self.commit(self.upstream, "new.rs", "new\n", "New")
        repo = self.root / "source"
        for left in [".git/index.lock", ".git/refs/remotes/origin/main.lock", "new.rs"]:
            (repo / left).write_text("left")
        s = self.look()
        self.assertEqual((s["trouble"], s["offline"]), (None, False))
        self.assertEqual(u.git(self.fork, "show", "main:new.rs"), "new")

    def test_a_new_updater_comes_first_and_only_if_it_works(self):
        (self.root / "update.py").write_text("old")
        tests = "import unittest\nimport update\nclass T(unittest.TestCase):\n    def test(self): self.assertTrue(update.GOOD)\n"
        self.push("fork/test_update.py", tests, "Tests")
        self.push("fork/update.py", "def (", "Broken")
        self.assertIn("update.py", self.look()["trouble"])
        self.assertEqual((self.root / "update.py").read_text(), "old")
        self.push("fork/update.py", "GOOD = True\n", "Mended")
        self.broken = True
        with self.assertRaises(u.Renewed):
            self.look()
        self.assertEqual((self.root / "update.py").read_text(), "GOOD = True\n")

    def test_without_the_line_of_hearth(self):
        calls = []

        def run(*args, **_):
            calls.append(args)
            if len(calls) == 1:
                raise subprocess.CalledProcessError(75, args)

        with mock.patch.object(u, "run", run), mock.patch.object(u.shutil, "which", lambda n: n):
            u.cargo("build", repo=self.mine, env={})
        self.assertEqual(calls, [("hearth", "run", "--", "cargo", "build"), ("cargo", "build")])

    def test_no_network_is_no_trouble(self):
        good = self.look()
        self.upstream.rename(self.dir / "away")
        s = self.look()
        self.assertEqual((s["offline"], s["trouble"], s["ready"]), (True, None, good["ready"]))
        self.assertEqual(json.loads((self.root / "status.json").read_text()), s)

    def test_the_number_is_only_in_the_working_copy(self):
        repo = self.mine
        self.commit(repo, "Cargo.lock", '[[package]]\nname = "smooth-core"\nversion = "0.6.0"\n\n[[package]]\nname = "toml"\nversion = "0.6.0"\n', "Lock")
        u.set_version(repo, "0.6.9")
        self.assertIn('version = "0.6.9"', (repo / "Cargo.toml").read_text())
        self.assertEqual((repo / "Cargo.lock").read_text().count("0.6.9"), 1)


if __name__ == "__main__":
    unittest.main()
