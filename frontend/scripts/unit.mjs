// `npm test`: every src/**/*.test.ts, in Node. The files are listed here, not by a pattern: `node --test` passes when its
// pattern matches nothing, and takes a file without a test for one test that passed. Both fail here. A file that does not
// end is stopped, and the test it hung in named; a program a test left running does not keep its file from ending.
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
/** The tests of each file that began and have not ended. */
const open = new Map(files.map((f) => [f, new Set()]));
const FILE_MAX = 60_000; // ms; all of them take a few seconds
let failed = 0;

const events = files.length ? run({ files, concurrency: true, timeout: FILE_MAX, execArgv: ["--test-force-exit"] }) : null;
events?.on("test:dequeue", (t) => {
  if (isTest(t)) open.get(t.file).add(t.name);
});
events?.on("test:pass", (t) => count(t));
events?.on("test:fail", (t) => {
  failed++;
  count(t);
});
function isTest(t) {
  return ran.has(t.file) && t.name !== t.file && t.name !== relative(process.cwd(), t.file);
}
function count(t) {
  if (!isTest(t)) return;
  ran.set(t.file, ran.get(t.file) + 1);
  open.get(t.file).delete(t.name);
}
if (events) for await (const text of events.compose(spec)) process.stdout.write(text);

const total = [...ran.values()].reduce((a, b) => a + b, 0);
const empty = files.filter((f) => ran.get(f) === 0).map((f) => relative(root, f));
console.log(`Unit tests: ${total} in ${files.length} files, ${failed} failed.`);
for (const [file, names] of open) for (const name of names) console.error(`Did not end within ${FILE_MAX / 1000} s: ${relative(root, file)}: ${name}`);
if (empty.length) console.error(`No test ran in: ${empty.join(", ")}`);
if (!total || empty.length || failed) process.exitCode = 1;
