"""Screens of the real pages in the desktop app's own window on CI (.github/workflows/desktop.yml): WebKitGTK on Linux,
WebView2 on Windows, so that display differences between the two webviews show up early.

  python tools/desktop/screens.py --out DIR [--app PATH] [--bundled]

Makes a demo home and serves it (`wequant serve`, with settings of its own), saves a code strategy and runs one
backtest there through the API, starts the Vite dev server in front of it on 127.0.0.1:5173 (the window's devUrl),
then runs the app: a plain `cargo build -p wq-app --features screens` (default target/debug/wq-app), which opens
PAGES one by one (src-tauri/src/screens.rs). Each page it says is ready is captured to DIR/<name>.png, cropped to the
window's page area; then the app goes on to the next. After the last page the page checks the real IPC: it calls the
app's operations command and listens to the change of a job (IPC_EXPECTED), and checks for updates (UPDATE_ANSWERED);
then the app says how many CSP violations the page met and whether the CSP is in force (CSP_EXPECTED). At last the app
closes its window as the user does and must end by itself. Linux runs it all on an Xvfb screen (xvfb-run), captures
with ImageMagick and types with xdotool; Windows makes its screen 1920x1080 if it is smaller and captures with
System.Drawing. DIR also gets the app's progress lines and the logs of serve, Vite and the app. Everything started here
is stopped at the end.

--bundled: the app was built with the pages embedded, as `cargo tauri build` builds it (`npm run build` in frontend/,
then `cargo build -p wq-app --features screens,tauri/custom-protocol`). Its window shows them from the app's own origin
under the CSP of src-tauri/tauri.conf.json, which Tauri does not apply to devUrl, and they talk IPC to wq-service,
where most operations answer not_ported. No demo home, serve or Vite: just the app, over BUNDLED_PAGES. Its queue
pretends to run a job when the window is to close, so the app asks first: the dialog is captured to
DIR/dialog-<key>.png and answered with each of KEYS. Under each open dialog, and while the jobs stop, the app asks its
window to close once more, which must change nothing.

Exit 1 if a page never said it was ready or was blank (React unmounted the app), the page came from elsewhere than
expected (OWN_ORIGINS when bundled, else DEV_ORIGIN), the IPC or update check went otherwise, or the CSP check did:
any violation, or the CSP not in force when bundled; or if the app had no job queue yet when the page asked for something
(QUEUE_EXPECTED), an answer to the dialog did something else (closing_expected), or the app did not end by itself.

Run from the repository root with uv and npm on PATH and frontend/node_modules installed.
"""

from __future__ import annotations

import argparse
import ctypes
import json
import os
import re
import shutil
import signal
import socket
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request
from pathlib import Path

