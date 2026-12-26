"""Keeps StephenSHorton/smooth on top of fursonek/smooth. See fork/README.md.

Runs from %LOCALAPPDATA%\\Programs\\SmoothFork, started by Smooth itself. It merges the main branch of the
original into the fork, saves the settings of this PC there, builds, tests, and only then pushes.
"""

import contextlib
import datetime
import hashlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time
import tomllib
import traceback
from pathlib import Path

LOCAL = Path(os.environ.get("LOCALAPPDATA", Path.home() / "AppData/Local"))
ROOT = LOCAL / "Programs/SmoothFork"
CONFIG = LOCAL / "Smooth/config.toml"
FORK = "https://github.com/StephenSHorton/smooth.git"
UPSTREAM = "https://github.com/fursonek/smooth.git"
PAGE = "https://github.com/StephenSHorton/smooth"
SETTINGS = "fork/settings.toml"
# A build that failed is tried again after this long: it may have been the network or a full disk.
REST = 24 * 3600
# Changes to these alone need no new program.
NO_BUILD = [SETTINGS, "fork/README.md", "fork/update.py", "fork/test_update.py"]
NO_BUILD += ["README.md", "CHANGELOG.md", "CONTRIBUTING.md", "docs", "film", ".github"]

# The fork is public. Switches and numbers may go there, but of the texts and lists only these:
# names, towns, calendar addresses, accounts and lists of apps stay on this PC.
SECTIONS = ["general", "look", "bar", "home", "weather", "search", "alerts", "games", "feeds", "ai"]
TEXTS = {
    "general": ["language", "size", "clock"],
    "look": ["theme", "glass", "accent", "font", "style", "speed"],
    "bar": ["edge", "order", "apps_on", "hide", "disk"],
    "weather": ["units"],
    "search": ["engine"],
    "alerts": ["agents"],
    "ai": ["number", "count", "detail"],
}


class Renewed(Exception):
    """There is a newer updater in place, which should do the work."""


class Offline(Exception):
    """GitHub does not answer. No reason to bother anybody."""


def run(*args, cwd, env=None, timeout=300):
    return subprocess.run(
        [str(a) for a in args],
        cwd=cwd,
        env=env,
        timeout=timeout,
        check=True,
        text=True,
        encoding="utf8",
        errors="replace",
        stdin=subprocess.DEVNULL,
        stdout=subprocess.PIPE,
        stderr=sys.stderr if hasattr(sys.stderr, "fileno") else None,
        creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0),
    ).stdout.strip()


def git(repo, *args, timeout=300):
    return run("git", *args, cwd=repo, timeout=timeout)


def holds(repo, *args):
    """Whether a git question is answered with yes. Anything but yes or no is an error."""
    code = subprocess.run(
        ["git", *args], cwd=repo, stdin=subprocess.DEVNULL, creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0)
    ).returncode
    if code not in (0, 1):
        raise RuntimeError(f"git {args[0]} ended with {code}")
    return code == 0


def write(path, text):
    tmp = path.with_name(path.name + ".new")
    tmp.write_text(text, encoding="utf8", newline="\n")
    tmp.replace(path)


def public_settings(text):
    """The settings that may be seen by everybody, as TOML."""
    config = tomllib.loads(text)
    out = ["# Written by fork/update.py from the PC. A new installation starts with these."]
    for section in SECTIONS:
        lines = []
        for key, value in config.get(section, {}).items():
            if key == "welcomed":
                # Another PC has not seen the welcome, which offers to start with Windows.
                continue
            named = key in TEXTS.get(section, [])
            plain = isinstance(value, (bool, int, float))
            words = isinstance(value, str) or isinstance(value, list) and all(isinstance(v, str) for v in value)
            if re.fullmatch(r"\w+", key) and (plain or named and words):
                # JSON writes these types the way TOML does.
                lines.append(f"{key} = {json.dumps(value, ensure_ascii=False)}")
        if lines:
            out += ["", f"[{section}]", *lines]
    return "\n".join(out) + "\n"


def clean(repo):
    git(repo, "checkout", "-q", "--force", "--detach", "origin/main")
    git(repo, "clean", "-ffdxq")


