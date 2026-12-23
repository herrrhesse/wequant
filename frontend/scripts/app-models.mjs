// The models of both contracts in one: the service snapshot's, then the desktop app's own.
// The app may define a service model again only to add optional fields, which it alone answers, and to answer null in a
// field: without either the two definitions are the same, and no added field is required. The app's definition is the
// one kept.
import { isDeepStrictEqual } from "node:util";

export function mergedModels(service, app) {
  for (const [name, model] of Object.entries(app))
    if (name in service && !onlyAddsOptionalFieldsOrNull(service[name], model))
      throw new Error(`${name}: the App contract and the service snapshot define it differently`);
  return { ...service, ...app };
}

function onlyAddsOptionalFieldsOrNull(service, app) {
  const known = service.properties ?? {};
  const shared = Object.entries(app.properties ?? {})
    .filter(([field]) => field in known)
    .map(([field, schema]) => [field, isNullable(known[field], schema) ? known[field] : schema]);
  const without = "properties" in app ? { ...app, properties: Object.fromEntries(shared) } : app;
  return isDeepStrictEqual(without, service); // "required" is compared too, so no added field is in it
}

/** Whether the app's schema of a field is the service's with null beside its type. */
function isNullable(service, app) {
  const { anyOf, ...rest } = app;
  if (anyOf?.length !== 2 || !isDeepStrictEqual(anyOf[1], { type: "null" })) return false;
  return isDeepStrictEqual({ ...anyOf[0], ...rest }, service);
}