ROOT = Path(__file__).resolve().parents[2]
FRONTEND = ROOT / "frontend"
WINDOWS = sys.platform == "win32"
APP = ROOT / "target" / "debug" / ("wq-app.exe" if WINDOWS else "wq-app")
WEB_PORT = 5173  # devUrl in src-tauri/tauri.conf.json
SCREEN = (1920, 1080)  # room for the 1440x960 window and its frame
QUIET_MAX = 360  # seconds without a progress line before giving up (the app waits up to 180 s for the first load)
# (name, hash) in the order the app opens them; {code} and {run} are the code strategy and the run made here.
PAGES = [
    ("today", "#/"),
    ("strategy", "#/strategy?id=demo-momentum"),
    ("strategy-list", "#/strategy?view=list"),
    ("strategy-new", "#/strategy?new=pick"),
    ("strategy-blank", "#/strategy?new=1"),
    ("strategy-code", "#/strategy?id={code}"),
    ("picks", "#/picks?id=demo-momentum"),
    ("backtest", "#/backtest"),
    ("backtest-run", "#/backtest?run={run}"),
    ("data", "#/data"),
    ("stock", "#/stock/600030.SH"),
]
# The bundled build's pages: one of each kind and the first-run setup, from the app's own origin; with no data behind
# them (the operations they call answer not_ported), so nothing needs to be made first.
BUNDLED_PAGES = [
    ("today", "#/"),
    ("strategy-list", "#/strategy?view=list"),
    ("strategy-new", "#/strategy?new=pick"),
    ("strategy-blank", "#/strategy?new=1"),
    ("picks", "#/picks"),
    ("backtest", "#/backtest"),
    ("data", "#/data"),
    ("stock", "#/stock/600030.SH"),
    ("setup", "#/setup"),
]
# Where the pages come from: the app's own origin (Linux; Windows, where WebView2 serves it as http(s)), else Vite.
OWN_ORIGINS = ["tauri://localhost", "http://tauri.localhost", "https://tauri.localhost"]
DEV_ORIGIN = f"http://127.0.0.1:{WEB_PORT}"
# The IPC check's lines: `op` answers labels (ported in wq-service) with raw bytes that are call_text's text, so the
# command, the capability and the IPC channel work and the page gets the bytes the app sends, and the page heard the
# app's job event and stopped listening.
IPC_EXPECTED = ["ipc answered", "event heard"]
# The update check's line: update_check answered through the real IPC, with a version (newer or not) or with one of the
# app's own reasons (no_release while GitHub has no release, network without a network). `update refused ...` means
# the command or its permission is missing.
UPDATE_ANSWERED = re.compile(r"update (answered|failed [a-z_]+)")
# The CSP check's lines, bundled or not: no violation on any page or in the IPC check; and an inline script added to
# the page is refused where the CSP is in force (the bundled build) and runs where it is not (Tauri leaves devUrl
# alone), so the count of 0 is not a watch that sees nothing.
CSP_EXPECTED = {True: ["csp 0", "csp-probe blocked"], False: ["csp 0", "csp-probe allowed"]}
# The queue check's line: the app has its job queue before the page's first operation, so jobs_list never answers
# without it.
QUEUE_EXPECTED = ["queue there"]
# How the bundled build's dialog before closing is answered, in this order: Enter at once, Esc, closing the dialog, all
# of which keep the window, then the button 停下并关闭. Linux leaves `x` out: GTK makes Esc close the dialog.
KEYS = ["enter", "escape", "x", "stop"] if WINDOWS else ["enter", "escape", "stop"]
DIALOG = "要关闭 WeQuant 吗？"  # TITLE in src-tauri/src/closing.rs
STOPPING = "WeQuant 正在停下后台任务…"  # the window's title while the jobs stop
# Windows: the screen at 1920x1080 (the runner's is smaller than the window), then its size, as "<result> <w> <h>".
SET_SCREEN = r"""
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class WqScreen {
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Ansi)]
    public struct DEVMODE {
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmDeviceName;
        public short dmSpecVersion, dmDriverVersion, dmSize, dmDriverExtra;
        public int dmFields, dmPositionX, dmPositionY, dmDisplayOrientation, dmDisplayFixedOutput;
        public short dmColor, dmDuplex, dmYResolution, dmTTOption, dmCollate;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string dmFormName;
        public short dmLogPixels;
        public int dmBitsPerPel, dmPelsWidth, dmPelsHeight, dmDisplayFlags, dmDisplayFrequency;
        public int dmICMMethod, dmICMIntent, dmMediaType, dmDitherType, dmReserved1, dmReserved2;
        public int dmPanningWidth, dmPanningHeight;
    }
    [DllImport("user32.dll", CharSet = CharSet.Ansi)]
    static extern bool EnumDisplaySettings(string device, int mode, ref DEVMODE dm);
    [DllImport("user32.dll", CharSet = CharSet.Ansi)]
    static extern int ChangeDisplaySettings(ref DEVMODE dm, int flags);
    public static int Set(int width, int height) {
        DEVMODE dm = new DEVMODE();
        dm.dmSize = (short)Marshal.SizeOf(typeof(DEVMODE));
        if (!EnumDisplaySettings(null, -1, ref dm)) return -100;
        if (dm.dmPelsWidth >= width && dm.dmPelsHeight >= height) return 0;
        dm.dmPelsWidth = width;
        dm.dmPelsHeight = height;
        dm.dmFields = 0x80000 | 0x100000;
        return ChangeDisplaySettings(ref dm, 0);
    }
}
'@
$result = [WqScreen]::Set($args[0], $args[1])
Add-Type -AssemblyName System.Windows.Forms
$bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
"$result $($bounds.Width) $($bounds.Height)"
"""
# Windows: the screen rectangle x y w h to a PNG.
CAPTURE = r"""
param([int]$x, [int]$y, [int]$w, [int]$h, [string]$path)
Add-Type -AssemblyName System.Drawing
$bitmap = New-Object System.Drawing.Bitmap $w, $h
$graphics = [System.Drawing.Graphics]::FromImage($bitmap)
$graphics.CopyFromScreen($x, $y, 0, 0, $bitmap.Size)
$bitmap.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
"""

children: list[subprocess.Popen] = []


def log(message: str) -> None:
    print(f"[screens] {message}", flush=True)


