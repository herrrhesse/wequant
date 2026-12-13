"""Fixtures for wq-rules: inputs drawn from a fixed seed around the packaged rule book's dates, and what wequant.rules
answers for them, saved as one cases.json the Rust tests compare exactly.

They cover both packaged books as Python reads them (every row, every decimal as Decimal's exact fraction), refusals
of small books, the rule in force, fees_in_force, up and down prices, price_limits row by row with the limit check,
max_buy and max_sell, trade fees and the delisting period. Nothing in them is market data. They are generated, not
committed (D20): run uv run python -m tools.fixtures rules (tools.fixtures writes every set) before cargo test.
"""

from __future__ import annotations

import datetime as dt
import json
import random
import tempfile
import tomllib
from decimal import Decimal
from fractions import Fraction
from importlib.resources import files
from pathlib import Path

import polars as pl

from wequant.data.codes import BOARDS, EXCHANGES
from wequant.rules import default_book, max_buy, max_sell, price_limits, trade_fees
from wequant.rules.book import TABLES, fees_in_force, load_book
from wequant.rules.check import limit_issues
from wequant.rules.delisting import period_days, periods
from wequant.rules.limits import down_price, up_price

SEED = 20261213
FIRST, LAST = dt.date(1990, 1, 1), dt.date(2027, 12, 31)


def write(out: Path) -> None:
    """cases.json under out (made if missing). Into an empty directory: tools.fixtures.replace gives one."""
    out.mkdir(parents=True, exist_ok=True)
    rng, book = random.Random(SEED), default_book()
    days = _days(rng, book)
    document = {
        "seed": SEED,
        "book": _book(book),
        "delisting": [{**vars(p), "since": _iso(p.since)} for p in periods()],
        "decimals": _decimals(),
        "refused": _refused(),
        "in_force": _in_force(book, days),
        "fees_in_force": _fees_in_force(book, rng, days),
        "prices": _prices(rng),
        "limits": _limits(book, rng, days),
        "lots": _lots(book, rng),
        "fees": _fees(book, rng, days),
        "periods": [{"day": _iso(d), "days": period_days(d)} for d in days],
    }
    text = json.dumps(document, indent=1, ensure_ascii=False, allow_nan=False) + "\n"
    (out / "cases.json").write_text(text, encoding="utf-8", newline="\n")


def _days(rng: random.Random, book) -> list[dt.date]:
    """Every since of both rule books, a day either side, and random days, sorted."""
    sinces = [row.since for table in TABLES for row in getattr(book, table)] + [p.since for p in periods()]
    near = {s + dt.timedelta(days=k) for s in sinces for k in (-1, 0, 1)}
    spread = {FIRST + dt.timedelta(days=rng.randrange((LAST - FIRST).days)) for _ in range(200)}
    return sorted(near | spread)


def _book(book) -> dict:
    """Every row of every table as Python reads it: basis points, rates as [num, den], dates as YYYY-MM-DD."""

    def value(v):
        if isinstance(v, Fraction):
            return [v.numerator, v.denominator]
        if isinstance(v, dt.date):
            return _iso(v)
        return list(v) if isinstance(v, tuple) else v

    return {table: [{k: value(v) for k, v in vars(row).items()} for row in getattr(book, table)] for table in TABLES}


def _decimals() -> list[dict]:
    """Each decimal of rules.toml as Decimal reads it, with its exact fraction."""
    text = files("wequant.rules").joinpath("rules.toml").read_text(encoding="utf-8")
    raw = tomllib.loads(text, parse_float=Decimal)
    found = []
    for table, rows in raw.items():
        for row in rows:
            for key, v in row.items():
                if isinstance(v, Decimal):
                    f = Fraction(v)
                    found.append(
                        {
                            "table": table,
                            "id": row["id"],
                            "key": key,
                            "text": str(v),
                            "num": f.numerator,
                            "den": f.denominator,
                        }
                    )
    return found


