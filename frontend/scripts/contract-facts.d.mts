/** Each model's fields with a default, of the app's schema. */
export function modelDefaults(schema: object): Record<string, Record<string, unknown>>;
/** The source of src/api/contract.gen.ts; from: the schema's path, for its first line. */
export function contractModule(schema: object, from: string): string;
