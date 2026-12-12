"""The wq-kernels fixtures: every operator has cases, and the Python results the Rust tests must reproduce bit for bit
meet the naive definitions of tests/ops/reference.py."""

import numpy as np
import pytest

from tests.ops.reference import REGISTRY, per_valid, sma
from tests.ops.test_reference import EXACT, assert_close
from tools.diff.kernel_fixtures import write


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
