"""The desktop app's installers, update tests and release files on CI (.github/workflows/desktop.yml, release.yml,
mirror.yml): a deb on Linux, an NSIS installer on Windows.

  python tools/desktop/ci.py key DIR
      A throwaway updater signing key in DIR (test.key, test.key.pub), for one CI run's installers.
  python tools/desktop/ci.py build (--key DIR | --release) --version V --bundles B [--real-server | --update-test]
                                   --out DIR
      cargo tauri build, then the installers and their .sig files copied to --out. The app looks for updates at the
      mirror, when $CNB_REPO names one (see mirror), and at GitHub (src-tauri/src/sources.rs).
      --key: signed with that throwaway key, whose public half goes into the build. --update-test adds the
      update-test feature and points the updater at http://127.0.0.1:PORT/latest.json instead, after a mirror that
      is down.
      --release: the public key committed in src-tauri/tauri.conf.json and the private key in
      TAURI_SIGNING_PRIVATE_KEY (with _PASSWORD). Refuses to build if either is missing or CHANGELOG.md says
      nothing of the version, and fails if a signature was made by a key other than the committed one.
      --real-server: the app can download from BaoStock, as every --release build can and no other: for a trial by a
      person, never for a build CI starts by itself.
      An NSIS build also fails unless the installer's language files (src-tauri/nsis) define every text the
      installer uses and say what to do when WebView2 cannot be installed for want of a network.
  python tools/desktop/ci.py sizes DIR...
      A Markdown table of the installers' sizes, for the job summary.
  python tools/desktop/ci.py glibc DEB [--max 2.35]
      The newest glibc symbol version the deb's programs need; fails above --max.
  python tools/desktop/ci.py assets --version V --out DIR DIR...
      A release's files from the installers in DIR...: the installers, latest.json (one entry per install format),
      SHA256SUMS.txt and release-notes.md, both notes with the version's part of CHANGELOG.md; then the check-assets
      checks on them.
  python tools/desktop/ci.py check-assets DIR [--version V] [--pubkey-from-config]
      latest.json has exactly the two format entries, each pointing at a file here with a signature bound to the
      release's version (and made by the committed key with --pubkey-from-config); SHA256SUMS.txt matches the files.
  python tools/desktop/ci.py mirror DIR --tag TAG
      Copies a published GitHub release, its files in DIR, to the mirror in China: the releases of the CNB repository
      $CNB_REPO (organisation/repository on cnb.cool), with the token $CNB_TOKEN. There latest.json points at the
      mirror's own files, its versions and signatures the same, and both pass the check-assets checks first. Each file
      is read back without the token and compared; latest.json goes last, and only then does the release become the
      mirror's latest, which is what apps look at. After a failure run it again: what is there already stays. Without
      either variable it says so and does nothing.
  python tools/desktop/ci.py update-test --old DIR --new DIR
      Installs the old version (update-test builds), offers it updates it must refuse (tampered, signed by another
      key, unsigned, an old package announced as new), then the real update to 0.2.0. On Linux the real update runs
      twice: once with pkexec allowed for dpkg (a polkit rule for this user), once without, so that the updater
      falls through to sudo. Exit 1 on any failure.
  python tools/desktop/ci.py serve-update DIR
      For a manual test (the VM checklist): serves the update-test build of 0.2.0 in DIR as the update an installed
      update-test build of 0.1.0 finds at http://127.0.0.1:PORT/latest.json, until interrupted.
  python tools/desktop/ci.py webview2-check DIR
      Windows: removes the system's WebView2 Runtime, installs the NSIS installer in DIR silently, and checks that
      WebView2 came back, the app's window opens, and a second start ends by itself.
  python tools/desktop/ci.py version
      The workspace's version (Cargo.toml), which a release tag must match.

Run from the repository root; cargo-tauri must be on PATH for key, build and update-test.
"""

from __future__ import annotations

import argparse
import base64
import ctypes
import datetime
import functools
import getpass
import hashlib
import http.client
import http.server
import json
import os
import re
import shutil
import string
import subprocess
import sys
import tempfile
import threading
import time
import tomllib
import urllib.error
import urllib.request
from collections.abc import Callable, Mapping
from pathlib import Path
from urllib.parse import quote, unquote, urlsplit

ROOT = Path(__file__).resolve().parents[2]
TAURI = ROOT / "src-tauri"
CONFIG = TAURI / "tauri.conf.json"
NOTES = Path(__file__).with_name("release-notes.md")
# What is new in each version, for its users: the release's page and the app's update question take their text from it.
CHANGELOG = ROOT / "CHANGELOG.md"
BUNDLES = ROOT / "target" / "release" / "bundle"
# Where cargo tauri writes the NSIS script it compiles, with its includes and language files.
NSIS_SCRIPT = ROOT / "target" / "release" / "nsis" / "x64"
PORT = 18765
DOWN = 18766  # nothing listens here: the mirror of an update-test build
WINDOWS = sys.platform == "win32"
REPO = "herrrhesse/wequant"
LATEST = f"https://github.com/{REPO}/releases/latest/download/latest.json"
DOWNLOAD = "https://github.com/" + REPO + "/releases/download/v{version}/{name}"
# The mirror: a public repository on CNB (docs.cnb.cool, api.cnb.cool/swagger.json), which has releases as GitHub does.
CNB, CNB_API = "https://cnb.cool", "https://api.cnb.cool"
CNB_BRANCH = "main"  # a new tag there needs a commit: this branch's
MIRROR_LATEST = "/{repo}/-/releases/latest/download/latest.json"
MIRROR_DOWNLOAD = "/{repo}/-/releases/download/v{version}/{name}"
# latest.json's entry for each installer, by the end of its file name. The updater looks up its own install format
# first and only then the bare os-arch key, which latest.json therefore never has.
FORMATS = {".deb": "linux-x86_64-deb", "-setup.exe": "windows-x86_64-nsis"}
OWN = "-setup.exe" if WINDOWS else ".deb"
# What the NSIS installer says when it cannot install WebView2 (src-tauri/nsis/*.nsh), by NSIS language. With the
# embedded bootstrapper that is almost always for want of a network.
OFFLINE = {
    "SimpChinese": "安装 WeQuant 需要联网下载 WebView2。请连上网络后重新运行安装程序。",
    "English": "Installing WeQuant needs an internet connection to download WebView2. "
    "Connect to the internet, then run the installer again.",
}


