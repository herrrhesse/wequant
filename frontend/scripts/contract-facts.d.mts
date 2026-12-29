/** What src/api/contract.gen.ts carries of the backend's schema snapshot. */
export interface ContractFacts {
  MODEL_DEFAULTS: Record<string, Record<string, unknown>>;
  AVAILABLE_OPERATIONS: string[];
  PANEL_FIELDS: string[];
  POOL_INDEX_CODES: string[];
}
export function contractFacts(schema: object): ContractFacts;
/** The source of src/api/contract.gen.ts; from: the snapshot's path, for its first line. */
export function contractModule(schema: object, from: string): string;
