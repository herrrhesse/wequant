// The HTTP face of the Rust version, for the e2e tests (`npm run e2e`) and `npm run dev`: the pages and the tests speak
// HTTP to `wequant serve`; this answers them the same way from one `wq serve-stdin [--home <home>]`, which runs as long
// as the bridge, as the App does behind its window: a job goes on from one request to the next. It serves the built
// pages, answers GET /api/token, refuses what wequant/api/guard.py refuses (wrong Host, wrong or missing token, a write
// that is not JSON) and hands POST /api/<operation> to wq: the result with 200, or the ErrorBody with the status
// wequant/api/app.py gives its exit (STATUS there). GET /api/jobs/<id>/events is the job's changes as jobs_show tells
// them. A download is a file an export wrote into <home>/exports/, and needs the token as any other request. An upload
// (PUT /api/imports/<name>) is kept in the folder --imports names, no part of the data as wq has no place for one: the
// App's file dialog gives the path of a file that is there. Without that folder it answers not_ported.
// An answer of not_ported carries the header x-wq-not-ported (the operation, or the method and path). For tests and
// development only: no TLS, nothing cached.
//
//   node scripts/wq-bridge.mjs --wq <wq binary> [--home <dir>] [--exports <dir>] [--imports <dir>] --port <port> [--static <dist>] [-- <more wq flags>]
//   WEQUANT_TOKEN: the token (default: a new random one)
// Without --home, wq takes the data root as the App does: $WEQUANT_HOME, else the one the settings file names (pass
// --settings after --), else WeQuant in the home folder; the tests run it so, since a data root given with --home is
// one the pages do not let the user change. --exports then names the root whose exports are downloaded.
import { spawn } from "node:child_process";
import { randomBytes, timingSafeEqual } from "node:crypto";
import { createReadStream, existsSync, mkdirSync, realpathSync, statSync, writeFileSync } from "node:fs";
import { createServer } from "node:http";
import { basename, dirname, extname, resolve, sep } from "node:path";
import { createInterface } from "node:readline";
import { fileURLToPath } from "node:url";

/** HTTP status of each ErrorBody name, as wequant/api/app.py's STATUS. */
export const STATUS = { USAGE: 422, NOT_FOUND: 404, UNREACHABLE: 503, LOCKED: 409, INTERNAL: 500, INTERRUPTED: 499 };
const TYPES = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".css": "text/css", ".json": "application/json", ".svg": "image/svg+xml", ".png": "image/png", ".ico": "image/x-icon", ".woff2": "font/woff2", ".txt": "text/plain; charset=utf-8", ".md": "text/markdown; charset=utf-8" };
const OPERATION = /^\/api\/([a-z][a-z0-9_]*)$/;
const DOWNLOAD = /^\/api\/exports\/(.*)$/;
const UPLOAD = /^\/api\/imports\/([^/]+)$/;
const EVENTS = /^\/api\/jobs\/(\d+)\/events$/;
const FINAL = ["succeeded", "failed", "cancelled"];
/** How often a followed job is asked for, in ms. */
const TICK = 100;
/** How long a connection that is not used stays, in ms: longer than any test. Playwright's route.fetch and page.request
 * keep theirs for good, whatever the answer says; one that this end closes just as it is used again fails the test with
 * ECONNRESET. Node's own 5 seconds (and one more) are a usual pause in a test. */
const IDLE = 600_000;

/** An ErrorBody of one detail, as the guard's refusals and wq's own. */
export function errorBody(name, exit, code, message, hint = null) {
  return { name, exit, message, detail: [{ code, message, loc: [], path: null, position: null, hint }], complete: true };
}

const broken = (message) => ({ status: 500, body: errorBody("INTERNAL", 70, "bridge", message) });

/** wq's answer, its text and exit, as an HTTP answer. */
function answerOf(exit, text) {
  let body;
  try {
    body = JSON.parse(text);
  } catch {
    return broken(`wq answered no JSON (exit ${exit}): ${text.slice(0, 200)}`);
  }
  if (exit === 0) return { status: 200, body };
  return { status: STATUS[body?.name] ?? 500, body };
}

function parseArgs(argv) {
  const at = argv.indexOf("--");
  const own = at < 0 ? argv : argv.slice(0, at);
  const extra = at < 0 ? [] : argv.slice(at + 1);
  const get = (flag) => {
    const i = own.indexOf(flag);
    return i < 0 ? undefined : own[i + 1];
  };
  return { wq: get("--wq"), home: get("--home"), exports: get("--exports"), imports: get("--imports"), port: Number(get("--port")), dist: get("--static"), extra };
}

