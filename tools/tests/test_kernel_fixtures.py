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
