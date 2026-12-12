// Run with `npm test`.
import assert from "node:assert/strict";
import { test } from "node:test";
import { enterEdit, formatJson, layMarks, rangeOf, tabEdit, type TextEdit } from "./json.ts";

const apply = (text: string, e: TextEdit | null) => (e ? text.slice(0, e.from) + e.insert + text.slice(e.to) : text);

test("formatJson: two spaces a level, keys and values as written", () => {
  const r = formatJson('{"top_n":5,"filters":[{"expr":{"text":"N:=9;\\nXG: K>D;","period":"week"}}],"x":{},"y":[]}');
  assert.deepEqual(r, {
    ok: true,
    text: [
      "{",
      '  "top_n": 5,',
      '  "filters": [',
      "    {",
      '      "expr": {',
      '        "text": "N:=9;\\nXG: K>D;",',
      '        "period": "week"',
      "      }",
      "    }",
      "  ],",
      '  "x": {},',
      '  "y": []',
      "}",
    ].join("\n"),
  });
});

test("formatJson: strings and numbers are not re-encoded", () => {
  const src = '{"a":"\\u4e2d\\/\\"","b":1.50,"c":1E+2,"d":-0}';
  const r = formatJson(src);
  assert.ok(r.ok);
  assert.ok(r.text.includes('"a": "\\u4e2d\\/\\""'));
  assert.ok(r.text.includes('"b": 1.50'));
  assert.ok(r.text.includes('"c": 1E+2'));
  assert.ok(r.text.includes('"d": -0'));
});

test("formatJson: a repeated key stays (the backend reports it)", () => {
  const r = formatJson('{"top_n":5,"top_n":6}');
  assert.deepEqual(r, { ok: true, text: '{\n  "top_n": 5,\n  "top_n": 6\n}' });
});

test("formatJson: a short list of plain values on one line, a long one a value a line", () => {
  const short = formatJson('{"stocks":["000001","600000"],"tree":["GT",["MA","close",5],1]}');
  assert.ok(short.ok);
  assert.ok(short.text.includes('"stocks": ["000001", "600000"]'));
  assert.ok(short.text.includes('"tree": [\n    "GT",\n    ["MA", "close", 5],\n    1\n  ]'));
  const codes = Array.from({ length: 20 }, (_, i) => `"${String(600000 + i)}"`).join(",");
  const long = formatJson(`{"stocks":[${codes}]}`);
  assert.ok(long.ok);
  assert.equal(long.text.split("\n").length, 20 + 4);
});

test("formatJson: keeps a final line break, and chinese and emoji", () => {
  const r = formatJson('{"name":"周线 KDJ 📈"}\n');
  assert.deepEqual(r, { ok: true, text: '{\n  "name": "周线 KDJ 📈"\n}\n' });
});

test("formatJson: not JSON, not changed: where it stops", () => {
  const cases: [string, string][] = [
    ['{"a":1,}', "}"],
    ['{"a"：1}', "："],
    ['```json\n{"a":1}\n```', "`"],
    ["{'a':1}", "'"],
    ['{"a":NaN}', "N"],
    ['{"a":1 // x\n}', "/"],
    ["{a:1}", "a"],
    ['{"a":[1,2}', "}"],
    ['{"a":1} {}', "{"],
  ];
  for (const [src, at] of cases) {
    const r = formatJson(src);
    assert.equal(r.ok, false, src);
    if (!r.ok) assert.equal(src[r.at], at, src);
  }
  const open = formatJson('{"a":[1,2');
  assert.deepEqual(open, { ok: false, at: 9 });
  assert.equal(formatJson("").ok, false);
});

test("tabEdit: two spaces at the caret, or in place of a selection in a line", () => {
  const t = '{\n"a": 1\n}';
  assert.equal(apply(t, tabEdit(t, 2, 2, false)), '{\n  "a": 1\n}');
  const e = tabEdit(t, 3, 4, false)!;
  assert.deepEqual([e.selStart, e.selEnd], [5, 5]);
  assert.equal(apply(t, e), '{\n"  ": 1\n}');
});

test("tabEdit: selected lines move in and out together", () => {
  const t = '{\n"a": 1,\n"b": 2\n}';
  const inward = tabEdit(t, 2, 16, false)!;
  const moved = apply(t, inward);
  assert.equal(moved, '{\n  "a": 1,\n  "b": 2\n}');
  assert.equal(moved.slice(inward.selStart, inward.selEnd), '"a": 1,\n  "b": 2');
  const back = tabEdit(moved, inward.selStart, inward.selEnd, true)!;
  assert.equal(apply(moved, back), t);
  // A selection ending at a line's start leaves that line.
  const t2 = "a\nb\nc";
  assert.equal(apply(t2, tabEdit(t2, 0, 4, false)), "  a\n  b\nc");
});

test("tabEdit: shift on the caret's line takes up to two spaces, none: no change", () => {
  const t = '{\n   "a": 1\n}';
  assert.equal(apply(t, tabEdit(t, 6, 6, true)), '{\n "a": 1\n}');
  assert.equal(tabEdit("x", 0, 0, true), null);
});

test("enterEdit: the line's indent, two more after an opening bracket, a closing bracket to its own line", () => {
  const t = '{\n  "a": [';
  const e = enterEdit(t, t.length, t.length);
  assert.equal(apply(t, e), '{\n  "a": [\n    ');
  assert.equal(e.selStart, t.length + 5);
  const t2 = '  "a": {}';
  const e2 = enterEdit(t2, 8, 8);
  assert.equal(apply(t2, e2), '  "a": {\n    \n  }');
  assert.equal(e2.selStart, 8 + 1 + 4);
  const t3 = '  "a": 1,';
  assert.equal(apply(t3, enterEdit(t3, t3.length, t3.length)), '  "a": 1,\n  ');
});

test("rangeOf: line and column in UTF-16 units, end exclusive; at least one character", () => {
  const t = '{\n  "名📈": 1,\n  "top_m": 5\n}';
  const [a, b] = rangeOf(t, 3, 3, 3, 10);
  assert.equal(t.slice(a, b), '"top_m"');
  // After an emoji (two UTF-16 units) the column still lands on the character.
  const [c, d] = rangeOf(t, 2, 8, 2, 9);
  assert.equal(t.slice(c, d), ":");
  const [e, f] = rangeOf(t, 2, 3, null, null);
  assert.equal(t.slice(e, f), '"');
  // At a line's end: the character before.
  const [g, h] = rangeOf(t, 2, 99, null, null);
  assert.equal(t.slice(g, h), ",");
});

test("layMarks: in order, no overlap, the first over a place keeps it", () => {
  const m = layMarks([
    { from: 5, to: 9, k: "b" },
    { from: 0, to: 6, k: "a" },
    { from: 2, to: 3, k: "c" },
    { from: 9, to: 9, k: "empty" },
  ]);
  assert.deepEqual(
    m.map((x) => [x.from, x.to, x.k]),
    [
      [0, 6, "a"],
      [6, 9, "b"],
    ],
  );
});
