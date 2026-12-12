// Run with `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { wqCommand } from "./http.ts";
import { IPC, wantsIpc, type Where } from "./transport.ts";

const at = (url: string, tauri: boolean, override: string | null = null): Where => {
  const { protocol, hostname } = new URL(url);
  return { protocol, hostname, tauri, override };
};

test("IPC on the bundled app's own origin in a Tauri window: tauri://localhost on Linux, tauri.localhost on Windows", () => {
  assert.equal(wantsIpc(at("tauri://localhost/index.html", true)), true);
  assert.equal(wantsIpc(at("http://tauri.localhost/", true)), true);
  assert.equal(wantsIpc(at("https://tauri.localhost/", true)), true);
});

test("HTTP everywhere else: the dev window, a browser, the same origins without Tauri", () => {
  assert.equal(wantsIpc(at("http://127.0.0.1:5173/#/data", true)), false); // the dev window: Vite proxies /api to Python
  assert.equal(wantsIpc(at("http://localhost:5173/", true)), false);
  assert.equal(wantsIpc(at("http://127.0.0.1:8731/", false)), false); // wequant serve in a browser
  assert.equal(wantsIpc(at("tauri://localhost/", false)), false);
  assert.equal(wantsIpc(at("http://tauri.localhost/", false)), false);
});

test("the override turns IPC on in the dev window, and only in a Tauri window", () => {
  assert.equal(wantsIpc(at("http://127.0.0.1:5173/", true, "ipc")), true);
  assert.equal(wantsIpc(at("http://127.0.0.1:5173/", true, "http")), false);
  assert.equal(wantsIpc(at("http://127.0.0.1:5173/", true, "")), false);
  assert.equal(wantsIpc(at("http://127.0.0.1:8731/", false, "ipc")), false);
});

test("node, where nothing is a window, is HTTP", () => {
  assert.equal(IPC, false);
});

test("the command shown in the desktop app is `wq op` with the request on stdin, quoted for the shell", () => {
  assert.equal(wqCommand("runs_show", { id: "it's" }), `printf '%s' '{"id":"it'\\''s"}' | wq op runs_show`);
  assert.equal(wqCommand("labels", {}), "printf '%s' '{}' | wq op labels");
});