def cnb_repo(env: Mapping[str, str]) -> str | None:
    """The mirror's repository, $CNB_REPO; exits when it is not organisation/repository."""
    repo = env.get("CNB_REPO", "").strip()
    if repo and not re.fullmatch(r"[\w.-]+(/[\w.-]+)+", repo, re.ASCII):
        sys.exit(f"CNB_REPO is {repo!r}, not organisation/repository as in the address of its page on cnb.cool")
    return repo or None


def endpoints(env: Mapping[str, str]) -> list[str]:
    """Where the app looks for updates: the mirror, if there is one, then GitHub."""
    repo = cnb_repo(env)
    return [CNB + MIRROR_LATEST.format(repo=repo), LATEST] if repo else [LATEST]


def minisign(text: str, kind: str) -> tuple[bytes, str]:
    """An updater public key's or signature's binary part and its trusted comment ("" for a key). Tauri writes both
    as base64 of minisign's text; a key holds "Ed" + key id (8) + key (32), a signature "ED" + key id + 64 bytes."""
    try:
        lines = base64.b64decode(text.strip(), validate=True).decode().splitlines()
        blob = base64.b64decode(lines[1], validate=True)
    except (ValueError, IndexError, UnicodeDecodeError) as error:
        raise ValueError(f"not a minisign {kind}") from error
    size = 42 if kind == "public key" else 74
    if len(blob) != size or blob[:2] not in (b"Ed", b"ED"):
        raise ValueError(f"not a minisign {kind}")
    comment = lines[2].removeprefix("trusted comment: ") if len(lines) > 2 else ""
    return blob, comment


def key_id(text: str, kind: str) -> bytes:
    return minisign(text, kind)[0][2:10]


def signed_version(signature: str) -> str | None:
    """The version a signature was made for: cargo tauri writes `version:V` into its trusted comment."""
    fields = (f.split(":", 1) for f in minisign(signature, "signature")[1].split("\t") if ":" in f)
    return dict(fields).get("version")


def committed_pubkey() -> str:
    return json.loads(CONFIG.read_text(encoding="utf-8"))["plugins"]["updater"]["pubkey"]


def release_keys(pubkey: str, env: Mapping[str, str]) -> bytes:
    """The committed public key's id, once a release build has both keys; exits otherwise, before anything builds."""
    if not pubkey.strip():
        sys.exit(
            "release build refused: plugins.updater.pubkey in src-tauri/tauri.conf.json is empty, so no installed "
            "app could verify an update. Commit the release key's public half (the whole .pub file)."
        )
    try:
        found = key_id(pubkey, "public key")
    except ValueError:
        sys.exit("release build refused: plugins.updater.pubkey is not an updater public key (the whole .pub file)")
    if not env.get("TAURI_SIGNING_PRIVATE_KEY", "").strip():
        sys.exit("release build refused: TAURI_SIGNING_PRIVATE_KEY (the release key, a CI secret) is not set")
    return found


def changes(version: str, text: str | None = None) -> str:
    """What CHANGELOG.md says of the version, the lines under its heading; exits when there are none."""
    text = CHANGELOG.read_text(encoding="utf-8") if text is None else text
    parts = re.split(r"^## +(.+?) *$", text, flags=re.MULTILINE)
    said = dict(zip(parts[1::2], parts[2::2], strict=True)).get(version, "").strip()
    if not said:
        sys.exit(f"CHANGELOG.md has no text under a heading '## {version}': say what is new in it")
    return said


def key(out: Path) -> None:
    out.mkdir(parents=True, exist_ok=True)
    generate = ["cargo", "tauri", "signer", "generate", "--ci", "--force", "-w", str(out / "test.key")]
    subprocess.run(generate, check=True, capture_output=True)
    print(f"throwaway updater key in {out}")


def features(args: argparse.Namespace) -> list[str]:
    """The app's cargo features (src-tauri/Cargo.toml) of a build."""
    if args.update_test:
        return ["update-test"]
    return ["real-server"] if args.release or args.real_server else []


def build(args: argparse.Namespace) -> None:
    updater: dict[str, object] = {"endpoints": endpoints(os.environ)}
    # The pages' own version (关于) is the one built, also in a test build of another version than Cargo.toml's.
    env = dict(os.environ) | {"WQ_APP_VERSION": args.version}
    if args.release:
        expected = release_keys(committed_pubkey(), env)
        changes(args.version)
    else:
        pubkey = (args.key / "test.key.pub").read_text().strip()
        updater["pubkey"], expected = pubkey, key_id(pubkey, "public key")
        env |= {"TAURI_SIGNING_PRIVATE_KEY": str(args.key / "test.key"), "TAURI_SIGNING_PRIVATE_KEY_PASSWORD": ""}
        if args.update_test:
            updater |= {
                "endpoints": [f"http://127.0.0.1:{port}/latest.json" for port in (DOWN, PORT)],
                "dangerousInsecureTransportProtocol": True,
            }
    config = {"version": args.version, "bundle": {"createUpdaterArtifacts": True}, "plugins": {"updater": updater}}
    patch = Path(tempfile.mkdtemp()) / "tauri.ci.json"
    patch.write_text(json.dumps(config))
    command = ["cargo", "tauri", "build", "--ci", "--bundles", args.bundles, "--config", str(patch)]
    for feature in features(args):
        command += ["--features", feature]
    shutil.rmtree(BUNDLES, ignore_errors=True)
    subprocess.run(command, cwd=TAURI, env=env, check=True)
    if "nsis" in args.bundles.split(","):
        check_nsis(NSIS_SCRIPT)
    args.out.mkdir(parents=True, exist_ok=True)
    for kind in args.bundles.split(","):
        for file in sorted((BUNDLES / kind).iterdir()):
            if file.is_file() and format_of(file.name.removesuffix(".sig")):
                shutil.copy2(file, args.out / file.name)
                print(f"{file.name}: {file.stat().st_size:,} bytes")
    for sig in args.out.glob("*.sig"):
        # cargo tauri only warns when the private key does not belong to the configured public key.
        if key_id(sig.read_text(), "signature") != expected:
            sys.exit(f"{sig.name} was signed by another key than the updater's public key; no app would accept it")


