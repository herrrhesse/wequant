// An App of a test's own, for the tests that really update or build: a bridge to a `wq` with a
// settings file of its own (the jobs' records are beside it), and `wq fake-baostock` on this computer, which stands in
// for BaoStock with a made-up market. Everything is in a folder of the test's (WQ_E2E_SCRATCH).
// These jobs really download, so nothing of theirs may reach BaoStock: scripts/e2e.mjs runs no test with a wq that could
// (`wq source-check`), an App opens here with an address on this computer or, said so, with none, and a wq given none
// refuses to connect (build-rust.spec.ts and update-rust.spec.ts each start a job that way).
import { spawn } from "node:child_process";
import { mkdirSync, writeFileSync } from "node:fs";
import { connect, createServer, type AddressInfo, type Socket } from "node:net";
import { join, resolve } from "node:path";
import { createInterface } from "node:readline";
import { bridge } from "../scripts/wq-bridge.mjs";

const env = (name: string) => process.env[name] ?? "";

/** A folder for one test. */
export function ownFolder(name: string): string {
  const own = join(env("WQ_E2E_SCRATCH"), name);
  mkdirSync(own, { recursive: true });
  return own;
}

/** The stand-in for BaoStock (`wq fake-baostock` with these arguments): its address, and how to end it. */
export async function standIn(...args: string[]) {
  const child = spawn(env("WQ_RUST_WQ"), ["fake-baostock", ...args], { stdio: ["pipe", "pipe", "inherit"] });
  const ended = new Promise((done) => child.once("close", done));
  const address = await new Promise<string>((ok, fail) => {
    createInterface({ input: child.stdout }).once("line", ok);
    child.once("close", (code) => fail(new Error(`wq fake-baostock ended (${code})`)));
  });
  return {
    address,
    end: () => {
      child.stdin.end();
      return ended;
    },
  };
}

/** A line to the stand-in, to open the App with in its place: what the App asks once it says all of `words` gets no
 * further, nor what it asks after that, until go; without words nothing is held. cut: whatever is open breaks off and no
 * one gets through any more, until mend. */
export async function heldLine(source: string, ...words: string[]) {
  const [host, port] = source.split(":") as [string, string];
  const open = new Set<Socket>();
  const kept: (() => void)[] = [];
  let held = false;
  let free = false;
  let whole = true;
  const server = createServer((app) => {
    if (!whole) return app.destroy();
    const market = connect(Number(port), host);
    for (const [one, other] of [[app, market], [market, app]] as const) {
      open.add(one);
      one.on("error", () => other.destroy());
      one.on("close", () => (open.delete(one), other.destroy()));
    }
    market.on("data", (answer) => app.write(answer));
    app.on("data", (question) => {
      held ||= !free && words.length > 0 && words.every((word) => question.includes(word));
      if (held) kept.push(() => market.writable && market.write(question));
      else market.write(question);
    });
  }).listen(0, "127.0.0.1");
  await new Promise((ok) => server.once("listening", ok));
  return {
    address: `127.0.0.1:${(server.address() as AddressInfo).port}`,
    go: () => {
      held = false;
      free = true;
      for (const send of kept.splice(0)) send();
    },
    cut: () => {
      whole = false;
      for (const socket of open) socket.destroy();
    },
    mend: () => {
      whole = true;
    },
    end: () => {
      for (const socket of open) socket.destroy();
      return new Promise((ok) => server.close(ok));
    },
  };
}

/** From now on it is this time for the Apps with this clock, open or not: "2026-01-05T11:00:00+00:00". */
export const setClock = (clock: string, time: string) => writeFileSync(clock, time);

/** Where wq is slowed, it runs this long at a time at most, or until it has written so many bytes, and then stands still
 * for a while (ms). */
const [MOMENT, PIECE, STILL] = [50, 1024 ** 2, 100];

/** Opens the App: its address, and how to close it, which stops its jobs first; kill ends it at once, as a power cut
 * does. slow lets wq run a moment at a time only, and no more once what it writes has the size `until`, so that a test
 * finds a job halfway however fast the computer is; closed then, wq goes on slowly to its end. Not on Windows, which has
 * no such signals.
 * home: the data folder its settings name, where they have none yet; source: the stand-in's address, null for a wq
 * that is told of none; clock: a file with the time it is for the App (setClock), the computer's without. */
export async function openApp(own: string, { home, source, clock }: { home?: string; source: string | null; clock?: string }) {
  if (source !== null && !/^127\.0\.0\.1:\d+$/.test(source)) throw new Error(`no stand-in for BaoStock on this computer: '${source}'`);
  process.env.WEQUANT_HOME = ""; // else it comes before the settings
  const settings = join(own, "settings.json");
  if (home) writeFileSync(settings, JSON.stringify({ home }));
  const free = createServer().listen(0, "127.0.0.1");
  await new Promise((ok) => free.once("listening", ok));
  const { port } = free.address() as AddressInfo; // the bridge names it in the hosts it answers
  await new Promise((ok) => free.close(ok));
  const extra = ["--settings", settings, ...(source === null ? [] : ["--baostock", source]), ...(clock ? ["--clock", clock] : [])];
  const server = bridge({ wq: env("WQ_RUST_WQ"), exports: home, imports: join(own, "uploads"), dist: resolve("dist"), port, extra }).listen(port, "127.0.0.1");
  await new Promise((ok) => server.once("listening", ok));
  let written: (() => number) | null = null;
  /** Resolves once wq stands still for good; size: of what it writes. */
  const slow = (size = written ?? (() => 0), until = Infinity) => {
    written = size;
    clearTimeout(next);
    return new Promise<void>((ok) => {
      const turn = () => {
        if (!server.kill("SIGSTOP")) return; // it has ended
        const before = size();
        if (before >= until) return ok();
        next = setTimeout(() => {
          const end = performance.now() + MOMENT;
          server.kill("SIGCONT");
          while (performance.now() < end && size() < before + PIECE); // nothing else here can make it longer
          turn();
        }, STILL);
      };
      turn();
    });
  };
  let next: ReturnType<typeof setTimeout> | undefined;
  let closed: Promise<unknown> | null = null;
  const close = () => {
    if (written) void slow();
    closed ??= new Promise((ok) => {
      server.once("wq-ended", ok);
      server.close();
      server.closeAllConnections();
    });
    return closed;
  };
  const kill = () => {
    server.kill();
    return close();
  };
  return { url: `http://127.0.0.1:${port}/`, close, kill, slow };
}
