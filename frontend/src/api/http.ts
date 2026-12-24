// The one way the UI reaches the backend: `wequant serve`, POST /api/<operation> (routes from the schema snapshot), or
// in the desktop app the IPC transport (transport.ts), which `call` hands each call to.
// Request and result types come from operations.gen.ts; an error is the backend's ErrorBody, or "unreachable" when
// nothing that speaks the API answered. Every API request carries the token of this start of the server, which the page
// reads from GET /api/token (a page of another site cannot read it) and reads again when the server has restarted.
import { ROUTES, type Operation, type Operations } from "./operations.gen.ts";
import { IPC, ipc } from "./transport.ts";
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

/** The operation is one the desktop app's backend does not compute yet (wq-service's not_ported, never sent by
 * `wequant serve`). */
export function notPorted(e: unknown): boolean {
  return e instanceof ApiError && (e.body.detail ?? []).some((d) => d.code === "not_ported");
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

export function isErrorBody(v: unknown): v is ErrorBody {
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
export function setDown(value: boolean) {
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

const refusedToken = (reply: Reply) => reply.kind === "error" && reply.body.detail?.some((d) => d.code === "wrong_token");

/** fetch with this start's token in X-WeQuant-Token. A refused token (the server restarted) is read again and the
 * request sent once more. Rejects with NoToken when there is no token to read. */
export async function authorized(path: string, init: RequestInit): Promise<Response> {
  for (let attempt = 0; ; attempt++) {
    const used = apiToken();
    const response = await fetch(path, { ...init, headers: { ...init.headers, [TOKEN_HEADER]: await used } });
    if (attempt > 0 || response.status !== 403 || !refusedToken(classify(403, await response.clone().text()))) return response;
    forget(used);
  }
}

/** Every service operation is POST /api/<name>; one newer than the generated routes still goes there. */
function ask<O extends Operation>(op: O, request: Operations[O]["request"], signal?: AbortSignal): Promise<Response> {
  const { method, path } = ROUTES[op] ?? { method: "POST", path: `/api/${op}` };
  return authorized(path, { method, headers: { "content-type": "application/json" }, body: JSON.stringify(request), signal });
}

/** The operation's answer, null when there is none: a look the page takes by itself. That it fails is no news to a user
 * who asked for nothing, and must not take away the page they are on, as an unreachable backend does in call(). */
export async function peek<O extends Operation>(op: O, request: Operations[O]["request"]): Promise<Operations[O]["result"] | null> {
  try {
    if (IPC) return await call(op, request); // the page's own process
    const response = await ask(op, request);
    const reply = classify(response.status, await response.text());
    return reply.kind === "ok" ? (reply.value as Operations[O]["result"]) : null;
  } catch {
    return null;
  }
}

/** Call one operation. Rejects with ApiError or Unreachable. */
export async function call<O extends Operation>(op: O, request: Operations[O]["request"], signal?: AbortSignal): Promise<Operations[O]["result"]> {
  if (IPC) {
    const transport = await ipc().catch((e: unknown) => Promise.reject(noBackend(e, op)));
    return transport.call(op, request, signal);
  }
  let response: Response;
  try {
    response = await ask(op, request, signal);
  } catch (e) {
    if (signal?.aborted) throw e;
    throw noBackend(e, op);
  }
  const reply = classify(response.status, await response.text());
  if (reply.kind === "unreachable") {
    setDown(true);
    throw new Unreachable(op);
  }
  setDown(false);
  if (reply.kind === "error") throw new ApiError(response.status, reply.body, op);
  return reply.value as Operations[O]["result"];
}

/** Why a request could not be sent: the server's ErrorBody instead of a token (e.g. wrong_host), else no backend. */
export function noBackend(e: unknown, op: Operation): ApiError | Unreachable {
  if (e instanceof NoToken && e.reply.kind === "error") {
    setDown(false);
    return new ApiError(e.status, e.reply.body, op);
  }
  setDown(true);
  return new Unreachable(op);
}

/** The same request as a shell command, for the "equivalent command" shown next to each result; the token is the one
 * `wequant serve` printed when it started. */
export function curl<O extends Operation>(op: O, request: Operations[O]["request"], origin = "http://127.0.0.1:8731"): string {
  const { method, path } = ROUTES[op];
  const body = JSON.stringify(request).replaceAll("'", "'\\''");
  return `curl -s -X ${method} ${origin}${path} -H 'content-type: application/json' -H "${TOKEN_HEADER}: $WEQUANT_TOKEN" -d '${body}'`;
}

/** The same request for `wq op`, the Rust version's development command, which answers as the desktop app does: the
 * request as JSON on stdin. */
export function wqCommand<O extends Operation>(op: O, request: Operations[O]["request"]): string {
  const body = JSON.stringify(request).replaceAll("'", "'\\''");
  return `printf '%s' '${body}' | wq op ${op}`;
}
