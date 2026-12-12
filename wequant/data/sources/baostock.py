"""BaoStock adapter (optional extra: wequant[baostock]).

Rows are read with rs.next() / get_row_data(), never through pandas. Codes become 600000.SH,
prices int32 厘, volume shares, amount yuan, and empty strings null.
"""

from __future__ import annotations

import contextlib
import datetime as dt
import importlib
import io
import time
from collections.abc import Callable

import polars as pl

from wequant.data import codes as codemod
from wequant.data.schema import TABLES
from wequant.data.sources.base import CORPORATE_ACTIONS, DAILY, SECURITIES_ON

SOURCE = "baostock"
DAILY_FIELDS = "date,code,open,high,low,close,preclose,volume,amount,tradestatus,isST"
INDEX_FIELDS = "date,code,open,high,low,close,volume,amount"
PAGE_ROWS = 2000  # BaoStock pages results; a full page means next() fetches another one
FIRST_DAY = "1990-12-19"  # first trading day in China; BaoStock's own defaults start in 2015
NOT_LOGGED_IN = "10001001"
REPLY_TIMEOUT = 60.0  # seconds a reply may stall before the request fails and the caller may log in again


HISTORY_FIELDS = "date,code,open,high,low,close,preclose,volume,amount,turn,tradestatus,isST"  # one stock's days


class BaoStockError(RuntimeError):
    def __init__(self, method: str, code: str, message: str):
        super().__init__(f"{method}: {code} {message}")
        self.code = code


class SourceMissing(RuntimeError):
    """The baostock package, or a package it needs, is not installed."""

    def __init__(self, module: str | None):
        super().__init__(f"the baostock package cannot be imported: {module or 'a module'} is not installed")
        self.module = module


def to_baostock(code: str) -> str:
    """600000.SH -> sh.600000. BaoStock has no Beijing Stock Exchange data and rejects bj codes."""
    digits, exchange = codemod.split(code)
    if exchange == "BJ":
        raise ValueError(f"BaoStock does not cover the Beijing Stock Exchange: {code}")
    return f"{exchange.lower()}.{digits}"


def from_baostock(code: str) -> str:
    exchange, digits = code.split(".")
    return f"{digits}.{exchange.upper()}"


def parse_daily(
    frame: pl.DataFrame | pl.LazyFrame, decimals: int = 2, *, turn: bool = False
) -> pl.DataFrame | pl.LazyFrame:
    """BaoStock daily rows (string columns) in DAILY columns, plus turn (percent) when asked; empty strings become null."""
    extra = {"turn": _text("turn").cast(pl.Float64)} if turn else {}
    return frame.select(
        code=_code("code"),
        date=_text("date").str.to_date(),
        **{f: _li(f, decimals) for f in ("open", "high", "low", "close")},
        preclose=_li("preclose", 3),  # 厘: an exchange preclose after an event need not be whole fen
        volume=_text("volume").cast(pl.Int64),
        amount=_text("amount").cast(pl.Float64),
        tradestatus=_text("tradestatus").cast(pl.Int8),
        is_st=_text("isST").cast(pl.Int8).cast(pl.Boolean),
        **extra,
    ).select(*DAILY, *extra)


def parse_index(frame: pl.DataFrame, source: str) -> pl.DataFrame:
    """BaoStock index daily rows (INDEX_FIELDS, string columns) in index_bars columns; rows without a close dropped."""
    return frame.filter(pl.col("close") != "").select(
        code=_code("code"),
        date=_text("date").str.to_date(),
        **{f: _li(f, 3) for f in ("open", "high", "low", "close")},
        volume=_text("volume").cast(pl.Float64).cast(pl.Int64),
        amount=_text("amount").cast(pl.Float64),
        source=pl.lit(source),
    )


def parse_adjust_factor(frame: pl.DataFrame | pl.LazyFrame) -> pl.DataFrame | pl.LazyFrame:
    """BaoStock adjustment-factor rows in adj_factor columns, with backAdjustFactor as factor."""
    return frame.select(
        code=_code("code"),
        ex_date=_text("dividOperateDate").str.to_date(),
        factor=_text("backAdjustFactor").cast(pl.Float64),
    ).select(list(TABLES["adj_factor"].schema))