/** `wq serve-stdin`: ask(name, request, res) resolves to the HTTP answer of an operation, whichever is answered first; wq
 * is told when the page closes res before that, as the App is when its page does not wait for an answer any more;
 * close() is the App's window closing, after which wq stops its jobs and ends; kill() is a power cut, or sends wq another
 * signal, and is false once there is no wq. Once wq has ended,
 * every question not answered, and every later one, is answered 500 with how it ended. */
function serveStdin(cfg) {
  const home = cfg.home ? ["--home", cfg.home] : [];
  const [program, ...first] = [cfg.wq].flat();
  const child = spawn(program, [...first, "serve-stdin", ...home, ...cfg.extra], { stdio: ["pipe", "pipe", "inherit"] });
  const waiting = new Map();
  let asked = 0;
  let ended = null;
  const end = (why) => {
    ended ??= why;
    for (const answer of waiting.values()) answer(broken(ended));
    waiting.clear();
  };
  child.on("error", (e) => end(`wq did not start: ${e.message}`));
  const gone = new Promise((ok) =>
    child.on("close", (exit, signal) => {
      end(`wq serve-stdin ended (${signal ?? `exit ${exit}`})`);
      ok();
    }),
  );
  child.stdin.on("error", () => undefined); // it ended: "close" says how
  createInterface({ input: child.stdout }).on("line", (line) => {
    const { id, exit, body } = JSON.parse(line);
    waiting.get(id)?.(answerOf(exit, body));
    waiting.delete(id);
  });
  return {
    ask: (name, request, res) =>
      new Promise((ok) => {
        if (ended !== null) return ok(broken(ended));
        const id = ++asked;
        waiting.set(id, ok);
        child.stdin.write(`${JSON.stringify({ id, name, body: request })}\n`);
        res?.on("close", () => {
          if (waiting.has(id) && ended === null) child.stdin.write(`${JSON.stringify({ unwanted: id })}\n`);
        });
      }),
    close: () => child.stdin.end(),
    kill: (signal = "SIGKILL") => child.kill(signal),
    gone,
  };
}

/** A job's changes as server-sent events, as wequant/api/app.py's _follow sends them: its JobInfo now and each time it
 * changed (seq), until it is finished or the page goes away. */
async function follow(res, wq, id) {
  const show = () => wq.ask("jobs_show", JSON.stringify({ id }));
  let gone = false;
  res.on("close", () => (gone = true));
  let { status, body: job } = await show();
  if (status !== 200) return send(res, status, job, "@job_events");
  res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-cache" });
  let last = null;
  while (!gone && status === 200) {
    if (job.seq !== last) res.write(`event: job\ndata: ${JSON.stringify(job)}\n\n`);
    last = job.seq;
    if (FINAL.includes(job.state)) break;
    await new Promise((ok) => setTimeout(ok, TICK));
    ({ status, body: job } = await show());
  }
  res.end();
}

function send(res, status, body, what = "") {
  const headers = { "content-type": "application/json", "cache-control": "no-store" };
  if (what && body?.detail?.some?.((d) => d?.code === "not_ported")) headers["x-wq-not-ported"] = what;
  res.writeHead(status, headers);
  res.end(JSON.stringify(body));
}

function same(a, b) {
  const x = Buffer.from(a);
  const y = Buffer.from(b);
  return x.length === y.length && timingSafeEqual(x, y);
}

function serveFile(res, dist, path) {
  const file = resolve(dist, `.${decodeURIComponent(path)}`);
  const inside = file === dist || file.startsWith(dist + sep);
  const target = inside && existsSync(file) && statSync(file).isFile() ? file : resolve(dist, "index.html");
  res.writeHead(200, { "content-type": TYPES[extname(target)] ?? "application/octet-stream" });
  createReadStream(target).pipe(res);
}

/** The real path of the file named given (as a URL writes it) in <home>/exports/; null for no such file, and for any
 * other place: a name with "..", an absolute path, a link that leads out. */
function exported(home, given) {
  try {
    const name = decodeURIComponent(given);
    const folder = realpathSync(resolve(home, "exports"));
    const file = realpathSync(resolve(folder, name));
    return basename(name) === name && dirname(file) === folder && statSync(file).isFile() ? file : null;
  } catch {
    return null; // nothing there, or no name
  }
}

