import assert from "node:assert/strict";
import { test } from "node:test";
import { MAX_CODE, baseName, decodeText, fileText, strategiesIn } from "./codeFile.ts";

const utf8 = (s: string) => new TextEncoder().encode(s);
function utf16(s: string, big: boolean): Uint8Array {
  const out = new Uint8Array(2 + s.length * 2);
  out.set(big ? [0xfe, 0xff] : [0xff, 0xfe]);
  for (let i = 0; i < s.length; i++) {
    const c = s.charCodeAt(i);
    out[2 + 2 * i] = big ? c >> 8 : c & 0xff;
    out[3 + 2 * i] = big ? c & 0xff : c >> 8;
  }
  return out;
}

test("UTF-8 with and without its BOM, UTF-16 by its BOM (both byte orders) read as the same text", () => {
  const s = '{"top_n": 5, "name": "周线 📈"}\n';
  assert.equal(decodeText(utf8(s)), s);
  assert.equal(decodeText(new Uint8Array([0xef, 0xbb, 0xbf, ...utf8(s)])), s);
  assert.equal(decodeText(utf16(s, false)), s);
  assert.equal(decodeText(utf16(s, true)), s);
});

test("binary files are not text: invalid UTF-8, NUL bytes, many control characters", () => {
  assert.equal(decodeText(new Uint8Array([0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0x0d])), null);
  assert.equal(decodeText(utf8("{}\u0000")), null);
  assert.equal(decodeText(utf8("\u0001\u0002\u0003\u0004\u0005\u0006\u0007\u0008\u000e\u000f{}")), null);
  assert.equal(decodeText(utf8("{\t}\r\n")), "{\t}\r\n");
});

test("a file loads with its line breaks as LF and its name without the extension; over the backend's limit it does not", () => {
  const r = fileText(utf8('{\r\n  "top_n": 5\r\n}\r\n'), "60周线挖坑回升.json");
  assert.deepEqual(r, { ok: true, text: '{\n  "top_n": 5\n}\n', name: "60周线挖坑回升" });
  assert.equal(baseName("a.b.txt"), "a.b");
  assert.equal(baseName("noext"), "noext");
  assert.deepEqual(fileText(utf8("a".repeat(MAX_CODE + 1)), "big.txt"), { ok: false, why: "too_long", chars: MAX_CODE + 1 });
  assert.equal(fileText(utf8("a".repeat(MAX_CODE)), "ok.txt").ok, true);
  // Characters are code points (as the backend counts): an emoji is one.
  assert.equal(fileText(utf8("📈".repeat(MAX_CODE)), "emoji.txt").ok, true);
  assert.deepEqual(fileText(new Uint8Array(MAX_CODE * 4 + 5), "huge.bin"), { ok: false, why: "too_long" });
  assert.deepEqual(fileText(new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0x00]), "photo.jpg"), { ok: false, why: "not_text" });
});

test("a file of several strategies (a JSON array, or an old .wqstrategy export) is not loaded: it says how many it holds", () => {
  assert.equal(strategiesIn('[{"top_n": 3}, {"name": "b", "strategy": {"top_n": 5}}]'), 2);
  assert.equal(strategiesIn(' [ ]'), 0);
  assert.equal(strategiesIn(JSON.stringify({ format: 1, id: "s-1", name: "动量", versions: [{ note: "", strategy: { top_n: 3 } }, { note: "", strategy: { top_n: 5 } }] })), 1);
  // One strategy, or text that is not JSON (its errors are shown in the code window): loaded as it is.
  assert.equal(strategiesIn('{"top_n": 5}'), null);
  assert.equal(strategiesIn('{"format": 1, "top_n": 5}'), null);
  assert.equal(strategiesIn('[{"top_n": 5},]'), null);
  assert.equal(strategiesIn("```json\n{}\n```"), null);
  assert.deepEqual(fileText(utf8('[{"top_n": 3}, {"top_n": 5}]'), "两个.json"), { ok: false, why: "many", count: 2 });
  assert.deepEqual(fileText(utf8(JSON.stringify({ format: 1, id: "s-1", name: "动量", versions: [{ note: "", strategy: {} }] })), "动量.wqstrategy"), { ok: false, why: "many", count: 1 });
});