class BaoStock:
    """A BaoStock session; use it as `with BaoStock() as source: ...`.

    Queries are retried with exponential backoff (at most `retries` times). `requests` counts
    every round trip to the server, logins and extra pages included.
    """

    def __init__(self, client=None, retries: int = 3, backoff: float = 1.0):
        self.client = client
        self.retries = retries
        self.backoff = backoff
        self.requests = 0
        self.errors: list[tuple[str, str, str]] = []  # (method, error code, message) of every failure, retried or not

    def __enter__(self) -> BaoStock:
        self.login()
        return self

    def __exit__(self, *exc) -> None:
        self.logout()

    def login(self) -> None:
        if self.client is None:
            self.client = import_baostock()
        result = _quiet(self.client.login)
        self.requests += 1
        if result.error_code != "0":
            raise BaoStockError("login", result.error_code, result.error_msg)

    def logout(self) -> None:
        _quiet(self.client.logout)
        self.requests += 1

    def query(self, method: str, on_page: Callable[[int], None] | None = None, **params) -> tuple[list, list]:
        """(fields, rows) of one query with every page read; on_page gets the rows read so far after each page (from 0
        again when a retry starts over)."""
        attempt = 0
        while True:
            try:
                return self._fetch(method, params, on_page)
            except BaoStockError as error:
                self.errors.append((method, error.code, str(error)))
                if attempt == self.retries:
                    raise
                time.sleep(self.backoff * 2**attempt)
                attempt += 1
                if error.code == NOT_LOGGED_IN:
                    self.login()

    def raw(self, method: str, **params) -> pl.DataFrame:
        """One query's response as returned: every field a string column."""
        return _frame(*self.query(method, **params))

    def daily_snapshot(self, day: dt.date | str) -> pl.DataFrame:
        """Every SH/SZ stock's daily row for one day, suspended stocks included, as raw strings."""
        return self.raw("query_daily_history_k_AStock", date=str(day))

    # ------------------------------------------------------------ DataSource

    def securities(self) -> pl.DataFrame:
        stocks = _frame(*self.query("query_stock_basic")).filter(pl.col("type") == "1")
        codes = stocks.select(_code("code")).to_series().to_list()
        return stocks.select(
            code=_code("code"),
            exchange=pl.Series([codemod.split(c)[1] for c in codes]),
            board=pl.Series([_board(c) for c in codes], dtype=pl.String),
            first_date=_text("ipoDate").str.to_date(),
            last_date=_text("outDate").str.to_date(),
            list_date=_text("ipoDate").str.to_date(),
            delist_date=_text("outDate").str.to_date(),
            name=_text("code_name"),
            source=pl.lit(SOURCE),
        )

    def calendar(self, start: dt.date | str, end: dt.date | str) -> pl.DataFrame:
        days = _frame(*self.query("query_trade_dates", start_date=str(start), end_date=str(end)))
        return days.filter(pl.col("is_trading_day") == "1").select(date=pl.col("calendar_date").str.to_date())

    def securities_on(self, day: dt.date | str) -> pl.DataFrame:
        listed = _frame(*self.query("query_all_stock", day=str(day)))
        return listed.select(
            code=_code("code"),
            date=pl.lit(str(day)).str.to_date(),
            name=_text("code_name"),
            tradestatus=_text("tradeStatus").cast(pl.Int8),
        ).select(list(SECURITIES_ON))

    def daily_bars(self, code: str, start: dt.date | str, end: dt.date | str) -> pl.DataFrame:
        fields, rows = self.query(
            "query_history_k_data_plus",
            code=to_baostock(code),
            fields=DAILY_FIELDS,
            start_date=str(start),
            end_date=str(end),
            frequency="d",
            adjustflag="3",
        )
        decimals = 2 if codemod.security_type(code) == "stock" else 3
        return parse_daily(_frame(fields, rows), decimals)

    def adj_factors(self, code: str) -> pl.DataFrame:
        factors = _frame(
            *self.query(
                "query_adjust_factor",
                code=to_baostock(code),
                start_date=FIRST_DAY,
                end_date=dt.date.today().isoformat(),
            )
        )
        return parse_adjust_factor(factors)

    def corporate_actions(self, code: str, start_year: int, end_year: int) -> pl.DataFrame:
        frames = [
            _frame(*self.query("query_dividend_data", code=to_baostock(code), year=str(year), yearType="operate"))
            for year in range(start_year, end_year + 1)
        ]
        frames = [f for f in frames if f.height]
        if not frames:
            return pl.DataFrame(schema=CORPORATE_ACTIONS)
        return pl.concat(frames).select(
            code=pl.lit(code),
            ex_date=_text("dividOperateDate").str.to_date(),
            record_date=_text("dividRegistDate").str.to_date(),
            pay_date=_text("dividPayDate").str.to_date(),
            cash_before_tax=_text("dividCashPsBeforeTax").cast(pl.Float64),
            bonus_shares=_text("dividStocksPs").cast(pl.Float64),
            transfer_shares=_text("dividReserveToStockPs").cast(pl.Float64),
            plan=_text("dividCashStock"),
        )

    # ------------------------------------------------------------ internals

    def _fetch(self, method: str, params: dict, on_page: Callable[[int], None] | None) -> tuple[list, list]:
        result = getattr(self.client, method)(**params)
        self.requests += 1
        if result.error_code != "0":
            raise BaoStockError(method, result.error_code, result.error_msg)
        rows = []
        while True:
            if rows and result.cur_row_num == len(result.data) and on_page:
                on_page(len(rows))  # the page in hand is read
            if result.cur_row_num == len(result.data) == PAGE_ROWS:
                self.requests += 1  # next() is about to fetch another page
            if not result.next():
                break
            rows.append(result.get_row_data())
        if result.error_code != "0":
            raise BaoStockError(method, result.error_code, result.error_msg)
        if len(result.data) == PAGE_ROWS:  # a page fetch failed without an error code
            raise BaoStockError(method, "truncated", f"stopped after {len(rows)} rows")
        return list(result.fields), rows


