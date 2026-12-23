import type { Server } from "node:http";

/** cfg: the wq binary (the unit tests': a program and its first arguments), the data root, the built pages, the port, and more flags for `wq serve-stdin`. Closing the server
 * closes wq's stdin. */
export function bridge(cfg: { wq: string | string[]; home?: string; dist: string; port: number; extra: string[] }): Server;
