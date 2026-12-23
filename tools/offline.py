"""Run a command, and every process it starts, where no network exists but this computer's own loopback (Linux):

  python -m tools.offline cargo test -p wq-source

It runs in a network namespace of its own (unshare, no root needed), as the user who asked. Before the command starts, a process started there
shows that it reaches this computer and nothing else; otherwise nothing runs. For work on whatever downloads from
BaoStock, on top of wq-source's guard. Limits such as systemd-run's go around it, not inside.
"""

from __future__ import annotations

import os
import subprocess
import sys

INSIDE = "--inside"
# Addresses reserved for documentation. Connecting a datagram socket only looks for a way there and sends nothing.
PROBE = """
import socket
def way(family, host):
    with socket.socket(family, socket.SOCK_DGRAM) as s:
        try:
            s.connect((host, 9))
        except OSError:
            return False
        return True
print(way(socket.AF_INET, "127.0.0.1"), way(socket.AF_INET, "192.0.2.1"), way(socket.AF_INET6, "2001:db8::1"))
"""


def ways() -> tuple[bool, bool]:
    """Whether a process started here has a way to this computer, and one to any other."""
    said = subprocess.run([sys.executable, "-c", PROBE], capture_output=True, text=True, check=True).stdout.split()
    here, *outside = [word == "True" for word in said]
    return here, any(outside)


def main(argv: list[str]) -> None:
    if not argv:
        sys.exit("usage: python -m tools.offline COMMAND [ARGUMENT...]")
    if argv[0] != INSIDE:
        me = f"{os.getuid()}:{os.getgid()}"
        os.execvp("unshare", ["unshare", "-rn", sys.executable, "-m", "tools.offline", INSIDE, me, *argv])
    (user, group), command = argv[1].split(":"), argv[2:]
    subprocess.run(["ip", "link", "set", "lo", "up"], check=True)
    if ways() != (True, False):
        sys.exit("tools.offline: a network is still within reach; nothing was run")
    # Root in here, which setting loopback up takes, may open every file of the user's: not what a test expects.
    os.execvp("unshare", ["unshare", f"--map-user={user}", f"--map-group={group}", *command])


if __name__ == "__main__":
    main(sys.argv[1:])
