"""preclose_source of a WeQuant home's bars, which keep only preclose_derived: 0 for a source preclose, -1 without one,
and for a derived one 2 when the code has an adjustment event after its previous bar, up to the bar's day, else 1. The
seed derived its precloses from its own factors, so an event without factor data (3) shows only where a caller gives
the codes (the merge's reference). limit_breach rows carry the code in place of preclose_derived, as the App writes
them. differences lists the derived precloses the user's rule would not give, for the export's report; values are
exported as they are."""

from __future__ import annotations

import json

import polars as pl

from wequant.data.issues import encode

KEY = ["code", "date"]


def sources(bars: pl.LazyFrame, adj: pl.LazyFrame, given: pl.DataFrame | None = None) -> pl.DataFrame:
    """code, date and preclose_source (Int8) of every bar; given (code, date, preclose_source) wins on its cells."""
    events = adj.select("code", pl.col("ex_date").alias("date"), event=pl.col("ex_date")).sort("date")
    found = (
        bars.select(*KEY, "preclose", "preclose_derived")
        .sort("date")
        .join_asof(events, on="date", by="code", strategy="backward", check_sortedness=False)
        .sort(KEY)
        .with_columns(prev=pl.col("date").shift(1).over("code"))
        .select(
            *KEY,
            preclose_source=pl.when(pl.col("preclose").is_null())
            .then(-1)
            .when(~pl.col("preclose_derived"))
            .then(0)
            .when((pl.col("event") > pl.col("prev")).fill_null(False))
            .then(2)
            .otherwise(1)
            .cast(pl.Int8),
        )
        .collect()
    )
    if given is None or given.height == 0:
        return found
    given = given.select(*KEY, given=pl.col("preclose_source").cast(pl.Int8))
    joined = found.join(given, on=KEY, how="left", maintain_order="left")
    return joined.select(*KEY, preclose_source=pl.coalesce("given", "preclose_source"))


def differences(bars: pl.LazyFrame, adj: pl.LazyFrame, found: pl.DataFrame) -> pl.DataFrame:
    """code, date, preclose_source, preclose and rule of each bar of source 1 or 2 whose preclose is not the rule's: the
    previous bar's close (1), or that close over the factor step rounded half-up to the fen (2)."""
    factors = adj.select("code", pl.col("ex_date").alias("date"), "factor").sort("date")
    rows = (
        bars.select(*KEY, "close", "preclose")
        .sort("date")
        .join_asof(factors, on="date", by="code", strategy="backward", check_sortedness=False)
        .sort(KEY)
        .with_columns(
            prev_close=pl.col("close").shift(1).over("code"),
            step=pl.col("factor").fill_null(1.0) / pl.col("factor").fill_null(1.0).shift(1).over("code"),
        )
        .collect()
        .join(found.filter(pl.col("preclose_source").is_in([1, 2])), on=KEY)
    )
    half_up = ((pl.col("prev_close") / pl.col("step") / 10 + 0.5).floor() * 10).cast(pl.Int64)
    rule = pl.when(pl.col("preclose_source") == 1).then(pl.col("prev_close").cast(pl.Int64)).otherwise(half_up)
    return (
        rows.with_columns(rule=rule)
        .filter(pl.col("preclose") != pl.col("rule"))
        .select(*KEY, "preclose_source", "preclose", "rule")
        .sort(KEY)
    )


def limit_rows(issues: pl.DataFrame, found: pl.DataFrame) -> pl.DataFrame:
    """issues with each limit_breach detail's preclose_derived replaced by its bar's preclose_source."""
    breaches = issues.filter(pl.col("kind") == "limit_breach")
    if breaches.height == 0:
        return issues
    breaches = breaches.join(found, on=KEY, how="left", maintain_order="left")
    details = [_detail(d, s) for d, s in breaches.select("detail", "preclose_source").iter_rows()]
    rewritten = breaches.with_columns(detail=pl.Series(details, dtype=pl.String)).select(issues.columns)
    return pl.concat([issues.filter(pl.col("kind") != "limit_breach"), rewritten])


def _detail(text: str | None, source: int | None) -> str | None:
    """The detail with preclose_source in place of preclose_derived; none stays none (a void the check did not make)."""
    if text is None:
        return None
    detail = json.loads(text)
    detail.pop("preclose_derived", None)
    return encode(detail | {"preclose_source": source})
