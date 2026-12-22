import assert from "node:assert/strict";
import { test } from "node:test";
import { nameToCopy, nameToSave, shownName } from "./savedName.ts";

test("an id in place of a name that cannot be read is shown, never saved, and gives way to the name once that reads", () => {
  const unread = { id: "s-1", name: "s-1" };
  const read = { id: "s-1", name: "我的动量" };
  assert.equal(shownName("s-1", unread), "s-1");
  assert.equal(nameToSave("s-1", unread), null);
  assert.equal(shownName("s-1", read), "我的动量");
  assert.equal(nameToSave("s-1", read), null);
});

test("a name that was typed, and a new strategy's, are shown and saved as they are", () => {
  assert.equal(shownName("新名字", { id: "s-1", name: "s-1" }), "新名字");
  assert.equal(nameToSave("新名字", { id: "s-1", name: "s-1" }), "新名字");
  assert.equal(nameToSave("我的动量", { id: "s-1", name: "我的动量" }), "我的动量");
  assert.equal(shownName("s-1", null), "s-1");
  assert.equal(nameToSave("s-1", null), "s-1");
});

test("a copy is named after the strategy, never after the id that stands in for its name", () => {
  assert.equal(nameToCopy("我的动量", "s-1", "新策略"), "我的动量");
  assert.equal(nameToCopy("s-1", "s-1", "新策略"), "新策略");
  assert.equal(nameToCopy("草稿", null, "新策略"), "草稿");
});