def checkout(root, fork, upstream):
    """A clone of its own, so that nobody's work is ever in the way."""
    repo = root / "source"
    if not (repo / ".git").exists():
        git(root, "init", "-q", repo)
    # Only one updater runs at a time, so these are left from one that was cut off, by a shutdown for example.
    for left in [*(repo / ".git").rglob("*.lock"), repo / ".git/MERGE_HEAD"]:
        left.unlink(missing_ok=True)
    for name, url in [("origin", fork), ("upstream", upstream)]:
        try:
            git(repo, "fetch", "-q", "--no-tags", url, f"+refs/heads/main:refs/remotes/{name}/main", timeout=900)
        except (subprocess.CalledProcessError, subprocess.TimeoutExpired) as error:
            raise Offline(url) from error
    clean(repo)
    return repo


def renew(root, repo):
    """Before anything else, so that a mended updater never depends on the broken one. Returns what is wrong with it."""
    mine, new = root / "update.py", repo / "fork/update.py"
    if not mine.is_file() or not new.is_file():
        return None
    text = new.read_text(encoding="utf8")
    if text == mine.read_text(encoding="utf8"):
        return None
    try:
        run(sys.executable, "-B", "-m", "unittest", "-q", "test_update", cwd=repo / "fork", timeout=600)
    except (subprocess.CalledProcessError, subprocess.TimeoutExpired):
        return "The new fork/update.py does not pass its tests, so the one before goes on"
    write(mine, text)
    raise Renewed


def merge(repo):
    """Take what is new in the original. Returns what is in the way, if anything is."""
    tip = git(repo, "rev-parse", "upstream/main")
    if holds(repo, "merge-base", "--is-ancestor", tip, "HEAD"):
        return None
    try:
        git(repo, "merge", "-q", "--no-ff", "-m", f"Merge fursonek/smooth main at {tip[:12]}", tip)
    except subprocess.CalledProcessError:
        files = git(repo, "diff", "--name-only", "--diff-filter=U").split()
        if (repo / ".git/MERGE_HEAD").exists():
            git(repo, "merge", "--abort")
        if not files:
            raise
        return "Smooth and your fork changed the same lines in " + ", ".join(Path(f).name for f in files[:4])
    return None


def save_settings(repo, config):
    if not config.is_file():
        return
    try:
        text = public_settings(config.read_text(encoding="utf-8-sig"))
    except (OSError, ValueError) as error:
        print("Settings not saved:", error)
        return
    path = repo / SETTINGS
    if path.exists() and path.read_text(encoding="utf8") == text:
        return
    path.parent.mkdir(exist_ok=True)
    write(path, text)
    git(repo, "add", SETTINGS)
    if not holds(repo, "diff", "--cached", "--quiet"):
        git(repo, "commit", "-q", "-m", "Save the settings of the PC")


def sources(repo):
    """Stands for all that a build depends on."""
    lines = git(repo, "ls-tree", "-r", "HEAD", "--", ".").splitlines()
    skip = tuple(f"{p}/" for p in NO_BUILD)
    kept = [line for line in lines if not (line.split("\t")[1] + "/").startswith(skip)]
    return hashlib.sha256("\n".join(kept).encode()).hexdigest()


def set_version(repo, version):
    """Only in the working copy: a committed number would clash with every release of the original."""
    cargo = repo / "Cargo.toml"
    text, n = re.subn(r'(?m)^version = "[\d.]+"$', f'version = "{version}"', cargo.read_text(encoding="utf8"), count=1)
    lock = repo / "Cargo.lock"
    locked, m = re.subn(
        r'(name = "smooth-\w+"\nversion = )"[\d.]+"', rf'\g<1>"{version}"', lock.read_text(encoding="utf8")
    )
    if n != 1 or not m:
        raise RuntimeError("The version was not found in Cargo.toml and Cargo.lock")
    cargo.write_text(text, encoding="utf8", newline="\n")
    lock.write_text(locked, encoding="utf8", newline="\n")


