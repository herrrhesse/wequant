# src-tauri: the desktop app (wq-app)

A Tauri 2 window over the React frontend, plan stages P6 and P7. It opens no network port. The page can call one IPC
command, `op` (an operation by name with its request), listen to one event, `wq:job` (job progress), and open the
system's open and save dialogs (tauri-plugin-dialog). Nothing is ported yet, so `op` answers every operation with the
`not_ported` ErrorBody, as `wq op` does. Once wq-service has its `call()`, `op` hands requests to it.

The page chooses its transport once, when it loads (`frontend/src/api/transport.ts`): IPC on the bundled app's own
origin (`tauri://localhost` on Linux, `http://tauri.localhost` on Windows), HTTP everywhere else, the dev window
included, which works through the Vite proxy. In IPC the exports and imports go through the save and open dialogs (the
ops get the file's path; nothing is uploaded or downloaded), the data folder through the folder dialog, and the
equivalent command developer mode shows is `wq op`. To try IPC in the dev window, in its devtools:
`localStorage.setItem("wequant.transport", "ipc"); location.reload()`; remove the key to go back.

## Building

- Linux needs the WebKitGTK headers: `libwebkit2gtk-4.1-dev librsvg2-dev`, plus `patchelf file xdg-utils` for the
  AppImage. Windows needs nothing beyond Rust and Node; WebView2 ships with Windows 10 and 11.
- The app is a workspace member but not a default member, so plain `cargo build` / `test` / `clippy` at the root
  leave it out. Use `-p wq-app`.
- cargo-tauri 2.13: `cargo install tauri-cli --version 2.13.0 --locked`, or `cargo binstall tauri-cli@2.13.0`.

## Development window

The window loads the Vite dev server, which proxies `/api` to the Python `wequant serve`:

1. `uv run wequant serve --port 8731`
2. In `frontend/`: `WQ_API_PORT=8731 npm run dev`. The dev server must be on 127.0.0.1:5173, which is devUrl.
3. In `src-tauri/`: `cargo tauri dev`

The window shows the real pages in WebView2 (Windows) or WebKitGTK (Linux), so differences from Chrome show up early.

## Installers

`cargo tauri build` builds `frontend/dist` first, then writes the installers under `target/release/bundle/`:
NSIS and MSI on Windows, AppImage and deb on Linux.

The desktop workflow (`.github/workflows/desktop.yml`, driven by `tools/desktop/ci.py`) builds them on both systems
and keeps them as artifacts. It signs them with a throwaway key made for that run, then checks that v0.1.0 updates
itself to v0.2.0 through the updater from a local server.

## Licenses

The app's dependencies follow the root `deny.toml`, which covers the whole workspace with this app (`cargo deny check`
in ci.yml): permissive licenses for every crate, MPL-2.0 crate by crate, GPL, LGPL and AGPL never
(`tools/tests/test_license_policy.py` fails if one is ever allowed).

`frontend/public/THIRD-PARTY-LICENSES.md` lists every crate in the executable on either system and every npm package
in the pages, with their license texts. The 关于 dialog (the link at the foot of every page) shows it, and the
installers put it beside the app (`bundle.resources`). After changing dependencies, run `npm run build` in
`frontend/`, then `python tools/desktop/licenses.py` (needs cargo-about 0.9.3), and commit the file: the workflow's
`licenses` job makes it again and fails on any difference.

## Screens on CI

The workflow's `screens` job captures the real pages in the app's window on both webviews, WebKitGTK on Linux (on an
Xvfb screen) and WebView2 on Windows, and keeps them as the artifacts `screens-Linux` and `screens-Windows`.
`tools/desktop/screens.py` makes a demo home with a code strategy and a run, serves it, starts the Vite dev server in
front of it and runs a dev build with the CI-only feature `screens` (`cargo build -p wq-app --features screens`): with
WQ_SCREENS set, the app opens each page in turn, waits until it shows no loading text, and says so in the file
WQ_SCREENS_OUT names; the script captures the window, then lets it go on (src/screens.rs). After the last page the page
calls `op` and listens to `wq:job` through `window.__TAURI_INTERNALS__`, and the app sends it one job event; the screens
job fails unless `op` answered with `not_ported` and the event arrived. That proves the command, the capability and the
IPC channel on both webviews, but not the CSP, which Tauri applies only to the pages it serves itself, not to devUrl.
Release builds don't have the feature.

## Settings that matter

- `dragDropEnabled: false`: otherwise the webview takes file drops itself, and the page's own drops (strategy files
  on 我的策略 and on the code window) never arrive.
- The CSP loads nothing remote. Scripts come from the app itself; `connect-src` allows only the IPC origins
  (`ipc:` on Linux, `http://ipc.localhost` on Windows).
- `capabilities/main.json` grants the main window `op`, listening to events and the dialog plugin's open, save and
  message, nothing else. build.rs declares `op` as the app's one command, so any other command would be refused. Message
  is there because the plugin replaces `window.confirm` with an async one that asks through it (its init script, in
  every page of the window), so the pages await their confirmations (`frontend/src/components/confirmed.ts`).
- The updater's public key is empty here; until it is set, no update can be verified. The release key and its
  protected CI secret are the user's decision. Endpoints: GitHub's `latest.json` for now; the CNB mirror's address
  will go first once it exists.
