"""tools/offline.py runs a command without any network but loopback, or not at all."""

import os
import shutil
import subprocess
import sys

import pytest

from tools import offline


def _sandbox() -> bool:
    if not (shutil.which("unshare") and shutil.which("ip")):
        return False
    return subprocess.run(["unshare", "-rn", "ip", "link", "set", "lo", "up"], capture_output=True).returncode == 0


sandbox = pytest.mark.skipif(not _sandbox(), reason="no network namespace of one's own here (not Linux, or forbidden)")


@sandbox
def test_what_a_command_starts_has_this_computer_and_nothing_else():
    ask = "from tools.offline import ways; print(ways())"  # ways() starts a process of its own
    run = [sys.executable, "-m", "tools.offline", sys.executable, "-c", ask]
    assert subprocess.run(run, capture_output=True, text=True, check=True).stdout == "(True, False)\n"


@sandbox
def test_the_command_runs_as_the_user_and_may_open_no_more_than_the_user(tmp_path):
    closed = tmp_path / "closed"
    closed.write_text("x")
    closed.chmod(0)
    ask = f"import os; print(os.getuid(), os.access({str(closed)!r}, os.R_OK))"
    run = [sys.executable, "-m", "tools.offline", sys.executable, "-c", ask]
    found = subprocess.run(run, capture_output=True, text=True, check=True).stdout
    assert found == f"{os.getuid()} {os.getuid() == 0}\n"


@sandbox
def test_the_command_ends_with_its_own_exit_code():
    run = [sys.executable, "-m", "tools.offline", sys.executable, "-c", "raise SystemExit(7)"]
    assert subprocess.run(run).returncode == 7


@pytest.mark.parametrize("ways", [(True, True), (False, False)])
def test_nothing_runs_with_a_network_within_reach_or_without_loopback(monkeypatch, ways):
    ran = []
    monkeypatch.setattr(offline.subprocess, "run", lambda *args, **kwargs: None)
    monkeypatch.setattr(offline.os, "execvp", lambda *args: ran.append(args))
    monkeypatch.setattr(offline, "ways", lambda: ways)
    with pytest.raises(SystemExit, match="nothing was run"):
        offline.main([offline.INSIDE, "1000:1000", "true"])
    assert ran == []
