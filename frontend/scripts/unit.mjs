// `npm test`: every src/**/*.test.ts, in Node. The files are listed here, not by a pattern: `node --test` passes when its
// pattern matches nothing, and takes a file without a test for one test that passed. Both fail here.
import { readdirSync } from "node:fs";
import { join, relative } from "node:path";
import { run } from "node:test";
import { spec } from "node:test/reporters";
import { fileURLToPath } from "node:url";

const root = fileURLToPath(new URL("..", import.meta.url));
const files = readdirSync(join(root, "src"), { recursive: true })
  .filter((f) => f.endsWith(".test.ts"))
  .map((f) => join(root, "src", f))
  .sort();
/** How many tests each file ran; a file reports itself too, under its own path. */
const ran = new Map(files.map((f) => [f, 0]));
let failed = 0;

const events = files.length ? run({ files, concurrency: true }) : null;
events?.on("test:pass", (t) => count(t));
events?.on("test:fail", (t) => {
  failed++;
  count(t);
});
function count(t) {
  if (ran.has(t.file) && t.name !== t.file && t.name !== relative(process.cwd(), t.file)) ran.set(t.file, ran.get(t.file) + 1);
}
if (events) for await (const text of events.compose(spec)) process.stdout.write(text);

const total = [...ran.values()].reduce((a, b) => a + b, 0);
const empty = files.filter((f) => ran.get(f) === 0).map((f) => relative(root, f));
console.log(`Unit tests: ${total} in ${files.length} files, ${failed} failed.`);
if (empty.length) console.error(`No test ran in: ${empty.join(", ")}`);
if (!total || empty.length || failed) process.exitCode = 1;
