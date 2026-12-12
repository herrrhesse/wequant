"""The committed wq-kernels fixtures are what the Python operators give now (regenerate with
uv run python -m tools.diff.kernel_fixtures); LN may differ in its last bit on another CPU or platform."""

import json

import numpy as np
import pytest

from tools.diff.kernel_fixtures import OUT, write


@pytest.fixture(scope="module")
def fresh(tmp_path_factory):
    out = tmp_path_factory.mktemp("fixtures")
    return out, write(out)


def test_the_cases_cover_every_operator(fresh):
    from wequant.ops import __all__

    assert {c["op"] for c in fresh[1]} == set(__all__)


def test_the_committed_fixtures_are_the_python_results_now(fresh):
    out, cases = fresh
    assert sorted(p.name for p in out.iterdir()) == sorted(p.name for p in OUT.iterdir())
    for c in cases:
        now, kept = np.load(out / f"{c['name']}.npy"), np.load(OUT / f"{c['name']}.npy")
        if c["libm"]:
            np.testing.assert_array_max_ulp(now[np.isfinite(kept)], kept[np.isfinite(kept)], maxulp=1)
            assert np.array_equal(np.isnan(now), np.isnan(kept)), c["name"]
        else:
            assert np.array_equal(now.view(np.uint64), kept.view(np.uint64)), c["name"]
    assert json.loads((out / "cases.json").read_text("utf-8")) == json.loads((OUT / "cases.json").read_text("utf-8"))


def test_the_fixtures_agree_with_the_naive_references():
    """Exact or close as tests/ops/test_reference.py requires: wq-kernels, bit for bit the fixtures, so meets the
    definitions in tests/ops/reference.py on the fixtures' grids too."""
    from tests.ops.reference import REGISTRY, per_valid, sma
    from tests.ops.test_reference import EXACT, assert_close
    from tools.diff.kernel_fixtures import SEED, cases, inputs

    grids = inputs(np.random.default_rng(SEED))
    for c in cases():
        args = [grids[a] if isinstance(a, str) else a for a in c["args"]]
        if c["op"] == "SMA":  # the registry's SMA fixes m from n; the fixtures give m
            n, m = c["params"]
            expected = per_valid(lambda v, n=n, m=m: sma(v, n, m), *args)
        else:
            expected = REGISTRY[c["op"]].reference(*args, **({"n": c["params"][0]} if c["params"] else {}))
        kept = np.load(OUT / f"{c['name']}.npy")
        if c["op"] in EXACT:
            np.testing.assert_array_equal(kept, expected, err_msg=c["name"])
            continue
        # One stock (or date) at a time, so the tolerance scales with its own values, not the grid's largest.
        arrays = [*np.broadcast_arrays(kept, expected, *(np.asarray(a, dtype=float) for a in args))]
        axis = 0 if c["op"].startswith("CS_") else 1
        for k in range(kept.shape[axis]):
            assert_close(*(a.take(k, axis=axis) for a in arrays[:2]), [a.take(k, axis=axis) for a in arrays[2:]])
