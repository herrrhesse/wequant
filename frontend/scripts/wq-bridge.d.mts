import type { Server } from "node:http";

/** cfg: the wq binary, the data root, the built pages, the port, and more flags for `wq op`. */
export function bridge(cfg: { wq: string; home?: string; dist: string; port: number; extra: string[] }): Server;
