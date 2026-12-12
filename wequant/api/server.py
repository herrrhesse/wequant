"""Run the app under uvicorn in this process; its context (and so its caches) lives as long as the process."""

from __future__ import annotations

import logging
import os
import sys
from pathlib import Path

import uvicorn

from wequant.api.app import create_app
from wequant.api.guard import Guard, MaskToken, hosts, new_token
from wequant.service import Context


def run_server(context: Context, host: str, port: int, static: Path | None = None) -> None:
    """Serve until Ctrl-C, the frontend build from static (default: static_dir()), behind the guard with the token
    $WEQUANT_TOKEN, else a new one."""
    token = os.environ.get("WEQUANT_TOKEN") or new_token()
    app = Guard(create_app(context, static=static), token, hosts(host, port))
    config = uvicorn.Config(app, host=host, port=port, log_level="info")  # sets up uvicorn's loggers
    logging.getLogger("uvicorn.access").addFilter(MaskToken())
    print(
        f"wequant serve: API token {token} (send it as X-WeQuant-Token; the frontend reads it itself)", file=sys.stderr
    )
    uvicorn.Server(config).run()
