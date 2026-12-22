// Run with `npm test`. gen-types.mjs takes the models of both contracts: the app's definition of a service model may only
// add optional fields, and answer null in a field.
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { test } from "node:test";
import { mergedModels, type Model } from "../../scripts/app-models.mjs";

const model = (properties: Record<string, unknown>, required: string[]) => ({ type: "object", title: "M", properties, required });
const service = { M: model({ a: { type: "string" }, b: { type: "integer" } }, ["a", "b"]) };
const differently = /^Error: M: the App contract and the service snapshot define it differently$/;
const refused = (app: Model) => assert.throws(() => mergedModels(service, { M: app }), differently);

test("a service model with an optional field more is the app's", () => {
  const app = { M: model({ a: { type: "string" }, extra: { type: "array" }, b: { type: "integer" } }, ["a", "b"]) };
  assert.deepEqual(mergedModels(service, app), app);
});

test("a model only the app has is added, the service's own stay", () => {
  const own = { Own: model({}, []) };
  assert.deepEqual(mergedModels(service, own), { ...service, ...own });
});

test("a required field more is refused", () => {
  refused(model({ a: { type: "string" }, b: { type: "integer" }, extra: { type: "array" } }, ["a", "b", "extra"]));
});

test("a field of another type is refused", () => {
  refused(model({ a: { type: "string" }, b: { type: "string" } }, ["a", "b"]));
});

test("a field that is null in the app's answers is the app's", () => {
  const app = { M: model({ a: { type: "string" }, b: { anyOf: [{ type: "integer" }, { type: "null" }] } }, ["a", "b"]) };
  assert.deepEqual(mergedModels(service, app), app);
});

test("null beside another type, or another type beside null, is refused", () => {
  for (const anyOf of [[{ type: "string" }, { type: "null" }], [{ type: "integer" }, { type: "string" }], [{ type: "integer" }, { type: "string" }, { type: "null" }]])
    refused(model({ a: { type: "string" }, b: { anyOf } }, ["a", "b"]));
  refused(model({ a: { type: "string" }, b: { anyOf: [{ type: "integer" }, { type: "null" }], description: "another" } }, ["a", "b"]));
});

test("a field less is refused, required or not", () => {
  refused(model({ a: { type: "string" } }, ["a"]));
  refused(model({ a: { type: "string" } }, ["a", "b"]));
});

test("a field that is required in one only is refused", () => {
  refused(model({ a: { type: "string" }, b: { type: "integer" } }, ["a"]));
});

test("another description is refused", () => {
  refused({ ...service.M, description: "another" });
});

test("the two contracts in the repository fit", () => {
  const models = (file: string) => JSON.parse(readFileSync(new URL(`../../contract/${file}`, import.meta.url), "utf8")).$defs;
  const merged = mergedModels(models("service-models.schema.json"), models("app-models.schema.json"));
  assert.ok(merged.DataStatus?.properties?.unreadable_versions);
  assert.ok(JSON.stringify(merged.SettingsOut?.properties?.keep_versions).includes('{"type":"null"}'));
});