def fork_version(repo):
    major, minor = tomllib.loads((repo / "Cargo.toml").read_text(encoding="utf8"))["workspace"]["package"][
        "version"
    ].split(".")[:2]
    # Grows with every commit, so a later build is always the newer one.
    return f"{major}.{minor}.{git(repo, 'rev-list', '--count', 'HEAD')}"


def cargo(*args, repo, env):
    exe = shutil.which("cargo") or Path.home() / ".cargo/bin/cargo.exe"
    if hearth := shutil.which("hearth"):
        try:
            # Its line for heavy work may be long.
            run(hearth, "run", "--", exe, *args, cwd=repo, env=env, timeout=12 * 3600)
            return
        except subprocess.CalledProcessError as error:
            if error.returncode != 75:
                raise
            print("Hearth did not run it, so it runs without", flush=True)
    run(exe, *args, cwd=repo, env=env, timeout=2 * 3600)


def build(root, repo, version):
    env = dict(os.environ, CARGO_TARGET_DIR=str(root / "target"), SMOOTH_FORK_PYTHON=sys.executable)
    set_version(repo, version)
    try:
        # What is decided without asking Windows. The other tests want the sound, the keys and the screen of the PC.
        tests = ["-p", "smooth-core", "-p", "smooth-motion", "-p", "smooth-shapes"]
        cargo("test", "-q", "--locked", "-j", "8", *tests, repo=repo, env=env)
        cargo("build", "--release", "--locked", "-j", "8", "-p", "smooth-shell", repo=repo, env=env)
    finally:
        git(repo, "checkout", "-q", "--", "Cargo.toml", "Cargo.lock")
    exe = root / "target/release/smooth.exe"
    verify(exe, version)
    return exe


def verify(exe, version):
    with tempfile.TemporaryDirectory() as scratch:
        env = dict(os.environ, SMOOTH_HOME=scratch, SMOOTH_TEST="1")
        if run(exe, "--version", cwd=scratch, env=env, timeout=60) != f"Smooth {version}":
            raise RuntimeError("The program does not say its version")
        # Draws into files, without touching the screen.
        for view in ["bar", "home", "settings-bar"]:
            picture = Path(scratch) / f"{view}.png"
            run(exe, "--render", view, picture, cwd=scratch, env=env, timeout=120)
            if picture.stat().st_size < 1000:
                raise RuntimeError(f"The program does not draw {view}")


def news(repo, built, head):
    """What is new since the last build, newest first, for the list in the pill."""
    if not built or not holds(repo, "merge-base", "--is-ancestor", built, head):
        return []
    log = ["log", "--no-merges", "--format=%s"]
    # Without what a conflict has kept out.
    taken = git(repo, "merge-base", head, "upstream/main")
    theirs = git(repo, *log, f"{built}..{taken}").splitlines()
    ours = git(repo, *log, f"{built}..{head}", "^upstream/main", "--", ".", f":(exclude){SETTINGS}").splitlines()
    notes = ["# From your fork", *ours[:20]] if ours else []
    return notes + (["# From Smooth", *theirs[:35]] if theirs else [])


def load(root):
    try:
        return json.loads((root / "status.json").read_text(encoding="utf8"))
    except (OSError, ValueError):
        return {}


