import type { Server } from "node:http";

/** cfg: the wq binary (the unit tests': a program and its first arguments), the data root (or exports, the one whose exports are downloaded), the folder uploads are kept in (none: not_ported), the built pages, the port, and more flags for `wq serve-stdin`. Closing the server
 * closes wq's stdin, as closing the window does in the App; wq then stops its jobs, and the server emits "wq-ended" once
 * it is gone. kill ends wq as a power cut does, with no time to stop anything, or sends it another signal; false: it is gone. */
export function bridge(cfg: { wq: string | string[]; home?: string; exports?: string; imports?: string; dist: string; port: number; extra: string[] }): Server & { kill: (signal?: NodeJS.Signals) => boolean };
