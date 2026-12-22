// Run with `npm test`. The page's own words carry no internal references: no decision numbers (D3, D15) and no plan
// steps (S4.6, F9.1). Those belong in comments and notes, not in what the user reads. Every source line with Chinese
// text in it is checked, comments left out.
import assert from "node:assert/strict";
import { readdirSync, readFileSync, statSync } from "node:fs";
import { join } from "node:path";
import { test } from "node:test";
import { fileURLToPath } from "node:url";

const SRC = fileURLToPath(new URL("..", import.meta.url));

function sources(dir: string): string[] {
  return readdirSync(dir).flatMap((name) => {
    const path = join(dir, name);
    if (statSync(path).isDirectory()) return sources(path);
    return /\.tsx?$/.test(name) && !/\.(gen|test)\.ts$/.test(name) ? [path] : [];
  });
}

/** The line without its comment: a `//` after the code, or the whole line inside a block comment. */
const code = (line: string) => (/^\s*(\/\/|\*|\/\*)/.test(line) ? "" : line.replace(/(^|\s)\/\/.*$/, ""));

const CJK = /[一-鿿]/;
const DECISION = /(?<![\w.])D\d{1,2}(?![\w.])/;
const STEP = /(?<![\w.])[SF]\d{1,2}\.\d+(?![\w.])/;

test("no decision numbers or plan steps in the page's text", () => {
  const found: string[] = [];
  for (const file of sources(SRC)) {
    readFileSync(file, "utf8")
      .split("\n")
      .forEach((line, i) => {
        const text = code(line);
        if (CJK.test(text) && (DECISION.test(text) || STEP.test(text))) found.push(`${file.slice(SRC.length)}:${i + 1}: ${text.trim().slice(0, 80)}`);
      });
  }
  assert.deepEqual(found, []);
});

test("the check itself finds them", () => {
  assert.ok(DECISION.test("复权因子作用在持仓上（D3）"));
  assert.ok(DECISION.test("内容不变不生成新版本（D16）"));
  assert.ok(STEP.test("S4.6 提供"));
  assert.ok(!DECISION.test("MA5 均线") && !DECISION.test("3D 图") && !STEP.test("v1.2 版本"));
  assert.equal(code("  // 说明（D3）"), "");
  assert.equal(code('  title: "持仓", // D3'), '  title: "持仓",');
});