def lang_strings(text: str) -> dict[str, str]:
    """The LangStrings an NSIS file defines, name -> text."""
    return dict(re.findall(r'^\s*LangString\s+(\w+)\s+\S+\s+"(.*)"\s*$', text, re.MULTILINE))


def nsis_problems(d: Path) -> list[str]:
    """What is wrong with the installer's texts in the NSIS script cargo tauri wrote to d: a language file of
    src-tauri/nsis replaces tauri's whole file, so it must define every string the script uses (a newer tauri may add
    some), and say OFFLINE when WebView2 cannot be installed."""
    script = (d / "installer.nsi").read_text(encoding="utf-8-sig")
    languages = re.findall(r'^\s*!insertmacro MUI_LANGUAGE "(\w+)"', script, re.MULTILINE)
    files = {lang: d / f"{lang}.nsh" for lang in languages}
    used: set[str] = set()
    for f in [d / "installer.nsi", *sorted(d.rglob("*.nsh"))]:
        if f not in files.values():
            used |= set(re.findall(r"\$\((\w+)\)", f.read_text(encoding="utf-8-sig")))
    used -= set(lang_strings(script))
    problems = []
    if sorted(languages) != sorted(OFFLINE):
        problems.append(f"the installer's languages are {languages}, expected {sorted(OFFLINE)}")
    for lang, f in files.items():
        if not f.is_file():
            problems.append(f"no {f.name} beside installer.nsi")
            continue
        strings = lang_strings(f.read_text(encoding="utf-8-sig"))
        problems += [f"{f.name} lacks {name}, which the installer uses" for name in sorted(used - set(strings))]
        if lang in OFFLINE and strings.get("webview2AbortError") != OFFLINE[lang]:
            problems.append(
                f"{f.name} says {ascii(strings.get('webview2AbortError'))} when WebView2 cannot be installed"
            )
    return problems


def check_nsis(d: Path) -> None:
    # ASCII only: Windows writes CI's log through the ANSI code page, which has no Chinese.
    if problems := nsis_problems(d):
        sys.exit("The NSIS installer's texts:\n  " + "\n  ".join(problems))
    names = ", ".join(f"{lang}.nsh" for lang in OFFLINE)
    print(f"NSIS texts: {names} define every string the installer uses and say to go online without WebView2")


def format_of(name: str) -> str | None:
    return next((target for end, target in FORMATS.items() if name.endswith(end)), None)


def sizes(dirs: list[Path]) -> None:
    print("| installer | bytes | MB |\n|---|---:|---:|")
    for d in dirs:
        for file in sorted(d.iterdir()):
            if format_of(file.name):
                size = file.stat().st_size
                print(f"| {file.name} | {size:,} | {size / 1024**2:.1f} |")


def glibc_versions(objdump: str) -> list[tuple[int, ...]]:
    """The glibc symbol versions in `objdump -T` output, oldest first."""
    found = {tuple(int(p) for p in v.split(".")) for v in re.findall(r"GLIBC_(\d+(?:\.\d+)+)", objdump)}
    return sorted(found)


def dotted(version: tuple[int, ...]) -> str:
    return ".".join(map(str, version))


def glibc(deb: Path, maximum: str) -> None:
    newest: tuple[int, ...] = ()
    with tempfile.TemporaryDirectory() as d:
        subprocess.run(["dpkg-deb", "-x", str(deb), d], check=True)
        for program in sorted((Path(d) / "usr" / "bin").iterdir()):
            dump = subprocess.run(["objdump", "-T", str(program)], capture_output=True, text=True, check=True).stdout
            needed = glibc_versions(dump)[-1]
            print(f"{program.name} needs GLIBC {dotted(needed)}")
            newest = max(newest, needed)
    if newest > tuple(int(p) for p in maximum.split(".")):
        sys.exit(f"{deb.name} needs GLIBC {dotted(newest)}, newer than {maximum} (Ubuntu 22.04): it won't start there")
    print(f"{deb.name}: the newest GLIBC it needs is {dotted(newest)} (at most {maximum})")


def sha256(file: Path) -> str:
    digest = hashlib.sha256()
    with file.open("rb") as f:
        for block in iter(lambda: f.read(1 << 20), b""):
            digest.update(block)
    return digest.hexdigest()


def assets(version: str, out: Path, dirs: list[Path]) -> None:
    found: dict[str, Path] = {}
    for file in sorted(f for d in dirs for f in d.iterdir()):
        target = format_of(file.name)
        if target in found:
            sys.exit(f"two installers for {target}: {found[target].name}, {file.name}")
        if target:
            found[target] = file
    if set(found) != set(FORMATS.values()):
        sys.exit(f"installers found for {sorted(found)}, expected {sorted(FORMATS.values())}")
    out.mkdir(parents=True, exist_ok=True)
    platforms, sums = {}, []
    for target, file in sorted(found.items()):
        shutil.copy2(file, out / file.name)
        shutil.copy2(f"{file}.sig", out / f"{file.name}.sig")
        signature = Path(f"{file}.sig").read_text().strip()
        platforms[target] = {"signature": signature, "url": DOWNLOAD.format(version=version, name=quote(file.name))}
        sums.append(f"{sha256(file)}  {file.name}")
    latest = {"version": version, "notes": changes(version), "pub_date": now(), "platforms": platforms}
    (out / "latest.json").write_text(json.dumps(latest, indent=2) + "\n")
    (out / "SHA256SUMS.txt").write_text("\n".join(sums) + "\n")
    (out / "release-notes.md").write_text(notes(version, out, found), encoding="utf-8")
    check_assets(out, version)


