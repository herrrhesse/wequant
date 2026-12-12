// The one way the UI reaches the backend: `wequant serve`, POST /api/<operation> (routes from the schema snapshot).
// Request and result types come from operations.gen.ts; an error is the backend's ErrorBody, or "unreachable" when
// nothing that speaks the API answered. Every API request carries the token of this start of the server, which the page
// reads from GET /api/token (a page of another site cannot read it) and reads again when the server has restarted.
import { ROUTES, type Operation, type Operations } from "./operations.gen.ts";
import type { ErrorBody } from "./types.gen";

/** The backend answered with an ErrorBody (422 USAGE, 404, 409 LOCKED, 503, 500 ...). */
export class ApiError extends Error {
  readonly status: number;
  readonly body: ErrorBody;
  readonly operation: Operation;
  constructor(status: number, body: ErrorBody, operation: Operation) {
    super(body.message);
    this.status = status;
    this.body = body;
    this.operation = operation;
  }
}

/** No `wequant serve` answered: not started, or the dev proxy has no target. */
export class Unreachable extends Error {
  readonly operation: Operation;
  constructor(operation: Operation) {
    super(`no backend for ${operation}`);
    this.operation = operation;
  }
}

export type Reply = { kind: "ok"; value: unknown } | { kind: "error"; body: ErrorBody } | { kind: "unreachable" };

function isErrorBody(v: unknown): v is ErrorBody {
  return typeof v === "object" && v !== null && typeof (v as ErrorBody).exit === "number" && typeof (v as ErrorBody).name === "string";
}

/** What a response means: a 2xx JSON result, the backend's ErrorBody, or no backend at all (anything else, e.g. the
 * dev server's 404 page or a proxy error without an ErrorBody). */
export function classify(status: number, text: string): Reply {
  let value: unknown;
  try {
    value = JSON.parse(text);
  } catch {
    return { kind: "unreachable" };
  }
  if (status >= 200 && status < 300) return { kind: "ok", value };
  return isErrorBody(value) ? { kind: "error", body: value } : { kind: "unreachable" };
}

/** Listeners told when the backend becomes unreachable or answers again (the App shows a full-page notice). */
const listeners = new Set<(down: boolean) => void>();
let down = false;
function setDown(value: boolean) {
  if (value === down) return;
  down = value;
  for (const l of listeners) l(down);
}
export const backendState = {
  subscribe(l: () => void) {
    listeners.add(l);
    return () => listeners.delete(l);
  },
  get: () => down,
  reset: () => setDown(false),
};

/** The header that carries the token. */
export const TOKEN_HEADER = "X-WeQuant-Token";

/** GET /api/token's answer when it is no token: the server's ErrorBody (e.g. wrong_host) or no backend. */
class NoToken {
  readonly status: number;
  readonly reply: Reply;
  constructor(status: number, reply: Reply) {
    this.status = status;
    this.reply = reply;
  }
}

/** The token being read or read: one request shared by every caller, forgotten when it fails or is refused. */
let token: Promise<string> | null = null;

/** This start's token, read once from GET /api/token. Rejects with NoToken. */
export function apiToken(): Promise<string> {
  if (token) return token;
  const read = fetch("/api/token", { cache: "no-store" }).then(
    async (r) => {
      const reply = classify(r.status, await r.text());
      const value = reply.kind === "ok" ? (reply.value as { token?: unknown }).token : undefined;
      if (typeof value !== "string") throw new NoToken(r.status, reply.kind === "ok" ? { kind: "unreachable" } : reply);
      return value;
    },
    () => {
      throw new NoToken(0, { kind: "unreachable" });
    },
  );
  token = read;
  read.catch(() => forget(read));
  return read;
}

/** Read the token again on the next call, unless another call has already. */
function forget(stale: Promise<string>) {
  if (token === stale) token = null;
}

/** path with the token as ?token=, for what the page cannot set a header on (an event stream, a download link). */
export async function withToken(path: string): Promise<string> {
  return `${path}${path.includes("?") ? "&" : "?"}token=${encodeURIComponent(await apiToken())}`;
}

/** One request with the current token: its status and reply, and the token it carried. */
async function send(method: string, path: string, body: string, signal?: AbortSignal) {
  const used = apiToken();
  const headers = { "content-type": "application/json", [TOKEN_HEADER]: await used };
  const response = await fetch(path, { method, headers, body, signal });
  return { status: response.status, reply: classify(response.status, await response.text()), used };
}

const refusedToken = (reply: Reply) => reply.kind === "error" && reply.body.detail?.some((d) => d.code === "wrong_token");

/** Call one operation. Rejects with ApiError or Unreachable. A refused token (the server restarted) is read again and
 * the request sent once more. */
export async function call<O extends Operation>(op: O, request: Operations[O]["request"], signal?: AbortSignal): Promise<Operations[O]["result"]> {
  // Every service operation is POST /api/<name>; one newer than the generated routes still goes there.
  const { method, path } = ROUTES[op] ?? { method: "POST", path: `/api/${op}` };
  const body = JSON.stringify(request);
  let status: number;
  let reply: Reply;
  try {
    let sent = await send(method, path, body, signal);
    if (refusedToken(sent.reply)) {
      forget(sent.used);
      sent = await send(method, path, body, signal);
    }
    ({ status, reply } = sent);
  } catch (e) {
    if (signal?.aborted) throw e;
    if (e instanceof NoToken && e.reply.kind === "error") {
      setDown(false);
      throw new ApiError(e.status, e.reply.body, op);
    }
    setDown(true);
    throw new Unreachable(op);
  }
  if (reply.kind === "unreachable") {
    setDown(true);
    throw new Unreachable(op);
  }
  setDown(false);
  if (reply.kind === "error") throw new ApiError(status, reply.body, op);
  return reply.value as Operations[O]["result"];
}

/** The same request as a shell command, for the "equivalent command" shown next to each result; the token is the one
 * `wequant serve` printed when it started. */
export function curl<O extends Operation>(op: O, request: Operations[O]["request"], origin = "http://127.0.0.1:8731"): string {
  const { method, path } = ROUTES[op];
  const body = JSON.stringify(request).replaceAll("'", "'\\''");
  return `curl -s -X ${method} ${origin}${path} -H 'content-type: application/json' -H "${TOKEN_HEADER}: $WEQUANT_TOKEN" -d '${body}'`;
}