def start(name: str, command: list[str], cwd: Path, env: dict[str, str], logs: Path) -> subprocess.Popen:
    """A background process writing to logs/<name>.log. Linux: in a session of its own, so that stop() ends what it
    started too; Windows: taskkill /T does that."""
    log(f"& {' '.join(command)}  (log: {name}.log)")
    out = (logs / f"{name}.log").open("w", encoding="utf-8")
    extra = {"creationflags": subprocess.CREATE_NO_WINDOW} if WINDOWS else {"start_new_session": True}
    child = subprocess.Popen(command, cwd=cwd, env=env, stdin=subprocess.DEVNULL, stdout=out, stderr=out, **extra)
    children.append(child)
    return child


def stop(child: subprocess.Popen) -> None:
    if child.poll() is not None:
        return
    if WINDOWS:
        subprocess.run(["taskkill", "/pid", str(child.pid), "/T", "/F"], capture_output=True)
    else:
        try:
            os.killpg(child.pid, signal.SIGTERM)
        except ProcessLookupError:
            pass
    try:
        child.wait(timeout=30)
    except subprocess.TimeoutExpired:
        child.kill()


def free_port() -> int:
    with socket.socket() as s:
        s.bind(("127.0.0.1", 0))
        return s.getsockname()[1]


def wait_url(url: str, seconds: float, child: subprocess.Popen) -> None:
    end = time.monotonic() + seconds
    while time.monotonic() < end:
        if child.poll() is not None:
            sys.exit(f"{child.args[0]} ended ({child.returncode}) before {url} answered")
        try:
            with urllib.request.urlopen(url, timeout=5):
                return
        except urllib.error.HTTPError as error:
            if error.code < 500:
                return
        except OSError:
            pass
        time.sleep(0.5)
    sys.exit(f"timed out waiting for {url}")


def token(port: int) -> str:
    """The token this start of serve drew (P0): every API request carries it in X-WeQuant-Token."""
    with urllib.request.urlopen(f"http://127.0.0.1:{port}/api/token", timeout=10) as response:
        return json.load(response)["token"]


def post(port: int, operation: str, body: dict, timeout: float = 120) -> dict:
    data = json.dumps(body).encode()
    request = urllib.request.Request(f"http://127.0.0.1:{port}/api/{operation}", data=data, method="POST")
    request.add_header("Content-Type", "application/json")
    request.add_header("X-WeQuant-Token", token(port))
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            return json.load(response)
    except urllib.error.HTTPError as error:
        sys.exit(f"{operation}: HTTP {error.code} {error.read().decode(errors='replace')}")


def seed(port: int) -> dict[str, str]:
    """A code strategy (the first example of the code reference) and one run of the demo momentum strategy; the first
    backtest compiles numba's kernels, which takes minutes on Windows."""
    example = post(port, "strategy_code_reference", {})["examples"][0]
    code = post(port, "strategy_save", {"code": example["code"], "name": example["title"]})["id"]
    log(f"saved code strategy {code} ({example['title']})")
    started = time.monotonic()
    run = post(port, "backtest", {"saved": {"id": "demo-momentum"}}, timeout=1800)["run_id"]
    log(f"backtest run {run} in {time.monotonic() - started:.0f} s")
    return {"code": code, "run": run}