def update(root=ROOT, fork=FORK, upstream=UPSTREAM, config=CONFIG, builder=build, *, again=False):
    """One look. Returns what is kept in status.json."""
    status = load(root)
    ready = status.get("ready")
    if not (root / "ready/smooth.exe").is_file():
        ready = None
    built = (ready or {}).get("commit")
    now = time.time()
    failed = {k: t for k, t in (status.get("failed") or {}).items() if now - t < REST and not again}
    offline = False
    try:
        repo = checkout(root, fork, upstream)
        wrong = renew(root, repo)
        base = git(repo, "rev-parse", "origin/main")
        trouble = exe = None
        # Should the original not build, the fork still goes on without what is new there.
        for original in (True, False):
            merged = False
            if original:
                trouble = merge(repo)
                merged = git(repo, "rev-parse", "HEAD") != base
            save_settings(repo, config)
            head, key = git(repo, "rev-parse", "HEAD"), sources(repo)
            print("Fork", base[:12], "result", head[:12], "with the original" if merged else "", trouble or "", flush=True)
            if key == (ready or {}).get("sources"):
                break
            if key not in failed:
                try:
                    version = fork_version(repo)
                    exe = builder(root, repo, version)
                    if git(repo, "status", "--porcelain", "--untracked-files=no") or git(repo, "rev-parse", "HEAD") != head:
                        raise RuntimeError("The build changed the sources")
                    break
                except Exception:
                    traceback.print_exc()
                    exe, failed[key] = None, now
            trouble = "The newest changes could not be built. You keep the version you have"
            if not merged:
                break
            clean(repo)
        if head != base:
            # Refused if somebody else has pushed meanwhile. The next look takes that in.
            git(repo, "push", "-q", fork, f"{head}:refs/heads/main")
        if exe:
            (root / "ready").mkdir(exist_ok=True)
            copy = root / "ready/smooth.new"
            shutil.copyfile(exe, copy)
            data = copy.read_bytes()
            copy.replace(root / "ready/smooth.exe")
            ready = {
                "commit": head,
                "sources": key,
                "version": version,
                "sha256": hashlib.sha256(data).hexdigest(),
                "size": len(data),
                "notes": news(repo, built, head),
                "page": f"{PAGE}/compare/{built}...{head}" if built else f"{PAGE}/commits/main",
            }
        trouble = wrong or trouble
    except Renewed:
        raise
    except Offline as error:
        print("No answer from", error, flush=True)
        offline, trouble = True, status.get("trouble")
    except Exception:
        traceback.print_exc()
        trouble = "The fork could not be brought up to date. It is tried again later"
    status = {
        "ready": ready,
        "trouble": trouble,
        "offline": offline,
        "failed": failed,
        "looked": datetime.datetime.now().astimezone().isoformat(timespec="seconds"),
    }
    write(root / "status.json", json.dumps(status, indent=1, ensure_ascii=False) + "\n")
    return status


@contextlib.contextmanager
def alone(root, patience=3 * 3600):
    """One at a time. Whoever comes second waits, and then finds the work done."""
    import msvcrt

    with (root / "update.lock").open("a+b") as lock:
        since = time.monotonic()
        while True:
            try:
                lock.seek(0)
                msvcrt.locking(lock.fileno(), msvcrt.LK_NBLCK, 1)
                break
            except OSError:
                if time.monotonic() - since > patience:
                    raise
                time.sleep(2)
        try:
            yield
        finally:
            lock.seek(0)
            msvcrt.locking(lock.fileno(), msvcrt.LK_UNLCK, 1)


def main():
    if sys.argv[1:] == ["status"]:
        print(json.dumps(load(ROOT), indent=1, ensure_ascii=False))
        return
    if sys.argv[1:] not in (["auto"], ["update"]):
        sys.exit("update.py status | update")
    os.environ.update(GIT_TERMINAL_PROMPT="0", GCM_INTERACTIVE="Never")
    ROOT.mkdir(parents=True, exist_ok=True)
    # Smooth starts the next look with this one.
    write(ROOT / "python.txt", sys.executable)
    log = ROOT / "update.log"
    status = None
    with alone(ROOT):
        if log.exists() and log.stat().st_size > 2_000_000:
            log.replace(ROOT / "update.old.log")
        with (
            log.open("a", encoding="utf8", buffering=1) as stream,
            contextlib.redirect_stdout(stream),
            contextlib.redirect_stderr(stream),
        ):
            print("\n" + datetime.datetime.now().astimezone().isoformat(timespec="seconds"), flush=True)
            with contextlib.suppress(Renewed):
                status = update(again=sys.argv[1] == "update")
    if status is None:
        flags = getattr(subprocess, "CREATE_NO_WINDOW", 0) if sys.argv[1] == "auto" else 0
        sys.exit(subprocess.run([sys.executable, "-I", "-B", ROOT / "update.py", sys.argv[1]], creationflags=flags).returncode)
    if sys.argv[1] == "update":
        ready = status.get("ready") or {}
        print("Ready:", ready.get("version"), (ready.get("commit") or "")[:12])
        if status.get("trouble"):
            sys.exit(f"{status['trouble']}. See {log}")


if __name__ == "__main__":
    main()
