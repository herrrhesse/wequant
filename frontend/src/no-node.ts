// The pages run in a browser: Node's types must not reach their code, or process, Buffer and node:fs would pass the type
// check there. What runs in Node (the tests here and in e2e/, playwright.config.ts, vite.config.ts) is checked by
// e2e/tsconfig.json for that reason: vite's own types bring Node's along. Should they reach the pages again, the line
// below is no error any more, and the type check fails here. Nothing imports this file.
// @ts-expect-error There is no process in a browser.
export type NoNode = typeof process;