def now() -> str:
    return datetime.datetime.now(datetime.UTC).strftime("%Y-%m-%dT%H:%M:%SZ")


def notes(version: str, out: Path, found: dict[str, Path]) -> str:
    """The release notes from tools/desktop/release-notes.md: downloads, the unsigned-installer note, the sums."""
    deb, exe = found["linux-x86_64-deb"].name, found["windows-x86_64-nsis"].name
    size = {n: f"{(out / n).stat().st_size / 1024**2:.1f} MB" for n in (deb, exe)}
    rows = [f"| Windows 10/11 | `{exe}` | {size[exe]} |", f"| Linux | `{deb}` | {size[deb]} |"]
    sums = (out / "SHA256SUMS.txt").read_text().rstrip()
    template = string.Template(NOTES.read_text(encoding="utf-8"))
    return template.substitute(
        version=version, changes=changes(version), files="\n".join(rows), deb=deb, exe=exe, sums=sums
    )


def check_assets(
    d: Path,
    version: str | None = None,
    pubkey: str | None = None,
    name_of_latest: str = "latest.json",
    download: str = DOWNLOAD,
) -> None:
    """Exits listing every way the release files in d disagree with each other (see the module's help), or the addresses
    in latest.json with download."""
    problems: list[str] = []
    latest = json.loads((d / name_of_latest).read_text(encoding="utf-8"))
    version = version or latest.get("version")
    if latest.get("version") != version:
        problems.append(f"latest.json announces {latest.get('version')}, the release is {version}")
    platforms = latest.get("platforms", {})
    if set(platforms) != set(FORMATS.values()):
        problems.append(f"latest.json's platforms are {sorted(platforms)}, expected exactly {sorted(FORMATS.values())}")
    trusted = key_id(pubkey, "public key") if pubkey else None
    for target, entry in sorted(platforms.items()):
        name = unquote(entry.get("url", "").rsplit("/", 1)[-1])
        if format_of(name) != target or not (d / name).is_file():
            problems.append(f"{target}: its url names {name!r}, not an installer of that format here")
            continue
        if entry["url"] != (expected := download.format(version=version, name=quote(name))):
            problems.append(f"{target}: its url is {entry['url']}, expected {expected}")
        try:
            signed, signer = signed_version(entry.get("signature", "")), key_id(entry["signature"], "signature")
        except ValueError:
            problems.append(f"{target}: the signature is not a minisign signature")
            continue
        if signed != version:
            problems.append(f"{target}: signed for version {signed}, announced as {version}")
        if trusted is not None and signer != trusted:
            problems.append(f"{target}: signed by another key than src-tauri/tauri.conf.json's")
    listed = dict(reversed(line.split("  ", 1)) for line in (d / "SHA256SUMS.txt").read_text().splitlines())
    files = {f.name for f in d.iterdir() if format_of(f.name)}
    if set(listed) != files:
        problems.append(f"SHA256SUMS.txt lists {sorted(listed)}, the installers here are {sorted(files)}")
    for name in sorted(set(listed) & files):
        if sha256(d / name) != listed[name]:
            problems.append(f"SHA256SUMS.txt's hash of {name} is not the file's")
    if problems:
        sys.exit("release files disagree:\n  " + "\n  ".join(problems))
    print(
        f"release files in {d}: {name_of_latest} has {sorted(platforms)}; SHA256SUMS.txt matches {len(files)} installers"
    )


class Mirror:
    """The releases of a CNB repository. Only api.cnb.cool gets the token; what the repository serves is read without
    it, as an app reads it."""

    def __init__(self, repo: str, token: str) -> None:
        self.repo, self.token = repo, token

    def ask(self, what: str, method: str, path: str, form: Mapping[str, object] | None = None) -> bytes | None:
        """One call of the API, to do what; None for a 404. Exits when CNB refuses it."""
        data = None if method == "GET" else json.dumps(form or {}).encode()
        headers = {"Accept": "application/vnd.cnb.api+json", "Content-Type": "application/json"}
        request = urllib.request.Request(CNB_API + path, data, headers, method=method)
        request.add_unredirected_header("Authorization", f"Bearer {self.token}")
        try:
            with urllib.request.urlopen(request, timeout=60) as answer:
                return answer.read()
        except urllib.error.HTTPError as error:
            if error.code == 404:
                return None
            if error.code < 500:
                said = error.read(300).decode(errors="replace").replace(self.token, "***")
                sys.exit(f"CNB refused to {what}: HTTP {error.code} {said}")
            raise OSError(f"CNB could not {what}: HTTP {error.code}") from None

    def served(self, path: str) -> bytes | None:
        """What anybody gets at this address of the repository; None when there is nothing."""
        try:
            with urllib.request.urlopen(CNB + path, timeout=60) as answer:
                return answer.read()
        except urllib.error.HTTPError as error:
            if error.code < 500:
                return None
            raise

    def release(self, tag: str, title: str, text: str) -> str:
        """The id of the tag's release, made if there is none: public, but not the latest."""
        found = self.ask("look the release up", "GET", f"/{self.repo}/-/releases/tags/{quote(tag)}")
        if found is None:
            form = {"tag_name": tag, "target_commitish": CNB_BRANCH, "name": title, "body": text}
            form |= {"draft": False, "prerelease": False, "make_latest": "false"}
            found = self.ask("make the release", "POST", f"/{self.repo}/-/releases", form)
        if found is None:
            sys.exit(
                f"CNB has no repository {self.repo} this token may write to, or no commit on its branch {CNB_BRANCH}. "
                "The token needs the right repo-release:rw."
            )
        return json.loads(found)["id"]

    def upload(self, release: str, file: Path, name: str) -> None:
        """Puts a file into the release, in place of one of that name."""
        to = f"/{self.repo}/-/releases/{release}"
        form = {"asset_name": name, "size": file.stat().st_size, "overwrite": True, "ttl": 0}  # kept for ever
        place = self.ask(f"take {name}", "POST", f"{to}/asset-upload-url", form)
        if place is None:
            raise OSError(f"CNB does not know the release it just had, for {name}")
        place = json.loads(place)
        headers = {"Content-Type": "application/octet-stream"}
        put = urllib.request.Request(place["upload_url"], file.read_bytes(), headers, method="PUT")
        with urllib.request.urlopen(put, timeout=600):
            pass
        confirm = urlsplit(place["verify_url"])
        path = f"{confirm.path}?{confirm.query}" if confirm.query else confirm.path
        if self.ask(f"confirm {name}", "POST", path) is None:
            raise OSError(f"CNB does not know the upload of {name}")

    def has(self, path: str, file: Path) -> bool:
        """Whether anybody gets exactly this file at this address, now or within a minute."""
        for pause in (0, 5, 15, 40):
            time.sleep(pause)
            served = self.served(path)
            if served is not None and hashlib.sha256(served).hexdigest() == sha256(file):
                return True
        return False


