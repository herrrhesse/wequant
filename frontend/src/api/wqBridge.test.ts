// Run with `npm test`. scripts/wq-bridge.mjs, the e2e tests' HTTP face of the Rust version: which files it lets the
// browser download.
import assert from "node:assert/strict";
import { mkdirSync, mkdtempSync, rmSync, symlinkSync, writeFileSync } from "node:fs";
import { createServer, request } from "node:http";
import type { AddressInfo } from "node:net";
import { tmpdir } from "node:os";
import { join } from "node:path";
import { after, before, test } from "node:test";
import { bridge } from "../../scripts/wq-bridge.mjs";

const base = mkdtempSync(join(tmpdir(), "wq-bridge-"));
const home = join(base, "home");
let server: ReturnType<typeof bridge>;
let port = 0;

/** GET path as it is written: fetch would resolve its "..". */
const get = (path: string, headers: Record<string, string> = {}) =>
  new Promise<{ status?: number; text: string }>((ok, fail) => {
    const asked = request({ host: "127.0.0.1", port, path, headers }, (res) => {
      let text = "";
      res.setEncoding("utf8").on("data", (part: string) => (text += part));
      res.on("end", () => ok({ status: res.statusCode, text }));
    });
    asked.on("error", fail).end();
  });

before(async () => {
  mkdirSync(join(home, "exports", "folder"), { recursive: true });
  for (const [name, text] of [["exports/动量.json", "{}"], ["exports/folder/deep.json", "deep"], ["secret.json", "secret"]] as const) writeFileSync(join(home, name), text);
  if (process.platform !== "win32") symlinkSync(join(home, "secret.json"), join(home, "exports", "link.json")); // Windows asks for a right to make one
  const free = createServer().listen(0, "127.0.0.1");
  await new Promise((ok) => free.once("listening", ok));
  port = (free.address() as AddressInfo).port; // the bridge names it in the hosts it answers
  await new Promise((ok) => free.close(ok));
  server = bridge({ wq: "", home, dist: base, port, extra: [] }).listen(port, "127.0.0.1");
  await new Promise((ok) => server.once("listening", ok));
});

after(() => {
  server.close();
  rmSync(base, { recursive: true, force: true });
});

test("a download is a file of exports/ and nothing else", async () => {
  const { token } = JSON.parse((await get("/api/token")).text) as { token: string };
  const asked = (name: string) => get(`/api/exports/${name}?token=${encodeURIComponent(token)}`);
  assert.deepEqual(await asked(encodeURIComponent("动量.json")), { status: 200, text: "{}" });
  const others = ["", ".", "none.json", "folder", "folder/deep.json", "link.json", "%"];
  const paths = ["../secret.json", "../exports/../secret.json", "folder/deep.json", join(home, "secret.json"), join(home, "exports", "动量.json"), "a\0b"];
  for (const name of [...others, ...paths.map(encodeURIComponent)]) {
    const { status, text } = await asked(name);
    assert.equal(status, 404, name);
    assert.doesNotMatch(text, /^(secret|deep)$/, name);
  }
});

test("a download needs the token", async () => {
  const path = `/api/exports/${encodeURIComponent("动量.json")}`;
  assert.equal((await get(path)).status, 403);
  assert.equal((await get(`${path}?token=wrong`)).status, 403);
});