function serveExport(res, home, name) {
  const file = exported(home, name);
  if (!file) return send(res, 404, errorBody("NOT_FOUND", 3, "no_file", `no export ${name} under exports/ of the data root`));
  res.writeHead(200, { "content-type": "application/octet-stream", "content-disposition": `attachment; filename*=UTF-8''${name}` });
  createReadStream(file).pipe(res);
}

/** Keeps an uploaded file, as wequant/service/transfer.py's receive does: only one with an export's file name. */
function keepUpload(res, folder, given, data) {
  let name = given;
  try {
    name = decodeURIComponent(given);
  } catch {
    // no name: refused below
  }
  if (basename(name) !== name || !/^[^\\\0%]+\.(wqrun|wqver)$/.test(name)) return send(res, 422, errorBody("USAGE", 2, "bad_file", `'${name}' is not a .wqver or .wqrun file name`));
  mkdirSync(folder, { recursive: true });
  const path = resolve(folder, name);
  writeFileSync(path, data);
  send(res, 200, { path });
}

export function bridge(cfg) {
  const token = process.env.WEQUANT_TOKEN || randomBytes(24).toString("base64url");
  const hosts = new Set(["127.0.0.1", "localhost", "[::1]"].map((h) => `${h}:${cfg.port}`));
  const wq = serveStdin(cfg);
  const server = createServer((req, res) => {
    const url = new URL(req.url ?? "/", "http://bridge");
    const method = req.method ?? "GET";
    const host = req.headers.host ?? "";
    if (!hosts.has(host)) return send(res, 403, errorBody("USAGE", 2, "wrong_host", `Host '${host}' is not this server; open it at http://127.0.0.1:<port>`));
    if (!url.pathname.startsWith("/api/")) return serveFile(res, cfg.dist, url.pathname);
    if (url.pathname === "/api/token") return method === "GET" ? send(res, 200, { token }) : send(res, 404, errorBody("NOT_FOUND", 3, "no_route", "GET /api/token"));
    const given = String(req.headers["x-wequant-token"] ?? (method === "GET" ? (url.searchParams.get("token") ?? "") : ""));
    if (!same(given, token)) return send(res, 403, errorBody("USAGE", 2, "wrong_token", "missing or wrong X-WeQuant-Token; read the token from GET /api/token"));
    const kind = String(req.headers["content-type"] ?? "").split(";")[0].trim().toLowerCase();
    const upload = method === "PUT" ? UPLOAD.exec(url.pathname) : null;
    if (!["GET", "HEAD", "OPTIONS"].includes(method) && kind !== "application/json" && !upload)
      return send(res, 415, errorBody("USAGE", 2, "wrong_content_type", `Content-Type '${kind}' is not application/json`));
    const root = cfg.exports ?? cfg.home;
    const download = method === "GET" && root ? DOWNLOAD.exec(url.pathname) : null;
    if (download) return serveExport(res, root, download[1]);
    const followed = method === "GET" ? EVENTS.exec(url.pathname) : null;
    if (followed) return follow(res, wq, Number(followed[1]));
    const name = OPERATION.exec(url.pathname)?.[1];
    const kept = upload && cfg.imports;
    if (!kept && (method !== "POST" || !name)) {
      const what = `${method} ${url.pathname}`;
      return send(res, 422, errorBody("USAGE", 2, "not_ported", `${what} is not in the Rust version yet (the e2e bridge runs operations only)`), what);
    }
    const chunks = [];
    req.on("data", (b) => chunks.push(b));
    req.on("end", async () => {
      if (kept) return keepUpload(res, cfg.imports, upload[1], Buffer.concat(chunks));
      const { status, body } = await wq.ask(name, Buffer.concat(chunks).toString("utf8"), res);
      send(res, status, body, name);
    });
  });
  server.keepAliveTimeout = IDLE;
  void wq.gone.then(() => server.emit("wq-ended"));
  return Object.assign(server.on("close", wq.close), { kill: wq.kill });
}

if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  const cfg = parseArgs(process.argv.slice(2));
  if (!cfg.wq || !cfg.port) {
    console.error("usage: node scripts/wq-bridge.mjs --wq <wq> [--home <dir>] [--exports <dir>] [--imports <dir>] --port <port> [--static <dist>] [-- <wq flags>]");
    process.exit(2);
  }
  cfg.dist = resolve(cfg.dist ?? resolve(fileURLToPath(import.meta.url), "../../dist"));
  bridge(cfg).listen(cfg.port, "127.0.0.1", () => console.log(`wq-bridge: http://127.0.0.1:${cfg.port}/ (wq ${cfg.wq}, home ${cfg.home ?? "as the App finds it"}, ${cfg.extra.join(" ")})`));
}
