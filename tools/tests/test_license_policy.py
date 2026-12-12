"""License policy: GPL, LGPL and AGPL, in any form, are never allowed for a dependency (deny.toml's header).

cargo-deny 0.22 has no deny key for licenses: what deny.toml (and cargo-about's about.toml, which writes the
third-party license file) allows is all that is accepted, so this test fails as soon as either lets in any license id
of the GPL family: GPL-2.0-only, LGPL-2.1-or-later, AGPL-3.0, GPL-2.0 WITH Classpath-exception-2.0, LGPLLR, ...
"""

import re
import tomllib
from pathlib import Path

import pytest

from tools.desktop import licenses

ROOT = Path(__file__).resolve().parents[2]
# Every SPDX id of the family contains "GPL"; no other SPDX id does.
GPL = re.compile(r"GPL", re.IGNORECASE)


def allowed(path: Path) -> list[str]:
    """Each license expression a cargo-deny or cargo-about config accepts, for any crate."""
    config = tomllib.loads(path.read_text(encoding="utf-8"))
    licenses = config.get("licenses", {})
    found = list(licenses.get("allow", [])) + list(config.get("accepted", []))
    for exception in licenses.get("exceptions", []):
        found += exception.get("allow", [])
    for crate in config.values():
        if isinstance(crate, dict):
            for accepted in crate.get("accepted", []):
                found.append(accepted)
    return found


def gpl_family(expressions: list[str]) -> list[str]:
    return [e for e in expressions if GPL.search(e)]


@pytest.mark.parametrize("config", ["deny.toml", "about.toml"])
def test_no_gpl_family_license_is_allowed(config):
    path = ROOT / config
    assert path.exists(), f"{config} is missing"
    expressions = allowed(path)
    assert expressions, f"{config} allows no license at all: is it still read right?"
    assert gpl_family(expressions) == [], f"{config} allows a GPL-family license"


@pytest.mark.parametrize(
    "expression",
    [
        "GPL-2.0",
        "GPL-3.0-only",
        "GPL-2.0-or-later",
        "GPL-2.0+",
        "LGPL-2.1-only",
        "LGPL-3.0-or-later",
        "AGPL-3.0",
        "AGPL-3.0-only",
        "GPL-2.0 WITH Classpath-exception-2.0",
        "GPL-3.0-or-later WITH GCC-exception-3.1",
        "LGPLLR",
        "MIT OR GPL-3.0",
        "lgpl-2.1",
    ],
)
def test_every_gpl_form_is_caught(expression):
    assert gpl_family([expression]) == [expression]


@pytest.mark.parametrize(
    "expression",
    ["MIT", "Apache-2.0", "Apache-2.0 WITH LLVM-exception", "MPL-2.0", "BSD-3-Clause", "ISC", "Zlib", "Unicode-3.0"],
)
def test_permissive_and_mpl_pass(expression):
    assert gpl_family([expression]) == []


def test_a_gpl_entry_in_a_config_is_found(tmp_path):
    config = tmp_path / "deny.toml"
    config.write_text(
        '[licenses]\nallow = ["MIT"]\nexceptions = [{ crate = "x", allow = ["LGPL-2.1-or-later"] }]\n', encoding="utf-8"
    )
    assert gpl_family(allowed(config)) == ["LGPL-2.1-or-later"]


def test_npm_packages_follow_the_same_policy():
    """The npm packages in the pages: about.toml's licenses plus licenses.NPM_EXTRA, never one of the GPL family."""
    assert gpl_family(licenses.NPM_EXTRA) == []
    assert licenses.licensed("MIT")
    assert licenses.licensed("(MIT OR Apache-2.0)")
    assert licenses.licensed("0BSD")
    assert licenses.licensed("MIT AND BSD-3-Clause")
    assert licenses.licensed("GPL-3.0 OR MIT")  # MIT may be chosen
    assert not licenses.licensed("GPL-3.0-only")
    assert not licenses.licensed("LGPL-2.1-or-later")
    assert not licenses.licensed("MIT AND AGPL-3.0")
    assert not licenses.licensed("(MIT OR Apache-2.0) AND GPL-2.0-only")
    assert not licenses.licensed("MPL-2.0")  # crate by crate only, and no npm package has an exception
    assert not licenses.licensed(None)
