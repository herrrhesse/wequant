"""The desktop app's installers and update test on CI (.github/workflows/desktop.yml), on Linux and Windows.

  python tools/desktop/ci.py key DIR
      A throwaway updater signing key in DIR (test.key, test.key.pub). It signs this run's installers only; the
      release key is the user's decision and lives in a protected CI secret, never here.
  python tools/desktop/ci.py build --key DIR --version V --bundles B [--update-test] --out DIR
      cargo tauri build with the key's public half in the updater config, then the bundles and their .sig files
      copied to --out. --update-test builds the app with the update-test feature and points its updater at
      http://127.0.0.1:PORT/latest.json (plain http, allowed for this build only).
  python tools/desktop/ci.py sizes DIR...
      A Markdown table of the installers' sizes, for the job summary.
  python tools/desktop/ci.py update-test --old DIR --new DIR
      Serves DIR --new as an update, installs or runs the old version, lets it update itself through the updater and
      checks that version 0.2.0 runs afterwards. Exit 1 if it doesn't.

Run from the repository root; cargo-tauri must be on PATH.
"""

from __future__ import annotations

import argparse
import datetime
import functools
import http.server
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
TAURI = ROOT / "src-tauri"
BUNDLES = ROOT / "target" / "release" / "bundle"
PORT = 18765
WINDOWS = sys.platform == "win32"
INSTALLERS = (".AppImage", ".deb", ".exe", ".msi")


def key(out: Path) -> None:
    out.mkdir(parents=True, exist_ok=True)
    subprocess.run(["cargo", "tauri", "signer", "generate", "--ci", "--force", "-w", str(out / "test.key")], check=True)
    print(f"throwaway updater key in {out}")


def build(args: argparse.Namespace) -> None:
    pubkey = (args.key / "test.key.pub").read_text().strip()
    updater: dict[str, object] = {"pubkey": pubkey}
    if args.update_test:
        updater |= {"endpoints": [f"http://127.0.0.1:{PORT}/latest.json"], "dangerousInsecureTransportProtocol": True}
    config = {"version": args.version, "bundle": {"createUpdaterArtifacts": True}, "plugins": {"updater": updater}}
    patch = Path(tempfile.mkdtemp()) / "tauri.ci.json"
    patch.write_text(json.dumps(config))
    env = os.environ | {
        "TAURI_SIGNING_PRIVATE_KEY": str(args.key / "test.key"),
        "TAURI_SIGNING_PRIVATE_KEY_PASSWORD": "",
    }
    command = ["cargo", "tauri", "build", "--ci", "--bundles", args.bundles, "--config", str(patch)]
    if args.update_test:
        command += ["--features", "update-test"]
    shutil.rmtree(BUNDLES, ignore_errors=True)
    subprocess.run(command, cwd=TAURI, env=env, check=True)
    args.out.mkdir(parents=True, exist_ok=True)
    for kind in args.bundles.split(","):
        for file in (BUNDLES / kind).iterdir():
            if file.is_file() and file.name.endswith(INSTALLERS + tuple(i + ".sig" for i in INSTALLERS)):
                shutil.copy2(file, args.out / file.name)
                print(f"{file.name}: {file.stat().st_size:,} bytes")


def sizes(dirs: list[Path]) -> None:
    print("| installer | bytes | MB |\n|---|---:|---:|")
    for d in dirs:
        for file in sorted(d.iterdir()):
            if file.name.endswith(INSTALLERS):
                size = file.stat().st_size
                print(f"| {file.name} | {size:,} | {size / 1024**2:.1f} |")


def installer(d: Path) -> Path:
    suffix = "-setup.exe" if WINDOWS else ".AppImage"
    found = [f for f in d.iterdir() if f.name.endswith(suffix)]
    if len(found) != 1:
        sys.exit(f"expected one *{suffix} in {d}, found {[f.name for f in found]}")
    return found[0]


def serve(d: Path) -> None:
    handler = functools.partial(http.server.SimpleHTTPRequestHandler, directory=str(d))
    server = http.server.ThreadingHTTPServer(("127.0.0.1", PORT), handler)
    threading.Thread(target=server.serve_forever, daemon=True).start()


