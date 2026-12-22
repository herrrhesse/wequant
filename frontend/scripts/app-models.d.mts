/** A model's JSON schema, as far as the merge reads it. */
export interface Model {
  properties?: Record<string, unknown>;
  required?: string[];
  [keyword: string]: unknown;
}
/** The service's models with the app's own; throws where the app changes one other than by optional fields. */
export function mergedModels(service: Record<string, Model>, app: Record<string, Model>): Record<string, Model>;