def mirror(d: Path, tag: str, pubkey: str, env: Mapping[str, str]) -> None:
    """Copies the GitHub release in d to the mirror (see the module's help)."""
    repo, token = cnb_repo(env), env.get("CNB_TOKEN", "").strip()
    if not repo or not token:
        unset = " and ".join(name for name, value in (("CNB_REPO", repo), ("CNB_TOKEN", token)) if not value)
        print(f"::notice::{tag} was not copied to the mirror in China: {unset} not set in the GitHub repository")
        return
    version = tag.removeprefix("v")
    check_assets(d, version, pubkey)
    latest = json.loads((d / "latest.json").read_text(encoding="utf-8"))
    found = {format_of(f.name): f for f in sorted(d.iterdir()) if format_of(f.name)}
    download = CNB + MIRROR_DOWNLOAD.replace("{repo}", repo)
    for target, entry in latest["platforms"].items():
        entry["url"] = download.format(version=version, name=quote(found[target].name))
    ours = d / "mirror-latest.json"
    ours.write_text(json.dumps(latest, indent=2) + "\n", encoding="utf-8")
    check_assets(d, version, pubkey, ours.name, download)
    files = [(f, f.name) for f in found.values()] + [(d / "SHA256SUMS.txt", "SHA256SUMS.txt"), (ours, "latest.json")]
    text = notes(version, d, found)
    for left in (2, 1, 0):
        try:
            return copy_release(Mirror(repo, token), tag, text, files)
        except (OSError, http.client.HTTPException) as error:
            # CNB is far from GitHub's machines. What is there already is not sent again.
            print(f"{type(error).__name__}: {error}", flush=True)
            if not left:
                sys.exit(f"{tag} is not on the mirror, which goes on with the version it had. Run this once more.")
            time.sleep(30)


def copy_release(to: Mirror, tag: str, text: str, files: list[tuple[Path, str]]) -> None:
    """Each of files, in this order, to the tag's release; then that is the latest, unless a newer one is."""
    version = tag.removeprefix("v")
    release = to.release(tag, f"WeQuant 微框 {version}", text)
    for file, name in files:
        path = MIRROR_DOWNLOAD.format(repo=to.repo, version=version, name=quote(name))
        served = to.served(path)
        there = served is not None and hashlib.sha256(served).hexdigest() == sha256(file)
        if not there:
            to.upload(release, file, name)
            if not to.has(path, file):
                sys.exit(
                    f"{CNB}{path} is not the file sent. Is the repository public? The mirror's latest stays as it was."
                )
        print(f"{name}: {'there already' if there else 'sent'}, sha256 {sha256(file)}", flush=True)
    ours, _ = files[-1]
    now = to.served(MIRROR_LATEST.format(repo=to.repo))
    if now is not None and numbers(newest := json.loads(now)["version"]) > numbers(version):
        print(f"the mirror has {tag}; its latest stays {newest}")
        return
    if now != ours.read_bytes():
        form = {"make_latest": "true"}
        if to.ask("make the release its latest", "PATCH", f"/{to.repo}/-/releases/{release}", form) is None:
            raise OSError("CNB does not know the release it just had")
        if not to.has(MIRROR_LATEST.format(repo=to.repo), ours):
            sys.exit(f"{tag} is on the mirror, but {CNB}{MIRROR_LATEST.format(repo=to.repo)} is not its latest.json")
    print(f"the mirror's latest is {tag}: {CNB}/{to.repo}/-/releases")


def numbers(version: str) -> tuple[int, ...]:
    return tuple(int(n) for n in re.findall(r"\d+", version))


def installer(d: Path, end: str = OWN) -> Path:
    found = [f for f in d.iterdir() if f.name.endswith(end)]
    if len(found) != 1:
        sys.exit(f"expected one *{end} in {d}, found {[f.name for f in found]}")
    return found[0]


def serve(d: Path) -> None:
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(d))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()


def lines(log: Path) -> list[str]:
    return log.read_text().splitlines() if log.exists() else []


def wait(condition: Callable[[], bool], seconds: int) -> bool:
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if condition():
            return True
        time.sleep(2)
    return condition()


# Updates the app must refuse, each served as version 0.2.0 under the real update's file name.
REFUSED = {
    "tampered": "the real update with one byte changed, under its real signature",
    "other key": "the real update, signed by a key the app does not trust",
    "unsigned": "the real update with an empty signature",
    "replayed": "the old version's real package and signature, announced as 0.2.0",
}