def screen_size(work: Path) -> tuple[int, int]:
    """The screen the captures come from: Linux's Xvfb screen; Windows' after making it 1920x1080 if it is smaller."""
    if not WINDOWS:
        return SCREEN
    script = work / "screen.ps1"
    script.write_text(SET_SCREEN, encoding="utf-8")
    ps = ["powershell", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", str(script)]
    answer = subprocess.run([*ps, *map(str, SCREEN)], capture_output=True, text=True)
    log(f"screen: {answer.stdout.strip()} {answer.stderr.strip()}".strip())
    try:
        result, width, height = (int(v) for v in answer.stdout.split()[-3:])
    except ValueError:
        log(f"no screen size from PowerShell; captures assume {SCREEN[0]}x{SCREEN[1]}")
        return SCREEN
    if result != 0:
        log(f"ChangeDisplaySettings said {result}: captures may miss part of the window")
    return width, height


def capture(png: Path, rect: tuple[int, int, int, int] | None, screen: tuple[int, int], work: Path) -> None:
    """The window's page area, clipped to the screen; the whole screen if the app did not say where it is."""
    x, y, w, h = rect or (0, 0, *screen)
    x, y = max(x, 0), max(y, 0)
    w, h = min(w, screen[0] - x), min(h, screen[1] - y)
    if WINDOWS:
        script = work / "capture.ps1"
        if not script.exists():
            script.write_text(CAPTURE, encoding="utf-8")
        ps = ["powershell", "-NoProfile", "-NonInteractive", "-ExecutionPolicy", "Bypass", "-File", str(script)]
        args = ["-x", str(x), "-y", str(y), "-w", str(w), "-h", str(h), "-path", str(png)]
        subprocess.run([*ps, *args], check=True)
    else:
        whole = work / "screen.png"
        subprocess.run(["import", "-window", "root", str(whole)], check=True)
        subprocess.run(["convert", str(whole), "-crop", f"{w}x{h}+{x}+{y}", "+repage", str(png)], check=True)
    log(f"{png.name}: {w}x{h} at {x},{y}, {png.stat().st_size:,} bytes")


def dialog() -> int:
    """The open dialog's window, waited for."""
    if not WINDOWS:
        find = ["xdotool", "search", "--sync", "--onlyvisible", "--name", DIALOG]
        return int(subprocess.run(find, capture_output=True, text=True, timeout=30, check=True).stdout.split()[0])
    find_window = ctypes.WinDLL("user32").FindWindowW
    find_window.restype = ctypes.c_void_p
    end = time.monotonic() + 30
    while not (window := find_window("#32770", DIALOG)):
        if time.monotonic() > end:
            raise RuntimeError("the dialog has no window")
        time.sleep(0.2)
    return window


def press(key: str) -> None:
    """Answer the open dialog as a user does: Enter, Esc, its close button (`x`), or the second button (`stop`)."""
    window = dialog()
    if WINDOWS:
        press_windows(window, key)
        return
    keys = {"enter": ["Return"], "escape": ["Escape"], "stop": ["Tab", "Return"]}[key]
    # No window manager gives the dialog the keyboard on Xvfb.
    subprocess.run(
        ["xdotool", "windowfocus", "--sync", str(window), "key", "--delay", "100", *keys], timeout=30, check=True
    )


def press_windows(window: int, key: str) -> None:
    user32 = ctypes.WinDLL("user32")
    user32.GetForegroundWindow.restype = ctypes.c_void_p
    end = time.monotonic() + 30
    if key == "x":
        user32.PostMessageW(ctypes.c_void_p(window), 0x0010, None, None)  # WM_CLOSE, as its close button sends
        return
    while user32.GetForegroundWindow() != window:
        if time.monotonic() > end:
            raise RuntimeError("the dialog does not get the keyboard")
        user32.SetForegroundWindow(ctypes.c_void_p(window))
        time.sleep(0.2)
    for code in {"enter": [0x0D], "escape": [0x1B], "stop": [0x09, 0x0D]}[key]:  # Tab goes to the second button
        user32.keybd_event(code, 0, 0, None)
        user32.keybd_event(code, 0, 2, None)  # KEYEVENTF_KEYUP
        time.sleep(0.2)


def lines(progress: Path) -> list[str]:
    """The app's complete progress lines so far."""
    text = progress.read_text(encoding="utf-8") if progress.exists() else ""
    return text.split("\n")[:-1]


def walk(app: subprocess.Popen, progress: Path, out: Path, screen: tuple[int, int], work: Path) -> list[str]:
    """Capture each page the app says is ready and tell it so, and answer its dialogs; the pages captured."""
    shot: list[str] = []
    rect = None
    seen, last = 0, time.monotonic()
    while True:
        now = lines(progress)
        for line in now[seen:]:
            log(f"app: {line}")
            kind, _, rest = line.partition(" ")
            if kind == "window":
                x, y, w, h = (int(v) for v in rest.split())
                rect = (x, y, w, h)
            elif kind == "ready":
                capture(out / f"{rest}.png", rect, screen, work)
                shot.append(rest)
                progress.with_name(f"{rest}.done").touch()
            elif kind == "dialog":
                dialog()
                time.sleep(1)  # it is drawn
                capture(out / f"dialog-{rest}.png", None, screen, work)
                progress.with_name(f"dialog-{rest}.done").touch()
            elif kind == "again":
                press(rest)
        if len(now) > seen:
            seen, last = len(now), time.monotonic()
        if now and (now[-1] == "done" or now[-1].startswith("error")):
            break
        if app.poll() is not None:
            log(f"the app ended ({app.returncode})")
            break
        if time.monotonic() - last > QUIET_MAX:
            log(f"no word from the app in {QUIET_MAX} s")
            break
        time.sleep(0.2)
    try:
        app.wait(timeout=30)
    except subprocess.TimeoutExpired:
        log("the app did not exit")
    return shot


def checked(said: list[str], kinds: tuple[str, ...] = ("ipc", "event")) -> list[str]:
    """The lines of these kinds: the IPC check's (`ipc ...`, `event ...`) unless asked for others."""
    return [line for line in said if line.split(" ", 1)[0] in kinds]


def about(said: list[str], kind: str) -> list[str]:
    """What the lines of one kind say (`slow <name>`: the names)."""
    return [line.split(" ", 1)[1] for line in said if line.split(" ", 1)[0] == kind and " " in line]


def quoted(lines: list[str]) -> str:
    return ", ".join(f"`{line}`" for line in lines) or "no outcome"


CSP_KINDS = ("csp", "csp-probe")
CLOSING_KINDS = ("kept", "stopping", "held")


def closing_expected(bundled: bool) -> list[str]:
    """What the app says while its window closes: without a job nothing."""
    return [*(f"kept {key}" for key in KEYS if key != "stop"), f"stopping {STOPPING}", "held"] if bundled else []


def summary(pages: list[tuple[str, str]], shot: list[str], said: list[str], bundled: bool) -> str:
    """A Markdown table of the pages, then where they came from and the IPC and CSP checks' outcomes, for the job
    summary."""
    slow, blank = set(about(said, "slow")), set(about(said, "blank"))
    rows = []
    for name, hash in pages:
        state = "captured" if name in shot else "never ready"
        state += (", still loading" if name in slow else "") + (", blank" if name in blank else "")
        rows.append(f"| {name} | `{hash}` | {state} |")
    title = f"### Screens ({'Windows' if WINDOWS else 'Linux'}{', bundled' if bundled else ''})"
    facts = [f"- origin: {quoted(about(said, 'origin'))}", f"- IPC check: {quoted(checked(said))}"]
    facts.append(f"- update check: {quoted(checked(said, ('update',)))}")
    facts.append(f"- CSP check: {quoted(checked(said, CSP_KINDS))}")
    facts.append(f"- closing: {quoted(checked(said, ('queue', *CLOSING_KINDS, 'done')))}")
    facts += [f"  - blocked `{line}`" for line in about(said, "blocked")]
    return "\n".join([title, "", "| page | hash | screen |", "|---|---|---|", *rows, "", *facts])


def verdict(
    pages: list[tuple[str, str]], shot: list[str], said: list[str], bundled: bool, ended: int | None
) -> list[str]:
    """What went wrong, if anything; ended is the app's exit code, None if it had to be stopped."""
    wrong = []
    missing = [name for name, _ in pages if name not in shot]
    if missing:
        wrong.append(f"never ready: {', '.join(missing)}")
    if about(said, "blank"):
        wrong.append(f"blank, React unmounted the app: {', '.join(about(said, 'blank'))}")
    origins, came = OWN_ORIGINS if bundled else [DEV_ORIGIN], about(said, "origin")
    if not came or any(origin not in origins for origin in came):
        wrong.append(f"the pages came from {came or 'nowhere said'}, expected one of {origins}")
    if checked(said) != IPC_EXPECTED:
        wrong.append(f"IPC check: {checked(said) or 'no outcome'}, expected {IPC_EXPECTED}")
    updates = checked(said, ("update",))
    if len(updates) != 1 or not UPDATE_ANSWERED.fullmatch(updates[0]):
        wrong.append(f"update check: {updates or 'no outcome'}, expected `update answered` or `update failed <code>`")
    if checked(said, CSP_KINDS) != CSP_EXPECTED[bundled]:
        blocked = "".join(f"\n  blocked {line}" for line in about(said, "blocked"))
        wrong.append(
            f"CSP check: {checked(said, CSP_KINDS) or 'no outcome'}, expected {CSP_EXPECTED[bundled]}{blocked}"
        )
    if checked(said, ("queue",)) != QUEUE_EXPECTED:
        wrong.append(f"job queue: {checked(said, ('queue',)) or 'no outcome'}, expected {QUEUE_EXPECTED}")
    if checked(said, CLOSING_KINDS) != closing_expected(bundled):
        wrong.append(f"closing: {checked(said, CLOSING_KINDS) or 'no outcome'}, expected {closing_expected(bundled)}")
    if said[-1:] != ["done"] or ended != 0:
        wrong.append(f"the app did not end by itself with its window: exit code {ended}, last line {said[-1:]}")
    return wrong


def screens(app_path: Path, out: Path, bundled: bool) -> int:
    out.mkdir(parents=True, exist_ok=True)
    work = Path(tempfile.mkdtemp(prefix="wq-screens-"))
    logs = out / "logs"
    logs.mkdir(exist_ok=True)
    progress = work / "progress" / "screens.log"
    progress.parent.mkdir()
    uv = shutil.which("uv") or "uv"
    npm = shutil.which("npm") or "npm"
    home, settings = work / "demo-home", work / "settings"
    settings.mkdir()
    pages: list[tuple[str, str]] = []
    shot: list[str] = []
    ended: int | None = None
    try:
        pages = BUNDLED_PAGES if bundled else backend(home, settings, logs, uv, npm)
        screen = screen_size(work)
        listed = ";".join(f"{name}={hash}" for name, hash in pages)
        env = os.environ | {"WQ_SCREENS": listed, "WQ_SCREENS_OUT": str(progress), "RUST_BACKTRACE": "1"}
        env["WQ_SCREENS_CLOSE"] = ",".join(KEYS) if bundled else ""
        app = start("app", [str(app_path)], ROOT, env, logs)
        shot = walk(app, progress, out, screen, work)
        ended = app.poll()
    finally:
        for child in reversed(children):
            stop(child)
        if progress.exists():
            shutil.copy2(progress, logs / "screens.log")
    said = lines(progress)
    pages = pages or (BUNDLED_PAGES if bundled else PAGES)
    table = summary(pages, shot, said, bundled)
    print(table)
    if os.environ.get("GITHUB_STEP_SUMMARY"):
        with open(os.environ["GITHUB_STEP_SUMMARY"], "a", encoding="utf-8") as f:
            f.write(table + "\n")
    wrong = verdict(pages, shot, said, bundled, ended)
    for what in wrong:
        log(what)
    if wrong:
        return 1
    checks = ", ".join(IPC_EXPECTED + checked(said, ("update",)) + CSP_EXPECTED[bundled] + closing_expected(bundled))
    log(f"{len(shot)} screens in {out}, from {about(said, 'origin')[0]}; checks: {checks}")
    return 0


def backend(home: Path, settings: Path, logs: Path, uv: str, npm: str) -> list[tuple[str, str]]:
    """The dev build's backend: a demo home served by `wequant serve`, a code strategy and a run made there, and Vite
    in front of it on devUrl; PAGES with the strategy and the run filled in."""
    log(f"demo home in {home}")
    demo = [uv, "run", "--frozen", "python", "-m", "tools.demo_home", "--out", str(home)]
    subprocess.run(demo, cwd=ROOT, check=True)
    api = free_port()
    # The serve's settings (data folder, first-run choices) stay in this run's folder.
    isolated = {"APPDATA" if WINDOWS else "XDG_CONFIG_HOME": str(settings), "PYTHONUNBUFFERED": "1"}
    command = [uv, "run", "--frozen", "wequant", "serve", "--home", str(home), "--port", str(api)]
    serve = start("serve", command, ROOT, os.environ | isolated, logs)
    wait_url(f"http://127.0.0.1:{api}/", 300, serve)
    made = seed(api)
    web = {"WQ_API_PORT": str(api), "WQ_WEB_PORT": str(WEB_PORT)}
    vite = start("vite", [npm, "run", "dev", "--", "--strictPort"], FRONTEND, os.environ | web, logs)
    wait_url(f"http://127.0.0.1:{WEB_PORT}/", 120, vite)
    return [(name, hash.format(**made)) for name, hash in PAGES]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--out", type=Path, required=True)
    parser.add_argument("--app", type=Path, default=APP)
    parser.add_argument("--bundled", action="store_true", help="the app has the pages embedded (see above)")
    args = parser.parse_args()
    # Strategy titles are Chinese; a Windows console's code page (cp1252 on the CI runners) has no such characters.
    sys.stdout.reconfigure(encoding="utf-8", errors="replace")
    if not WINDOWS and not os.environ.get("DISPLAY"):
        # Everything on one Xvfb screen: the app's window and the captures.
        xvfb = ["xvfb-run", "-a", "-s", f"-screen 0 {SCREEN[0]}x{SCREEN[1]}x24"]
        sys.exit(subprocess.run([*xvfb, sys.executable, str(Path(__file__).resolve()), *sys.argv[1:]]).returncode)
    sys.exit(screens(args.app.resolve(), args.out.resolve(), args.bundled))


if __name__ == "__main__":
    main()
