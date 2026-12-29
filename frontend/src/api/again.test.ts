// Run with `npm test`. What is read again after a change: also a first read that is still under way.
import assert from "node:assert/strict";
import { test } from "node:test";
import { QueryClient, QueryObserver } from "@tanstack/react-query";
import { askAgain } from "./again.ts";

/** A query on a page, its reads answered by the test; asked: each read's answer and whether it was given up. */
function shown(client: QueryClient, key: string) {
  const asked: { answer: (text: string) => void; signal: AbortSignal }[] = [];
  const observer = new QueryObserver<string>(client, {
    queryKey: [key],
    queryFn: ({ signal }) => new Promise((ok) => asked.push({ answer: ok, signal })),
    retry: false,
  });
  const leave = observer.subscribe(() => undefined);
  return { asked, now: () => observer.getCurrentResult(), leave };
}
const settle = () => new Promise((ok) => setTimeout(ok, 5));

test("a first read under way is given up and asked anew: what it was answered before the change is not shown", async () => {
  const client = new QueryClient();
  const check = shown(client, "strategy_validate");
  const other = shown(client, "labels");
  await settle();
  const done = askAgain(client, { queryKey: ["strategy_validate"] });
  await settle();
  assert.deepEqual([check.asked.length, check.asked[0]!.signal.aborted, other.asked.length], [2, true, 1]);
  check.asked[0]!.answer("before");
  await settle();
  assert.deepEqual([check.now().data, check.now().isError], [undefined, false]);
  check.asked[1]!.answer("after");
  await done;
  assert.equal(check.now().data, "after");
  check.leave();
  other.leave();
  client.clear();
});

test("what was read already is shown until it is read again; of all, only what is chosen", async () => {
  const client = new QueryClient();
  const list = shown(client, "strategy_list");
  const result = shown(client, "jobs_result");
  await settle();
  for (const q of [list, result]) q.asked[0]!.answer("first");
  await settle();
  const done = askAgain(client, { predicate: (q) => q.queryKey[0] !== "jobs_result" });
  await settle();
  assert.deepEqual([list.asked.length, result.asked.length, list.now().data], [2, 1, "first"]);
  list.asked[1]!.answer("second");
  await done;
  assert.equal(list.now().data, "second");
  list.leave();
  result.leave();
  client.clear();
});