def import_baostock():
    """The baostock module, with every connection it opens wrapped in a GuardedSocket; SourceMissing when it is not
    installed."""
    try:
        client = importlib.import_module("baostock")
    except ModuleNotFoundError as error:
        raise SourceMissing(error.name) from error
    socketutil = importlib.import_module("baostock.util.socketutil")
    context = importlib.import_module("baostock.common.context")
    connect = socketutil.SocketUtil.connect
    if not getattr(connect, "guarded", False):

        def guarded_connect(self, *args, **kwargs):
            connect(self, *args, **kwargs)
            context.default_socket = GuardedSocket(context.default_socket)

        guarded_connect.guarded = True
        socketutil.SocketUtil.connect = guarded_connect
    return client


class GuardedSocket:
    """A socket that fails instead of hanging: baostock reads a reply until its end marker,
    so a closed connection (recv returning b"" forever) or a silent server would block it for good."""

    waited = 0.0  # seconds every guarded socket has spent blocked in recv, waiting for BaoStock's replies

    def __init__(self, sock):
        sock.settimeout(REPLY_TIMEOUT)
        self.sock = sock

    def recv(self, size: int) -> bytes:
        started = time.monotonic()
        try:
            data = self.sock.recv(size)
        finally:
            GuardedSocket.waited += time.monotonic() - started
        if not data:
            raise ConnectionError("BaoStock closed the connection")
        return data

    def __getattr__(self, name: str):
        return getattr(self.sock, name)


def _quiet(call):
    with contextlib.redirect_stdout(io.StringIO()):
        return call()


def _frame(fields: list[str], rows: list[list[str]]) -> pl.DataFrame:
    return pl.DataFrame(rows, schema={f: pl.String for f in fields}, orient="row")


def _text(column: str) -> pl.Expr:
    return pl.when(pl.col(column) != "").then(pl.col(column))


def _code(column: str) -> pl.Expr:
    return pl.col(column).str.slice(3) + "." + pl.col(column).str.slice(0, 2).str.to_uppercase()


def _li(column: str, decimals: int) -> pl.Expr:
    """Price text rounded to `decimals` places, in 0.001 units (int32)."""
    return ((_text(column).cast(pl.Float64) * 10**decimals).round(0) * 10 ** (3 - decimals)).cast(pl.Int32)


def _board(code: str) -> str | None:
    try:
        return codemod.board(code)
    except ValueError:
        return None