BAND = '[[band]]\nid = "b"\nboard = "main"\nsince = 2020-01-01\nnormal = {normal}\n'
LISTING = '[[new_listing]]\nid = "n"\nboard = "main"\nsince = 2020-01-01\nfree_days = {free}\n{extra}'
LOT = '[[lot]]\nid = "l"\nboard = "main"\nsince = 2020-01-01\nmin_qty = {min_qty}\nstep = {step}\ntick = 10\n'
FEE = '[[transfer_fee]]\nid = "t"\nexchanges = {exchanges}\nsince = 2020-01-01\nrate = {rate}\nbasis = "{basis}"\n'
REFUSALS = [
    BAND.format(normal="0.1"),
    BAND.format(normal="0.12345"),
    BAND.format(normal="1"),
    BAND.format(normal="0"),
    BAND.format(normal="0.1") + "st = 0.05\n",
    BAND.format(normal="0.1").replace("2020-01-01", "2020-01-01T09:30:00"),
    BAND.format(normal="0.1").replace('"main"', '"gem"'),
    BAND.format(normal="0.1") + "colour = 1\n",
    BAND.format(normal="0.1").replace("normal = 0.1\n", ""),
    BAND.format(normal="0.1") * 2,
    BAND.format(normal="0.1") + BAND.format(normal="0.2").replace('"b"', '"c"'),
    BAND.format(normal="0.1") + BAND.format(normal="0.2").replace('"b"', '"c"').replace("2020", "2021"),
    LISTING.format(free=1, extra=""),
    LISTING.format(free=0, extra="first_day_up = 0.44\nfirst_day_down = 0.36\n"),
    LISTING.format(free=1, extra="first_day_up = 0.44\nfirst_day_down = 0.36\n"),
    LISTING.format(free=0, extra="first_day_up = 0.44\n"),
    LISTING.format(free=-1, extra=""),
    LISTING.format(free=1.5, extra=""),
    LOT.format(min_qty=100, step=100),
    LOT.format(min_qty=200, step=1),
    LOT.format(min_qty=100, step=200),
    LOT.format(min_qty=0, step=1),
    FEE.format(exchanges='["SH"]', rate="0.00002", basis="amount"),
    FEE.format(exchanges='["SH", "SZ"]', rate="0.0005", basis="par"),
    FEE.format(exchanges='["SH"]', rate="1", basis="amount"),
    FEE.format(exchanges='["SH"]', rate="0.0005", basis="value"),
    FEE.format(exchanges='["HK"]', rate="0.0005", basis="par"),
    FEE.format(exchanges="[]", rate="0.0005", basis="par"),
    '[[stamp_tax]]\nid = "s"\nsince = 2020-01-01\nbuy = 0\nsell = 0.001\n',
    '[[stamp_tax]]\nid = "s"\nsince = 2020-01-01\nbuy = -0.001\nsell = 0.001\n',
    '[[fee]]\nid = "x"\n',
]


def _refused() -> list[dict]:
    """Small rule books and whether load_book refuses them."""
    found = []
    with tempfile.TemporaryDirectory() as tmp:
        path = Path(tmp) / "rules.toml"
        for text in REFUSALS:
            path.write_text(text, encoding="utf-8")
            try:
                load_book(path)
                refused = False
            except ValueError:
                refused = True
            found.append({"text": text, "refused": refused})
    return found


def _in_force(book, days: list[dt.date]) -> list[dict]:
    """The id of the rule of each table in force for each board or exchange on each day; null before the first."""
    keys = {"band": BOARDS, "new_listing": BOARDS, "lot": BOARDS, "stamp_tax": EXCHANGES, "transfer_fee": EXCHANGES}
    found = []
    for table, names in keys.items():
        for key in names:
            for day in days:
                try:
                    rule = book.in_force(table, key, day).id
                except LookupError:
                    rule = None
                found.append({"table": table, "key": key, "day": _iso(day), "id": rule})
    return found


def _fees_in_force(book, rng: random.Random, days: list[dt.date]) -> list[dict]:
    found = []
    for _ in range(150):
        start, end = sorted(rng.sample(days, 2))
        spans = [
            {"table": t, "id": r.id, "until": _iso(u) if u else None} for t, r, u in fees_in_force(book, start, end)
        ]
        found.append({"start": _iso(start), "end": _iso(end), "spans": spans})
    return found


def _prices(rng: random.Random) -> list[dict]:
    """up_price and down_price for prices at and around halves of a tick, small prices, and the books' bands."""
    found = []
    for _ in range(3000):
        tick = rng.choice([1, 10, 10, 10, 50])
        pre = rng.choice([rng.randrange(1, 60), rng.randrange(1, 400_000), 5 * rng.randrange(1, 80_000)])
        bp = rng.choice([500, 1000, 2000, 3000, 3600, 4400, rng.randrange(1, 10_000)])
        found.append(
            {
                "pre": pre,
                "bp": bp,
                "tick": tick,
                "up": _int(up_price, pre, bp, tick),
                "down": _int(down_price, pre, bp, tick),
            }
        )
    return found


