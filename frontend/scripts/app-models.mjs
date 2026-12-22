// The models of both contracts in one: the service snapshot's, then the desktop app's own.
// The app may define a service model again only to add optional fields, which it alone answers: without them the two
// definitions are the same, and none of them is required. The app's definition is the one kept.
import { isDeepStrictEqual } from "node:util";

export function mergedModels(service, app) {
  for (const [name, model] of Object.entries(app))
    if (name in service && !onlyAddsOptionalFields(service[name], model))
      throw new Error(`${name}: the App contract and the service snapshot define it differently`);
  return { ...service, ...app };
}

function onlyAddsOptionalFields(service, app) {
  const known = service.properties ?? {};
  const shared = Object.entries(app.properties ?? {}).filter(([field]) => field in known);
  const without = "properties" in app ? { ...app, properties: Object.fromEntries(shared) } : app;
  return isDeepStrictEqual(without, service); // "required" is compared too, so no added field is in it
}
