"""How far a long job is: each stage's part of the whole by its expected seconds, and the seconds left."""

from __future__ import annotations

MIN_ELAPSED = 15.0  # seconds before any time left is shown: the first requests say too little about the pace
MIN_DONE = 0.02  # the share done before any time left is shown


class Shares:
    """The whole from start to 1 split among the stages, in order, by their expected seconds."""

    def __init__(self, expected: dict[str, float], start: float = 0.0):
        total, at, self.bounds = sum(expected.values()), start, {}
        for stage, seconds in expected.items():
            width = (1.0 - start) * seconds / total if total else 0.0
            self.bounds[stage] = (at, at + width)
            at += width

    def at(self, stage: str, part: float) -> float:
        """The whole's share done when stage is part done (0 to 1)."""
        low, high = self.bounds[stage]
        return low + (high - low) * min(max(part, 0.0), 1.0)


def seconds_left(done: float, elapsed: float) -> int | None:
    """Seconds left at the pace so far; None while too little is done or has passed to tell."""
    if elapsed < MIN_ELAPSED or done < MIN_DONE:
        return None
    return round(elapsed * (1.0 - done) / done)
