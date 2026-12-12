"""The Python half of the Rust BaoStock client's parity test (crates/wq-source/tests/python_parity.rs).

Runs queries through the baostock 0.9.4 package and wequant's BaoStock adapter (paging, retries, a new login on
10001001) against a BaoStock stand-in on this machine, and writes what they read as JSON.

    python tools/baostock_parity.py <127.0.0.1:port> <queries.json> <answers.json>

queries.json: a list of {"method": ..., "params": {...}}. answers.json: one item per query, {"fields": [...],
"rows": [[...], ...]} or {"error": {"code": ..., "text": ...}}.

It never reaches BaoStock itself: the server address is patched before the first login, and any connection to an
address other than 127.0.0.1 is refused.
"""

from __future__ import annotations

import json
import socket
import sys
from pathlib import Path

LOOPBACK = "127.0.0.1"


def main(argv: list[str]) -> int:
    address, queries_path, answers_path = argv
    host, port = address.rsplit(":", 1)
    if host != LOOPBACK:
        raise SystemExit(f"the parity test only talks to {LOOPBACK}, not {host}")
    _loopback_only()

    import baostock.common.contants as cons

    cons.BAOSTOCK_SERVER_IP = cons.BAOSTOCK_VIP_SERVER_IP = host
    cons.BAOSTOCK_SERVER_PORT = int(port)

    from wequant.data.sources.baostock import BaoStock, BaoStockError, import_baostock

    queries = json.loads(Path(queries_path).read_text(encoding="utf-8"))
    answers = []
    with BaoStock(client=import_baostock(), retries=3, backoff=0.0) as source:
        for query in queries:
            try:
                fields, rows = source.query(query["method"], **query["params"])
                answers.append({"fields": fields, "rows": rows})
            except BaoStockError as error:
                answers.append({"error": {"code": error.code, "text": str(error)}})
    Path(answers_path).write_text(json.dumps(answers, ensure_ascii=False), encoding="utf-8")
    return 0


def _loopback_only() -> None:
    """Refuse every TCP connection that is not to 127.0.0.1, so a failed patch cannot reach the real server."""
    connect = socket.socket.connect

    def guarded(self, target):
        if isinstance(target, tuple) and target[0] != LOOPBACK:
            raise ConnectionRefusedError(f"parity test: refusing to connect to {target[0]}")
        return connect(self, target)

    socket.socket.connect = guarded


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
