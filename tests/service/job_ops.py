"""Operations for the job queue's tests; a worker process runs them as it runs the real ones."""

import datetime as dt
import os
import time
from pathlib import Path

from wequant.backtest import Progress
from wequant.data.update import Step
from wequant.service import Context, Exit, ServiceError
from wequant.service.base import ErrorDetail, Model


class Nothing(Model):
    """No fields."""


class PidFile(Model):
    """Where the operation writes its process id."""

    path: str


class Done(Model):
    """A finished operation."""

    ok: bool = True


def wait(request: Nothing, context: Context) -> Done:
    """Report one step, then wait until cancelled, which it answers as a cancelled backtest does."""
    context.progress(Progress(1, 2, dt.date(2024, 1, 2), 1000.0))
    while not context.cancel():
        time.sleep(0.01)
    raise ServiceError(Exit.INTERRUPTED, "run cancelled")


def missing(request: Nothing, context: Context) -> Done:
    """Fail as an update does without the baostock package."""
    message = "the baostock package cannot be imported: baostock is not installed"
    raise ServiceError(Exit.UNREACHABLE, message, [ErrorDetail(code="source_missing", message=message)])


def paced(request: Nothing, context: Context) -> Done:
    """Report a step with the seconds it has left, then wait until cancelled."""
    context.progress(Step("build_stocks", 0.5, {"code": "600000.SH", "done": 1, "total": 2, "eta_seconds": 30}))
    while not context.cancel():
        time.sleep(0.01)
    raise ServiceError(Exit.INTERRUPTED, "cancelled")


def done(request: Nothing, context: Context) -> Done:
    """Finish at once."""
    return Done()


def boom(request: Nothing, context: Context) -> Done:
    """Fail as a bug would."""
    raise ValueError("boom")


def stubborn(request: Nothing, context: Context) -> Done:
    """Report one step, then never stop by itself."""
    context.progress(Progress(1, 2, dt.date(2024, 1, 2), 1000.0))
    while True:
        time.sleep(0.05)


def pid(request: PidFile, context: Context) -> Done:
    """Write this process's id, then wait until cancelled."""
    Path(request.path).write_text(str(os.getpid()), encoding="utf-8")
    return wait(Nothing(), context)
