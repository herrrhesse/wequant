import assert from "node:assert/strict";
import { test } from "node:test";
import { libraryHas } from "./savedAs.ts";

const library = [
  { id: "s-1", name: "accept-code-s-1d926f48", current_n: 2 },
  { id: "s-2", name: "走查-728242", current_n: 1 },
  { id: "s-3", name: "动量", current_n: 5 },
];

test("库里已经有 names each strategy once: its current version alone is its name, else every version matched in order", () => {
  assert.deepEqual(
    libraryHas(
      [
        { id: "s-1", n: 1 },
        { id: "s-1", n: 2 },
        { id: "s-2", n: 1 },
      ],
      library,
    ),
    ["accept-code-s-1d926f48（第 1、2 版）", "走查-728242"],
  );
  assert.deepEqual(
    libraryHas(
      [
        { id: "s-3", n: 3 },
        { id: "s-3", n: 1 },
        { id: "s-3", n: 3 },
      ],
      library,
    ),
    ["动量（第 1、3 版）"],
  );
  assert.deepEqual(libraryHas([{ id: "s-3", n: 5 }], library), ["动量"]);
  assert.deepEqual(
    libraryHas(
      [
        { id: "s-9", n: 1 },
        { id: "s-2", n: 1 },
      ],
      library,
    ),
    ["走查-728242"],
  );
  assert.deepEqual(libraryHas([], library), []);
});
