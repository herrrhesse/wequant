// Run with `npm test`. Synthetic bodies only (D20).
import assert from "node:assert/strict";
import { test } from "node:test";
import { ApiError, classify, notPorted, Unreachable } from "./http.ts";
import type { ErrorBody } from "./types.gen";

test("a reply is a result on 2xx JSON, the ErrorBody otherwise, and 'unreachable' when no backend answered", () => {
  const body = JSON.stringify({ exit: 3, name: "NOT_FOUND", message: "no run x", detail: [], complete: true });
  assert.deepEqual(classify(200, '{"a":1}'), { kind: "ok", value: { a: 1 } });
  assert.equal(classify(404, body).kind, "error");
  assert.equal(classify(404, "<!doctype html><title>Not found</title>").kind, "unreachable");
  assert.equal(classify(500, '{"detail":"Internal Server Error"}').kind, "unreachable");
});

test("not_ported is an ErrorBody with a detail of that code, whichever detail it is", () => {
  const detail = (code: string) => ({ code, message: code, loc: [], path: [], position: null, hint: null });
  const failed = (...codes: string[]) => new ApiError(422, { exit: 2, name: "USAGE", message: "m", detail: codes.map(detail), complete: true } as ErrorBody, "data_status");
  assert.equal(notPorted(failed("not_ported")), true);
  assert.equal(notPorted(failed("out_of_range", "not_ported")), true);
  assert.equal(notPorted(failed("unknown_operation")), false);
  assert.equal(notPorted(failed()), false);
  assert.equal(notPorted(new Unreachable("data_status")), false);
});

// The token (P0): a fresh copy of the module per test, since it keeps the token it read; fetch answers from a script.
type Answer = { status: number; body: unknown };
async function client(answer: (path: string, token: string | null) => Answer) {
  const seen: string[] = [];
  globalThis.fetch = (async (path: string, init?: RequestInit) => {
    const token = new Headers(init?.headers).get("x-wequant-token");
    seen.push(`${path} ${token ?? "-"}`);
    const { status, body } = answer(path, token);
    return new Response(typeof body === "string" ? body : JSON.stringify(body), { status });
  }) as typeof fetch;
  const http = (await import(`./http.ts?copy=${Math.random()}`)) as typeof import("./http.ts");
  return { http, seen };
}
const refused = (code: string) => ({ exit: 2, name: "USAGE", message: code, detail: [{ code, message: code, loc: [], path: [], position: null, hint: null }], complete: true });

test("concurrent calls read the token once and send it", async () => {
  const { http, seen } = await client((path) => (path === "/api/token" ? { status: 200, body: { token: "a" } } : { status: 200, body: {} }));
  await Promise.all([http.call("labels", {}), http.call("labels", {}), http.call("labels", {})]);
  assert.deepEqual(seen.sort(), ["/api/labels a", "/api/labels a", "/api/labels a", "/api/token -"]);
});

test("a refused token is read again and the request sent once more, and only once", async () => {
  let accepted = "old";
  const { http, seen } = await client((path, token) => {
    if (path === "/api/token") return { status: 200, body: { token: accepted } };
    return token === accepted ? { status: 200, body: { ok: 1 } } : { status: 403, body: refused("wrong_token") };
  });
  await http.call("labels", {});
  accepted = "new"; // the server restarted with a new token
  assert.deepEqual(await http.call("labels", {}), { ok: 1 });
  const read = seen.length;
  const refuses = await client((path) => (path === "/api/token" ? { status: 200, body: { token: "x" } } : { status: 403, body: refused("wrong_token") }));
  await assert.rejects(refuses.http.call("labels", {}), (e) => e instanceof refuses.http.ApiError && e.body.detail?.[0]?.code === "wrong_token");
  assert.deepEqual(seen.slice(0, read), ["/api/token -", "/api/labels old", "/api/labels old", "/api/token -", "/api/labels new"]);
  assert.deepEqual(refuses.seen, ["/api/token -", "/api/labels x", "/api/token -", "/api/labels x"]); // refused even when fresh
});

test("no token is no backend, and an ErrorBody instead of the token is the server's answer", async () => {
  const none = await client(() => ({ status: 404, body: "<!doctype html><title>Not found</title>" }));
  await assert.rejects(none.http.call("labels", {}), (e) => e instanceof none.http.Unreachable);
  const host = await client(() => ({ status: 403, body: refused("wrong_host") }));
  await assert.rejects(host.http.call("labels", {}), (e) => e instanceof host.http.ApiError && e.status === 403);
});

test("a path gets the token in its query", async () => {
  const { http } = await client(() => ({ status: 200, body: { token: "a b" } }));
  assert.equal(await http.withToken("api/exports/x.wqrun"), "api/exports/x.wqrun?token=a%20b");
});
