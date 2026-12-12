import assert from "node:assert/strict";
import { test } from "node:test";
import { MAX_CODE, MAX_FILE, baseName, codeText, decodeText, fileText, wrapped } from "./codeFile.ts";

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

test("a file reads with its line breaks and its name without the extension; as code, line breaks are LF and the backend's limit holds", () => {
  const r = fileText(utf8('{\r\n  "top_n": 5\r\n}\r\n'), "60周线挖坑回升.json");
  assert.deepEqual(r, { ok: true, text: '{\r\n  "top_n": 5\r\n}\r\n', name: "60周线挖坑回升" });
  assert.deepEqual(codeText('{\r\n  "top_n": 5\r}\n'), { ok: true, text: '{\n  "top_n": 5\n}\n' });
  assert.equal(baseName("a.b.txt"), "a.b");
  assert.equal(baseName("noext"), "noext");
  assert.deepEqual(codeText("a".repeat(MAX_CODE + 1)), { ok: false, why: "too_long", chars: MAX_CODE + 1 });
  assert.equal(codeText("a".repeat(MAX_CODE)).ok, true);
  // Characters are code points (as the backend counts): an emoji is one.
  assert.equal(codeText("📈".repeat(MAX_CODE)).ok, true);
  assert.deepEqual(fileText(new Uint8Array(MAX_FILE + 1), "huge.bin"), { ok: false, why: "too_big" });
  assert.deepEqual(fileText(new Uint8Array([0xff, 0xd8, 0xff, 0xe0, 0x00]), "photo.jpg"), { ok: false, why: "not_text" });
});

test("arrays, old .wqstrategy exports and one wrapped strategy go to the backend's preview; one strategy object or non-JSON text loads as code", () => {
  assert.equal(wrapped('[{"top_n": 3}, {"name": "b", "strategy": {"top_n": 5}}]'), true);
  assert.equal(wrapped(" [ ]"), true);
  assert.equal(wrapped(JSON.stringify({ format: 1, id: "s-1", name: "动量", versions: [{ note: "", strategy: { top_n: 3 } }] })), true);
  assert.equal(wrapped('{"name": "动量", "strategy": {"top_n": 5}}'), true);
  assert.equal(wrapped('{"top_n": 5}'), false);
  assert.equal(wrapped('{"strategy": "动量"}'), false);
  assert.equal(wrapped('[{"top_n": 5},]'), false);
  assert.equal(wrapped("```json\n{}\n```"), false);
  assert.equal(wrapped("null"), false);
});
