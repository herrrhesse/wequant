import assert from "node:assert/strict";
import { beforeEach, test } from "node:test";
import type { StrategySpec } from "../api/types.gen";
import { changedDrafts, changeDraft, draftOf, dropDraft, readPageDraft, writePageDraft, type PageDraft } from "./pageDraft.ts";

const kept = new Map<string, string>();
globalThis.localStorage = {
  getItem: (k: string) => kept.get(k) ?? null,
  setItem: (k: string, v: string) => void kept.set(k, v),
  removeItem: (k: string) => void kept.delete(k),
} as unknown as Storage;
beforeEach(() => kept.clear());

const spec = (top_n: number) => ({ top_n, factors: [{ name: "a", expr: "close" }] }) as unknown as StrategySpec;
const draft = (id: string | null, top_n: number, dirty?: boolean): PageDraft => ({ id, name: id ?? "新策略", spec: spec(top_n), ...(dirty === undefined ? {} : { dirty }) });

test("what was changed in a strategy stays while others are opened, and is gone once saved", () => {
  writePageDraft(draft("s-1", 5, true));
  writePageDraft(draft("s-2", 10, false));
  writePageDraft(draft(null, 20));
  writePageDraft(draft("s-3", 30, false));
  assert.deepEqual(changedDrafts(), ["s-1", null]);
  assert.equal(readPageDraft()?.id, "s-3");
  assert.equal(draftOf("s-1")?.spec.top_n, 5);
  assert.equal(draftOf("s-2"), null); // as it is saved: nothing to keep
  // Opened again it is the open one, once.
  writePageDraft(draft("s-1", 6, true));
  assert.deepEqual(changedDrafts(), ["s-1", null]);
  assert.equal(draftOf("s-1")?.spec.top_n, 6);
  dropDraft("s-1");
  dropDraft(null);
  assert.deepEqual(changedDrafts(), []);
  assert.equal(readPageDraft(), null);
});

test("a draft saved after another strategy was opened changes where it is kept", () => {
  writePageDraft(draft(null, 5));
  writePageDraft(draft("s-2", 10, true));
  changeDraft(null, (d) => ({ ...d, id: "s-9" }));
  assert.deepEqual(changedDrafts(), ["s-2", "s-9"]);
  assert.equal(readPageDraft()?.id, "s-2");
  changeDraft("s-9", () => null);
  assert.deepEqual(changedDrafts(), ["s-2"]);
});

test("the last twenty are kept", () => {
  for (let i = 0; i <= 25; i++) writePageDraft(draft(`s-${i}`, 5, true));
  assert.equal(changedDrafts().length, 21);
  assert.equal(draftOf("s-4"), null);
  assert.equal(draftOf("s-5")?.id, "s-5");
});
