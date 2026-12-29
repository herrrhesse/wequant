"""A store with every way a stock leaves the market, for the reads of the library fixture (tools.diff.read_fixtures)."""

from __future__ import annotations

import datetime as dt
from pathlib import Path

from tests.frames import table_frame
from wequant.data.delistings import OVERRIDES
from wequant.data.store import Store


def _weekdays(start: dt.date, count: int) -> list[str]:
    days = (start + dt.timedelta(n) for n in range(2 * count + 4))
    return [day.isoformat() for day in days if day.weekday() < 5][:count]


DAYS = _weekdays(dt.date(2024, 1, 2), 16)  # Tuesday 2024-01-02 to Tuesday 2024-01-23
LEAVERS = {  # code: the row of its last bar (None: it never traded), last_date, list_date, delist_date, name, price
    "600001.SH": (15, DAYS[15], "2001-01-02", None, "still listed", 10.0),
    "600002.SH": (6, DAYS[6], "2001-01-02", DAYS[9], "退市甲", 3.2),  # days without a bar, then the official day
    "600003.SH": (4, DAYS[4], "2001-01-02", "2024-01-13", "a merger", 8.0),  # an official date on a Saturday
    "600004.SH": (7, DAYS[7], "2001-01-02", DAYS[7], "a merger", 9.0),  # a bar on the official day: the next day
    "600005.SH": (8, DAYS[8], "2001-01-02", DAYS[5], None, 7.0),  # bars after the official day; no name: unknown
    "600006.SH": (5, DAYS[5], "2001-01-02", None, "suspended", 6.0),  # still listed: a long suspension
    "600007.SH": (5, DAYS[5], None, None, "丙股份", 5.0),  # no official dates at all: approximate
    "600008.SH": (5, DAYS[5], None, None, "a penny stock", 0.62),  # approximate, below its face value
    "600009.SH": (4, DAYS[10], None, None, "丁股份", 5.5),  # approximate: its data ends after its last bar
    "600010.SH": (14, DAYS[14], None, None, "戊股份", 4.0),  # approximate, handled on the last day
    "600011.SH": (12, DAYS[12], "2001-01-02", "2024-02-20", "a merger", 11.0),  # beyond the calendar: no day yet
    "600012.SH": (6, DAYS[6], "2001-01-02", DAYS[8], "退市乙", 2.5),  # an override makes it a merger
    "600013.SH": (5, DAYS[5], None, None, "己股份", 6.5),  # an override makes it a merger, its day still approximate
    "688014.SH": (6, DAYS[6], "2019-08-01", DAYS[8], "a merger", 40.0),  # with an ex-date after its last bar
    "600015.SH": (None, DAYS[3], "2001-01-02", DAYS[6], "never traded", 5.0),
}
OVERRIDE = '["{code}"]\nkind = "merger"\nevidence = "absorbed by 600999.SH"\nsource = "an announcement"\n'
FACTORS = [("688014.SH", DAYS[7], 1.0329), ("600001.SH", DAYS[3], 1.1), ("600002.SH", DAYS[3], 1.25)]


def leavers_store(home: Path, leavers: dict[str, tuple] = LEAVERS) -> Store:
    """Version 1 of a store at home holding leavers over DAYS."""
    securities, bars = [], []
    for code, (last, last_date, listed, left, name, price) in leavers.items():
        board = "star" if code.startswith("688") else "main"
        found = {"code": code, "exchange": code[-2:], "board": board, "first_date": DAYS[0], "last_date": last_date}
        securities.append(found | {"list_date": listed, "delist_date": left, "name": name})
        for row in range(-1 if last is None else last + 1):
            li = round(price * 1000) + 10 * (row % 3)
            bars.append({"code": code, "date": DAYS[row], **dict.fromkeys(("open", "high", "low", "close"), li)})
            bars[-1]["preclose"] = round(price * 1000) + 10 * ((row - 1) % 3) if row else li
    factors = [(code, DAYS[0], 1.0) for code in leavers] + FACTORS
    overrides = home / OVERRIDES
    overrides.parent.mkdir(parents=True)
    overrides.write_text("".join(OVERRIDE.format(code=code) for code in ("600012.SH", "600013.SH")), "utf-8")
    store = Store(home)
    store.commit(
        {"source": "test"},
        replace={
            "calendar": table_frame("calendar", [{"date": day} for day in DAYS]),
            "securities": table_frame("securities", securities, source="test"),
            "bars": table_frame("bars", bars, volume=1_000_000, amount=1e7, preclose_derived=False, source="test"),
            "adj_factor": table_frame("adj_factor", [{"code": c, "ex_date": d, "factor": f} for c, d, f in factors]),
        },
    )
    return store
