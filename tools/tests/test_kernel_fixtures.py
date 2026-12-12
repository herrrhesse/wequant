"""The wq-kernels fixtures: every operator has cases, and the Python results the Rust tests must reproduce bit for bit
meet the naive definitions of tests/ops/reference.py."""

import json

import numpy as np
import pytest

from tests.ops.reference import REGISTRY, per_valid, sma
from tests.ops.test_reference import EXACT, assert_close
from tools.diff.kernel_fixtures import MIN_COLS, MIN_ROWS, cases, main, write


@pytest.fixture(scope="module")
def fresh(tmp_path_factory):
    out = tmp_path_factory.mktemp("fixtures")
    return out, write(out)


def test_the_cases_cover_every_operator(fresh):
    from wequant.ops import __all__

    assert {c["op"] for c in fresh[1]} == set(__all__)


def test_the_results_meet_the_naive_references(fresh):
    """Exact for the operators tests/ops/test_reference.py holds exact, else within its tolerance, scaled per stock
    (per date for the cross sections) so that a column of large values does not loosen the others'."""
    out, found = fresh
    grids = {p.stem.removeprefix("input-"): np.load(p) for p in out.glob("input-*.npy")}
    for c in found:
        args = [grids[a] if isinstance(a, str) else a for a in c["args"]]
        if c["op"] == "SMA":  # the registry's SMA fixes m from n; the cases give m
            n, m = c["params"]
            expected = per_valid(lambda v, n=n, m=m: sma(v, n, m), *args)
        else:
            expected = REGISTRY[c["op"]].reference(*args, **({"n": c["params"][0]} if c["params"] else {}))
        result = np.load(out / f"{c['name']}.npy")
        if c["op"] in EXACT:
            np.testing.assert_array_equal(result, expected, err_msg=c["name"])
            continue
        arrays = np.broadcast_arrays(result, expected, *(np.asarray(a, dtype=float) for a in args))
        axis = 0 if c["op"].startswith("CS_") else 1
        for k in range(result.shape[axis]):
            assert_close(*(a.take(k, axis=axis) for a in arrays[:2]), [a.take(k, axis=axis) for a in arrays[2:]])


def test_a_grid_of_any_shape_from_the_minimum_up_gets_every_case(tmp_path):
    found = write(tmp_path, seed=777, rows=MIN_ROWS, cols=40)
    assert np.load(tmp_path / "input-prices.npy").shape == (MIN_ROWS, 40)
    assert [c["name"] for c in found] == [c["name"] for c in cases()]


def test_a_smaller_grid_is_refused_with_the_minimum(tmp_path):
    with pytest.raises(ValueError, match=f"at least {MIN_ROWS} rows and {MIN_COLS} columns, not {MIN_ROWS} x 13"):
        write(tmp_path, rows=MIN_ROWS, cols=13)


def test_the_command_records_its_seed_and_shape_in_cases_json(tmp_path):
    main(["--out", str(tmp_path / "f"), "--seed", "777", "--rows", "52", "--cols", "15"])
    document = json.loads((tmp_path / "f" / "cases.json").read_text(encoding="utf-8"))
    assert (document["seed"], document["shape"]) == (777, [52, 15])


def test_the_command_refuses_a_smaller_grid_before_it_writes(tmp_path, capsys):
    with pytest.raises(SystemExit) as stop:
        main(["--out", str(tmp_path / "f"), "--rows", "50"])
    assert stop.value.code == 2 and "at least 51 rows" in capsys.readouterr().err
    assert list(tmp_path.iterdir()) == []