def _int(price, pre: int, bp: int, tick: int) -> int:
    """A price function of wequant.rules.limits on plain numbers, through polars as price_limits calls it."""
    frame = pl.DataFrame(
        {"pre": [pre], "bp": [bp], "tick": [tick]}, schema={c: pl.Int64 for c in ("pre", "bp", "tick")}
    )
    return frame.select(price(pl.col("pre"), pl.col("bp"), pl.col("tick"))).item()


def _limits(book, rng: random.Random, days: list[dt.date]) -> list[dict]:
    """price_limits row by row, and whether limit_issues flags a high and low drawn around the limits."""
    listings = [row.since for row in book.new_listing]
    rows = []
    for i in range(4000):
        list_date = rng.choice([None, rng.choice(days), rng.choice(listings) + dt.timedelta(days=rng.randrange(-2, 3))])
        rows.append(
            {
                "code": f"{i:06d}.SZ",
                "date": rng.choice(days),
                "board": rng.choice([*BOARDS, *BOARDS, None]),
                "preclose": rng.choice(
                    [None, rng.randrange(1, 60), rng.randrange(1, 300_000), 5 * rng.randrange(1, 60_000)]
                ),
                "is_st": rng.choice([True, False, False, None]),
                "list_date": list_date,
                "listing_day": rng.choice([None, -1, 0, 1, 1, 2, 5, 6, rng.randrange(1, 400)]),
            }
        )
    frame = price_limits(pl.DataFrame(rows, schema=_SCHEMA), book)
    frame = frame.with_columns(
        high=_around("limit_up", rng, frame.height), low=_around("limit_down", rng, frame.height)
    )
    flagged = set(limit_issues(frame.with_columns(_DETAIL), "fixture")["code"])
    return [
        {**{k: _iso(v) if isinstance(v, dt.date) else v for k, v in row.items()}, "flagged": row["code"] in flagged}
        for row in frame.to_dicts()
    ]


_SCHEMA = {
    "code": pl.String,
    "date": pl.Date,
    "board": pl.String,
    "preclose": pl.Int32,
    "is_st": pl.Boolean,
    "list_date": pl.Date,
    "listing_day": pl.Int32,
}
# limit_issues writes these as the issue's detail; their values do not matter here
_DETAIL = [
    pl.lit(None, pl.Date).alias("ex_date"),
    pl.lit(None, pl.Int32).alias("gap_days"),
    pl.lit(None, pl.Boolean).alias("preclose_derived"),
]


def _around(column: str, rng: random.Random, n: int) -> pl.Expr:
    """column moved by -20, -10, 0, 10 or 20 厘, or null; 10,000 厘 where column is null."""
    shifts = [rng.choice([None, -20, -10, 0, 0, 10, 20]) for _ in range(n)]
    return pl.col(column).fill_null(10_000).cast(pl.Int64) + pl.Series(shifts, dtype=pl.Int64)


def _lots(book, rng: random.Random) -> list[dict]:
    """max_buy and max_sell under every lot rule, for whole and fractional positions."""
    found = []
    for lot in book.lot:
        for _ in range(300):
            position = rng.choice([rng.randrange(0, 2000), rng.randrange(0, 200_000) / 100])
            qty = rng.choice([rng.randrange(0, 2500), rng.randrange(0, 250_000) / 100, position])
            found.append(
                {
                    "lot": lot.id,
                    "qty": qty,
                    "position": position,
                    "max_buy": max_buy(lot, int(qty)),
                    "max_sell": float(max_sell(lot, qty, position)),
                }
            )
    return found


def _fees(book, rng: random.Random, days: list[dt.date]) -> list[dict]:
    """trade_fees of fills on both sides of every exchange; null when no rule is in force yet."""
    found = []
    for _ in range(3000):
        exchange, day, side = rng.choice(EXCHANGES), rng.choice(days), rng.choice(["buy", "sell"])
        shares, price = rng.choice([1, 100, rng.randrange(1, 2_000_000)]), rng.randrange(1, 3_000_000)
        try:
            fees = trade_fees(book, exchange, day, side, shares, price)
            answer = {"stamp_tax": fees.stamp_tax, "transfer_fee": fees.transfer_fee}
        except LookupError:
            answer = None
        found.append(
            {"exchange": exchange, "day": _iso(day), "side": side, "shares": shares, "price": price, "fees": answer}
        )
    return found


def _iso(day: dt.date) -> str:
    return day.isoformat()