def offer(served: Path, variant: str, update: Path, old: Path, work: Path) -> None:
    """Puts one update and its latest.json into the served folder."""
    for file in served.iterdir():
        file.unlink()
    package = served / update.name
    shutil.copy2(old if variant == "replayed" else update, package)
    signature = Path(f"{old if variant == 'replayed' else update}.sig").read_text().strip()
    if variant == "tampered":
        data = bytearray(package.read_bytes())
        data[len(data) // 2] ^= 0xFF
        package.write_bytes(bytes(data))
    elif variant == "other key":
        key(work / "other")
        copy = work / update.name
        shutil.copy2(update, copy)
        sign = ["cargo", "tauri", "signer", "sign", "-f", str(work / "other" / "test.key"), "-p", ""]
        subprocess.run([*sign, "--app-version", "0.2.0", str(copy)], check=True, capture_output=True)
        signature = Path(f"{copy}.sig").read_text().strip()
    elif variant == "unsigned":
        signature = ""
    entry = {"url": f"http://127.0.0.1:{PORT}/{quote(update.name)}", "signature": signature}
    latest = {"version": "0.2.0", "notes": variant, "pub_date": now(), "platforms": {FORMATS[OWN]: entry}}
    (served / "latest.json").write_text(json.dumps(latest, indent=2))


def update_test(old_dir: Path, new_dir: Path) -> None:
    work = Path(tempfile.mkdtemp(prefix="wq-update-"))
    served = work / "served"
    served.mkdir()
    old, update = installer(old_dir), installer(new_dir)
    serve(served)
    app = Windows(old) if WINDOWS else Linux(old)
    failures = []
    for variant, what in REFUSED.items():
        offer(served, variant, update, old, work)
        said = app.run(work / f"{variant}.log", lambda s: any(" error " in line for line in s))
        version = app.version()
        refused = bool(said) and said[-1].startswith("0.1.0 error ") and version == "0.1.0"
        print(f"{variant} ({what}): {'refused' if refused else 'NOT REFUSED'}; app said {said}; installed {version}")
        if not refused:
            failures.append(variant)
    offer(served, "genuine", update, old, work)
    failures += app.genuine(work)
    if failures:
        sys.exit(f"update test failed: {', '.join(failures)}")
    print("every refused update was refused; the real update installed 0.2.0")


def serve_update(new_dir: Path) -> None:
    work = Path(tempfile.mkdtemp(prefix="wq-serve-"))
    served = work / "served"
    served.mkdir()
    update = installer(new_dir)
    offer(served, "genuine", update, update, work)
    serve(served)
    print(f"serving {update.name} as version 0.2.0 at http://127.0.0.1:{PORT}/latest.json; Ctrl-C stops", flush=True)
    try:
        threading.Event().wait()
    except KeyboardInterrupt:
        pass


class Linux:
    """The deb, installed with apt; the app runs on an Xvfb screen."""

    POLICY = Path("/usr/share/polkit-1/actions/io.github.herrrhesse.wequant.ci-dpkg.policy")
    RULE = Path("/etc/polkit-1/localauthority/50-local.d/wequant-ci-dpkg.pkla")

    def __init__(self, deb: Path) -> None:
        self.deb = deb
        field = ["dpkg-deb", "-f", str(deb), "Package"]
        self.package = subprocess.run(field, capture_output=True, text=True, check=True).stdout.strip()
        self.install()
        files = subprocess.run(["dpkg", "-L", self.package], capture_output=True, text=True, check=True).stdout
        self.app = next(line for line in files.splitlines() if line.startswith("/usr/bin/"))

    def install(self) -> None:
        subprocess.run(["sudo", "apt-get", "install", "-y", "--allow-downgrades", str(self.deb.resolve())], check=True)

    def version(self) -> str:
        query = ["dpkg-query", "-W", "-f=${Version}", self.package]
        return subprocess.run(query, capture_output=True, text=True).stdout.strip()

    def run(self, log: Path, _done: Callable[[list[str]], bool] | None = None) -> list[str]:
        env = os.environ | {"WQ_UPDATE_TEST": "update", "WQ_UPDATE_TEST_OUT": str(log)}
        ran = subprocess.run(["xvfb-run", "-a", self.app], env=env, timeout=300, capture_output=True, text=True)
        for line in (ran.stdout + ran.stderr).strip().splitlines()[-6:]:
            print(f"  app output: {line}")
        return lines(log)

    def genuine(self, work: Path) -> list[str]:
        """The real update twice: pkexec allowed for dpkg, then not, so that the updater falls through to sudo."""
        failures = []
        for allowed, expected in ((True, "pkexec"), (False, "sudo")):
            if not allowed:
                self.install()
                if shutil.which("zenity") or shutil.which("kdialog"):
                    sys.exit("zenity or kdialog is installed: the updater would wait on its password dialog")
            self.polkit(allowed)
            since = time.time() - 1
            said = self.run(work / f"genuine-{expected}.log") + self.run(work / f"genuine-{expected}-again.log")
            path, version = self.privilege(since), self.version()
            ok = "0.1.0 installed 0.2.0" in said and said[-1] == "0.2.0 up-to-date" and version == "0.2.0"
            ok = ok and path == expected
            rule = "with" if allowed else "without"
            print(
                f"real update {rule} the polkit rule: {'OK' if ok else 'FAILED'}; app said {said}; dpkg has {version}; dpkg ran through {path}"
            )
            if not ok:
                failures.append(f"real update {rule} the polkit rule")
        self.polkit(False)
        return failures

    def polkit(self, allow: bool) -> None:
        """A polkit action for `pkexec dpkg` that this user may take without a password, or none (polkit 0.105's
        .pkla files, as on Ubuntu 22.04)."""
        if allow:
            sudo_write(self.POLICY, POLICY.format(dpkg=shutil.which("dpkg")))
            sudo_write(self.RULE, RULE.format(user=getpass.getuser()))
        else:
            subprocess.run(["sudo", "rm", "-f", str(self.POLICY), str(self.RULE)], check=True)
        subprocess.run(["sudo", "systemctl", "restart", "polkit"], check=True)

    def privilege(self, since: float) -> str:
        """How the updater ran dpkg since then, from the journal: pkexec, sudo, or none."""

        def logged(identifier: str) -> list[str]:
            query = ["sudo", "journalctl", "--since", f"@{int(since)}", "-o", "cat", f"SYSLOG_IDENTIFIER={identifier}"]
            out = subprocess.run(query, capture_output=True, text=True).stdout
            return [line for line in out.splitlines() if "dpkg -i" in line]

        pkexec, sudo = logged("pkexec"), logged("sudo")
        for line in pkexec + sudo:
            print(f"  journal: {line.strip()}")
        if any("Executing command" in line for line in pkexec) and not sudo:
            return "pkexec"
        return "sudo" if sudo else "none"


POLICY = """<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE policyconfig PUBLIC "-//freedesktop//DTD PolicyKit Policy Configuration 1.0//EN"
 "http://www.freedesktop.org/standards/PolicyKit/1/policyconfig.dtd">
<policyconfig>
  <action id="io.github.herrrhesse.wequant.ci-dpkg">
    <description>Install a package with dpkg (WeQuant's CI update test)</description>
    <message>Authentication is required to install a package</message>
    <defaults>
      <allow_any>auth_admin</allow_any>
      <allow_inactive>auth_admin</allow_inactive>
      <allow_active>auth_admin</allow_active>
    </defaults>
    <annotate key="org.freedesktop.policykit.exec.path">{dpkg}</annotate>
  </action>
</policyconfig>
"""

RULE = """[WeQuant CI: {user} may run dpkg through pkexec]
Identity=unix-user:{user}
Action=io.github.herrrhesse.wequant.ci-dpkg
ResultAny=yes
ResultInactive=yes
ResultActive=yes
"""


def sudo_write(path: Path, text: str) -> None:
    subprocess.run(["sudo", "tee", str(path)], input=text, text=True, check=True, stdout=subprocess.DEVNULL)


class Windows:
    """The NSIS installer, installed silently for the current user."""

    def __init__(self, setup: Path) -> None:
        self.app = install_windows(setup)

    def version(self) -> str:
        command = f"(Get-Item '{self.app}').VersionInfo.ProductVersion"
        ran = subprocess.run(["powershell", "-NoProfile", "-Command", command], capture_output=True, text=True)
        return ran.stdout.strip()

    def run(self, log: Path, done: Callable[[list[str]], bool]) -> list[str]:
        env = os.environ | {"WQ_UPDATE_TEST": "update", "WQ_UPDATE_TEST_OUT": str(log)}
        app = subprocess.Popen([str(self.app)], env=env)
        wait(lambda: done(lines(log)) or app.poll() is not None, 300)
        try:
            app.wait(timeout=30)
        except subprocess.TimeoutExpired:
            app.kill()
        return lines(log)

    def genuine(self, work: Path) -> list[str]:
        """The real update: the app exits inside the install and the installer opens the new version (/R).

        An installer run by an administrator, as in CI, opens it as the plain user and without this script's
        environment: it opens as it does for a user and writes nothing to the log. So its window is looked for, then
        it is closed and the new version started once more to say which it is: while it is open, a second start ends."""
        log = work / "genuine.log"

        def new_version_spoke() -> bool:
            return any(line.startswith("0.2.0 ") for line in lines(log))

        self.run(log, lambda _: False)
        wait(lambda: app_window() is not None or new_version_spoke(), 120)
        window = app_window()
        opened = window is not None or new_version_spoke()
        if window:
            subprocess.run(["taskkill", "/F", "/PID", str(window[1])], capture_output=True)
            wait(lambda: app_window() is None, 30)
        if not new_version_spoke():
            self.run(log, lambda _: new_version_spoke())
        said, version = lines(log), self.version()
        ok = opened and any(line.startswith("0.1.0 install") for line in said) and "0.2.0 up-to-date" in said
        ok = ok and version == "0.2.0"
        print(
            f"real update: {'OK' if ok else 'FAILED'}; the new version {'opened' if opened else 'DID NOT OPEN'} by itself; app said {said}; installed ProductVersion {version}"
        )
        return [] if ok else ["real update"]


def app_window() -> tuple[int, int] | None:
    """The app's window and its process, by the title in tauri.conf.json: the process has a second, unseen window with
    a title of its own (tauri-plugin-single-instance), which PowerShell's MainWindowTitle may name instead."""
    title = json.loads(CONFIG.read_text(encoding="utf-8"))["app"]["windows"][0]["title"]
    user32 = ctypes.WinDLL("user32")
    user32.FindWindowW.restype = ctypes.c_void_p
    user32.GetWindowThreadProcessId.argtypes = [ctypes.c_void_p, ctypes.c_void_p]
    window, process = user32.FindWindowW(None, title), ctypes.c_ulong()
    if not window:
        return None
    user32.GetWindowThreadProcessId(window, ctypes.byref(process))
    return window, process.value


def minimized(window: int) -> bool:
    return bool(ctypes.WinDLL("user32").IsIconic(ctypes.c_void_p(window)))


def execution_level(exe: Path) -> str:
    """The requestedExecutionLevel in an installer's manifest: asInvoker runs as the user and never asks for
    administrator rights (no UAC)."""
    found = re.search(rb'requestedExecutionLevel\s+level="(\w+)"', exe.read_bytes())
    return found.group(1).decode() if found else "none"


def install_windows(setup: Path) -> Path:
    level = execution_level(setup)
    print(f"{setup.name}: requestedExecutionLevel {level}")
    if level != "asInvoker":
        sys.exit(f"{setup.name} asks for {level}: a currentUser installer must run as the user, with no UAC prompt")
    subprocess.run([str(setup), "/S"], check=True)
    base = Path(os.environ["LOCALAPPDATA"])
    for d in (base / "WeQuant", base / "Programs" / "WeQuant"):
        if (d / "wq-app.exe").exists():
            return d / "wq-app.exe"
    found = list(base.glob("**/wq-app.exe"))
    if not found:
        sys.exit("the installer left no wq-app.exe under %LOCALAPPDATA%")
    return found[0]


WEBVIEW2 = "{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}"
WEBVIEW2_KEYS = [
    rf"HKLM\SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{WEBVIEW2}",
    rf"HKCU\Software\Microsoft\EdgeUpdate\Clients\{WEBVIEW2}",
]


def webview2_versions() -> list[str]:
    """The WebView2 Runtime versions in the registry, where the NSIS installer looks."""
    found = []
    for key_path in WEBVIEW2_KEYS:
        out = subprocess.run(["reg", "query", key_path, "/v", "pv"], capture_output=True, text=True).stdout
        found += [v for v in re.findall(r"pv\s+REG_SZ\s+(\S+)", out) if v != "0.0.0.0"]
    return found


def webview2_check(d: Path) -> None:
    setup = installer(d, "-setup.exe")
    base = Path(os.environ["LOCALAPPDATA"])
    for folder in (base / "WeQuant", base / "Programs" / "WeQuant"):
        if (folder / "uninstall.exe").exists():
            subprocess.run([str(folder / "uninstall.exe"), "/S"], check=False)
            wait(lambda: not (folder / "wq-app.exe").exists(), 60)
    print(f"WebView2 before: {webview2_versions() or 'none'}")
    programs = Path(os.environ.get("ProgramFiles(x86)", r"C:\Program Files (x86)"))
    for remover in programs.glob("Microsoft/EdgeWebView/Application/*/Installer/setup.exe"):
        flags = ["--uninstall", "--msedgewebview", "--system-level", "--verbose-logging", "--force-uninstall"]
        subprocess.run([str(remover), *flags], check=False)
    for key_path in WEBVIEW2_KEYS:
        subprocess.run(["reg", "delete", key_path, "/f"], capture_output=True)
    if webview2_versions():
        sys.exit(f"WebView2 is still registered after removing it: {webview2_versions()}")
    print("WebView2 removed")
    app = install_windows(setup)
    versions = webview2_versions()
    print(f"WebView2 after installing {setup.name}: {versions or 'none'}")
    if not versions:
        sys.exit("the installer did not install WebView2")
    running = subprocess.Popen([str(app)])
    time.sleep(20)
    window = app_window()
    print(f"the app after 20 s: {'exited' if running.poll() is not None else 'window open' if window else 'no window'}")
    if running.poll() is not None or not window or window[1] != running.pid:
        sys.exit("the app did not open its window on the WebView2 the installer installed")
    # A second start brings the first one's window to the front and ends (src-tauri/src/lib.rs).
    ctypes.WinDLL("user32").ShowWindowAsync(ctypes.c_void_p(window[0]), 6)  # SW_MINIMIZE
    was_minimized = wait(lambda: minimized(window[0]), 20)
    second = subprocess.run([str(app)], timeout=60).returncode
    back = wait(lambda: not minimized(window[0]), 20)
    alone = running.poll() is None
    running.kill()
    print(
        f"a second start ended with {second}; the first {'goes on' if alone else 'ended too'}, its window {'minimized before' if was_minimized else 'NOT MINIMIZED'} and {'back' if back else 'NOT BACK'} after"
    )
    if second != 0 or not alone or not was_minimized or not back:
        sys.exit("a second start must end by itself, leave the first one open and bring its window back")


def workspace_version() -> str:
    return tomllib.loads((ROOT / "Cargo.toml").read_text())["workspace"]["package"]["version"]


def main(argv: list[str] | None = None) -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("key")
    p.add_argument("dir", type=Path)
    p = sub.add_parser("build")
    keys = p.add_mutually_exclusive_group(required=True)
    keys.add_argument("--key", type=Path)
    keys.add_argument("--release", action="store_true")
    p.add_argument("--version", required=True)
    p.add_argument("--bundles", required=True)
    kinds = p.add_mutually_exclusive_group()
    kinds.add_argument("--real-server", action="store_true")
    kinds.add_argument("--update-test", action="store_true")
    p.add_argument("--out", type=Path, required=True)
    p = sub.add_parser("sizes")
    p.add_argument("dirs", type=Path, nargs="+")
    p = sub.add_parser("glibc")
    p.add_argument("deb", type=Path)
    p.add_argument("--max", default="2.35")
    p = sub.add_parser("assets")
    p.add_argument("--version", required=True)
    p.add_argument("--out", type=Path, required=True)
    p.add_argument("dirs", type=Path, nargs="+")
    p = sub.add_parser("check-assets")
    p.add_argument("dir", type=Path)
    p.add_argument("--version")
    p.add_argument("--pubkey-from-config", action="store_true")
    p = sub.add_parser("mirror")
    p.add_argument("dir", type=Path)
    p.add_argument("--tag", required=True)
    p = sub.add_parser("update-test")
    p.add_argument("--old", type=Path, required=True)
    p.add_argument("--new", type=Path, required=True)
    p = sub.add_parser("serve-update")
    p.add_argument("dir", type=Path)
    p = sub.add_parser("webview2-check")
    p.add_argument("dir", type=Path)
    sub.add_parser("version")
    args = parser.parse_args(argv)
    if args.command == "build" and args.release and args.update_test:
        parser.error("--update-test builds use a throwaway --key, never the release key")
    if args.command == "key":
        key(args.dir)
    elif args.command == "build":
        build(args)
    elif args.command == "sizes":
        sizes(args.dirs)
    elif args.command == "glibc":
        glibc(args.deb, args.max)
    elif args.command == "assets":
        assets(args.version, args.out, args.dirs)
    elif args.command == "check-assets":
        check_assets(args.dir, args.version, committed_pubkey() if args.pubkey_from_config else None)
    elif args.command == "mirror":
        mirror(args.dir, args.tag, committed_pubkey(), os.environ)
    elif args.command == "update-test":
        update_test(args.old, args.new)
    elif args.command == "serve-update":
        serve_update(args.dir)
    elif args.command == "webview2-check":
        webview2_check(args.dir)
    else:
        print(workspace_version())


if __name__ == "__main__":
    main()
