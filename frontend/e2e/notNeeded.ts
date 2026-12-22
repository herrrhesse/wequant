// What a test does not need of the operations it calls: test("…", doesNotNeed("screen"), async ({ page }) => …). The
// strategy page asks for its preview whenever it opens, so e2e/ops.json lists `screen` for a test that only looks at
// the versions. Against the Rust version such a test runs, though it would be skipped for an operation that version
// does not compute yet. What it may do without is only the answer of not_ported to the operations it names, and the
// 422 Chrome logs for each: any other error of theirs, and not_ported from any other operation, fails it (fixtures.ts).
// Once an operation is ported the name says nothing: the answer is a real one, and the test holds with it.
import type { TestDetails } from "@playwright/test";
import type { Operation } from "../src/api/operations.gen.ts";

/** What fixtures.ts counts as an operation: also the routes beside them. */
export type Called = Operation | "@job_events" | "@download" | "@upload";

const TYPE = "does not need";

/** The details of a test that holds without the answers of these operations, which the page or the test asks for. */
export const doesNotNeed = (...ops: [Called, ...Called[]]): TestDetails => ({ annotation: { type: TYPE, description: ops.join(" ") } });

/** The operations a test named with doesNotNeed that are not ported yet. */
export function notNeeded(annotations: readonly { type: string; description?: string }[], ported: ReadonlySet<string>): string[] {
  return annotations.filter((a) => a.type === TYPE).flatMap((a) => (a.description ?? "").split(" ")).filter((op) => op && !ported.has(op));
}

/** Of the operations a test calls (e2e/ops.json), those the page has another way for in the Rust version, which will not
 * have them: what a folder holds, asked of fs_list, it then asks of folder_check (api/folders.ts). A test that opens the
 * folder browser (fs_places) needs fs_list itself: the desktop app has the system's dialog there. */
export function otherwise(called: readonly string[], ported: ReadonlySet<string>): string[] {
  return called.includes("fs_list") && !called.includes("fs_places") && !ported.has("fs_list") && ported.has("folder_check") ? ["fs_list"] : [];
}

/** A console error, and the operation of the request it is about, if any. */
export interface Logged {
  text: string;
  op: string | null;
}

/** The console errors left once each answer of not_ported to one of ops has taken the 422 Chrome logged for it.
 * answered: how many times each operation answered not_ported to the page. */
export function unexplained(errors: readonly Logged[], answered: ReadonlyMap<string, number>, ops: readonly string[]): string[] {
  const due = new Map(ops.map((op) => [op, answered.get(op) ?? 0]));
  const taken = ({ text, op }: Logged) => {
    const n = op !== null && /status of 422/.test(text) ? (due.get(op) ?? 0) : 0;
    if (op !== null && n > 0) due.set(op, n - 1);
    return n > 0;
  };
  return errors.filter((e) => !taken(e)).map((e) => e.text);
}