def lines(log: Path) -> list[str]:
    return log.read_text().splitlines() if log.exists() else []


def wait_for(log: Path, prefix: str, seconds: int) -> bool:
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if any(line.startswith(prefix) for line in lines(log)):
            return True
        time.sleep(2)
    return False


def update_test(old: Path, new: Path) -> None:
    work = Path(tempfile.mkdtemp(prefix="wq-update-"))
    served = work / "served"
    served.mkdir()
    update = installer(new)
    shutil.copy2(update, served / update.name)
    target = "windows-x86_64-nsis" if WINDOWS else "linux-x86_64-appimage"
    entry = {"url": f"http://127.0.0.1:{PORT}/{update.name}", "signature": Path(f"{update}.sig").read_text().strip()}
    now = datetime.datetime.now(datetime.UTC).strftime("%Y-%m-%dT%H:%M:%SZ")
    latest = {"version": "0.2.0", "notes": "update test", "pub_date": now, "platforms": {target: entry}}
    (served / "latest.json").write_text(json.dumps(latest, indent=2))
    serve(served)
    log = work / "update.log"
    env = os.environ | {"WQ_UPDATE_TEST": "update", "WQ_UPDATE_TEST_OUT": str(log)}
    if WINDOWS:
        app = install_windows(installer(old))
        subprocess.Popen([str(app)], env=env)
        # The app exits inside the install; the installer starts the new version (/R), which says it is up to date.
        ok = wait_for(log, "0.2.0 ", 300)
        if not ok:
            subprocess.Popen([str(app)], env=env)
            ok = wait_for(log, "0.2.0 ", 120)
        version = subprocess.run(
            ["powershell", "-NoProfile", "-Command", f"(Get-Item '{app}').VersionInfo.ProductVersion"],
            capture_output=True,
            text=True,
        ).stdout.strip()
        print(f"installed {app}: ProductVersion {version}")
    else:
        app = work / "WeQuant.AppImage"
        shutil.copy2(installer(old), app)
        app.chmod(0o755)
        run = ["xvfb-run", "-a", str(app)]
        subprocess.run(run, env=env, timeout=300)
        subprocess.run(run, env=env, timeout=300)
        ok = any(line.startswith("0.2.0 ") for line in lines(log))
    print("update log:\n  " + "\n  ".join(lines(log) or ["(empty)"]))
    if not ok or not any(line.startswith("0.1.0 install") for line in lines(log)):
        sys.exit("the update from 0.1.0 to 0.2.0 did not happen")
    print("updated 0.1.0 -> 0.2.0 through the updater")


def install_windows(setup: Path) -> Path:
    subprocess.run([str(setup), "/S"], check=True)
    base = Path(os.environ["LOCALAPPDATA"])
    for d in (base / "WeQuant", base / "Programs" / "WeQuant"):
        if (d / "wq-app.exe").exists():
            return d / "wq-app.exe"
    found = list(base.glob("**/wq-app.exe"))
    if not found:
        sys.exit("the installer left no wq-app.exe under %LOCALAPPDATA%")
    return found[0]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = parser.add_subparsers(dest="command", required=True)
    p = sub.add_parser("key")
    p.add_argument("dir", type=Path)
    p = sub.add_parser("build")
    p.add_argument("--key", type=Path, required=True)
    p.add_argument("--version", required=True)
    p.add_argument("--bundles", required=True)
    p.add_argument("--update-test", action="store_true")
    p.add_argument("--out", type=Path, required=True)
    p = sub.add_parser("sizes")
    p.add_argument("dirs", type=Path, nargs="+")
    p = sub.add_parser("update-test")
    p.add_argument("--old", type=Path, required=True)
    p.add_argument("--new", type=Path, required=True)
    args = parser.parse_args()
    if args.command == "key":
        key(args.dir)
    elif args.command == "build":
        build(args)
    elif args.command == "sizes":
        sizes(args.dirs)
    else:
        update_test(args.old, args.new)


if __name__ == "__main__":
    main()
