import assert from "node:assert/strict";
import { test } from "node:test";
import type { StrategySpec } from "../api/types.gen";
import { draftAfterSave } from "./draftAfterSave.ts";
import type { PageDraft } from "./pageDraft";

const spec = { factors: [], top_n: 5 } as unknown as StrategySpec;
const other = { ...spec, top_n: 9 };
const form = (id: string | null, name: string, s = spec): PageDraft => ({ id, name, spec: s, errors: 0 });
const text = (id: string | null, name: string, code: string): PageDraft => ({ id, name, spec, code });

test("a draft that is what was saved goes", () => {
  const a = { id: "s-1", name: "甲" };
  assert.equal(draftAfterSave(form("s-1", "甲"), a, { strategy: spec }, a), null);
  assert.equal(draftAfterSave(text("s-1", "甲", "{}"), a, { code: "{}" }, a), null);
  assert.equal(draftAfterSave(form(null, "甲"), { id: null, name: "甲" }, { strategy: spec }, a), null);
  assert.equal(draftAfterSave(null, a, { strategy: spec }, a), null);
});

test("what was typed while the save ran, settings, text or name, stays as the draft of the strategy that opens", () => {
  const from = { id: null, name: "甲" };
  const to = { id: "s-2", name: "甲（副本）" };
  assert.deepEqual(draftAfterSave(form(null, "甲", other), from, { strategy: spec }, to), { id: "s-2", name: "甲（副本）", spec: other, errors: 0 });
  assert.deepEqual(draftAfterSave(form(null, "乙"), from, { strategy: spec }, to), { id: "s-2", name: "乙", spec, errors: 0 });
  assert.deepEqual(draftAfterSave(text(null, "甲", "{ }"), from, { code: "{}" }, to), { id: "s-2", name: "甲（副本）", spec, code: "{ }" });
  assert.deepEqual(draftAfterSave(text(null, "乙", "{}"), from, { code: "{}" }, to), { id: "s-2", name: "乙", spec, code: "{}" });
});

test("the draft of another strategy, opened while the save ran, stays its own", () => {
  const from = { id: "s-1", name: "甲" };
  assert.deepEqual(draftAfterSave(form("s-3", "丙"), from, { strategy: spec }, { id: "s-2", name: "甲（副本）" }), { id: "s-3", name: "丙", spec, errors: 0 });
});
