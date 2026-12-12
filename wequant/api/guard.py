"""What keeps other web pages out of the local server: every request must name it as its Host (no DNS rebinding), an
API request must carry the token this start drew, and a write must be JSON, which no page of another site can send
without the browser asking the server first (there is no CORS, so it says no). A page of this server reads the token
from GET /api/token; a page of another site cannot read that answer."""

from __future__ import annotations

import hmac
import json
import logging
import re
import secrets
from collections.abc import Awaitable, Callable, Iterable
from urllib.parse import parse_qs

from wequant.service import ErrorBody, ErrorDetail, Exit

HEADER = "x-wequant-token"
TOKEN_PATH = "/api/token"
UPLOAD = re.compile(r"/api/imports/[^/]+")  # the file is the body, so it is no JSON; it still needs the token
READS = ("GET", "HEAD", "OPTIONS")
WILDCARDS = ("", "0.0.0.0", "::")
QUERY_TOKEN = re.compile(r"(?<=[?&]token=)[^&\s\"]*")

Scope = dict
Send = Callable[[dict], Awaitable[None]]


def new_token() -> str:
    """A token nobody can guess."""
    return secrets.token_urlsafe(32)


def hosts(host: str, port: int) -> frozenset[str]:
    """The Host headers that name this server: the loopback names, and the bound address unless it is a wildcard."""
    names = {"127.0.0.1", "localhost", "[::1]"} | ({f"[{host}]" if ":" in host else host} - set(WILDCARDS))
    return frozenset(f"{name}:{port}" for name in names)


class Guard:
    """ASGI wrapper of app answering GET /api/token itself and refusing what the module docstring says."""

    def __init__(self, app: Callable, token: str, allowed: Iterable[str]) -> None:
        self.app, self.token, self.allowed = app, token.encode(), frozenset(allowed)

    async def __call__(self, scope: Scope, receive: Callable, send: Send) -> None:
        if scope["type"] != "http":
            return await self.app(scope, receive, send)
        refusal = self.refusal(scope)
        if refusal is not None:
            return await _answer(send, *refusal)
        if scope["path"] == TOKEN_PATH and scope["method"] == "GET":
            return await _answer(send, 200, json.dumps({"token": self.token.decode()}))
        return await self.app(scope, receive, send)

    def refusal(self, scope: Scope) -> tuple[int, str] | None:
        """The status and ErrorBody that refuse the request; None to let it through."""
        host = _header(scope, b"host")
        if host not in self.allowed:
            message = f"Host {host!r} is not this server; open it at http://127.0.0.1:<port>"
            return 403, _refused(ErrorDetail(code="wrong_host", message=message))
        path, method = scope["path"], scope["method"]
        if not path.startswith("/api/") or path == TOKEN_PATH:
            return None
        if not hmac.compare_digest(self._given(scope, method).encode(), self.token):
            message = "missing or wrong X-WeQuant-Token; read the token from GET /api/token"
            return 403, _refused(ErrorDetail(code="wrong_token", message=message))
        kind = _header(scope, b"content-type").split(";")[0].strip().lower()
        if method not in READS and kind != "application/json" and not (method == "PUT" and UPLOAD.fullmatch(path)):
            message = f"Content-Type {kind!r} is not application/json"
            return 415, _refused(ErrorDetail(code="wrong_content_type", message=message))
        return None

    def _given(self, scope: Scope, method: str) -> str:
        """The token of the X-WeQuant-Token header, else (for a GET a page cannot set headers on) of ?token=."""
        given = _header(scope, HEADER.encode())
        if not given and method == "GET":
            given = parse_qs(scope.get("query_string", b"").decode("latin-1")).get("token", [""])[0]
        return given


def _header(scope: Scope, name: bytes) -> str:
    return next((value.decode("latin-1") for key, value in scope["headers"] if key == name), "")


def _refused(detail: ErrorDetail) -> str:
    body = ErrorBody(exit=Exit.USAGE, name=Exit.USAGE.name, message=detail.message, detail=[detail])
    return body.model_dump_json()


async def _answer(send: Send, status: int, body: str) -> None:
    headers = [(b"content-type", b"application/json"), (b"cache-control", b"no-store")]
    await send({"type": "http.response.start", "status": status, "headers": headers})
    await send({"type": "http.response.body", "body": body.encode()})


class MaskToken(logging.Filter):
    """Writes token=*** for the token of a URL in a log line (uvicorn's access log shows each request's query)."""

    def filter(self, record: logging.LogRecord) -> bool:
        if isinstance(record.args, tuple):
            record.args = tuple(QUERY_TOKEN.sub("***", a) if isinstance(a, str) else a for a in record.args)
        record.msg = QUERY_TOKEN.sub("***", str(record.msg))
        return True
