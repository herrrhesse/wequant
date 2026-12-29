// Run with `npm test`. contract.gen.ts carries what the page reads from the app's schema: it must be regenerated
// (npm run gen:types) whenever the schema changes, or this fails.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { modelDefaults } from "../../scripts/contract-facts.mjs";
import { MODEL_DEFAULTS } from "./contract.gen.ts";

test("contract.gen.ts agrees with the app's schema (run npm run gen:types after it changes), and has the defaults of a backtest", () => {
  const schema = JSON.parse(readFileSync(new URL("../../contract/app-models.schema.json", import.meta.url), "utf8"));
  assert.deepEqual(MODEL_DEFAULTS, modelDefaults(schema));
  assert.ok(Object.keys(MODEL_DEFAULTS.BacktestRequest ?? {}).length > 0);
});
