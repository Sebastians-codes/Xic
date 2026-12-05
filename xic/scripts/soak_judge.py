#!/usr/bin/env python3
"""What a soak's CSV says: nothing grown, nothing stalled. Run by soak.py at
its end, or by `soak.sh --judge CSV`."""

import csv
import statistics
import sys

# What may grow over the loaded part of a run, how much more than at the idle
# start the idle end may hold, and what counts as a stall.
LIMITS = {
    "private_mib": 30.0,
    "idle_private_mib": 40.0,
    "fds": 10.0,
    "idle_fds": 4.0,
    "gpu_mib": 100.0,
    "widest_ms": 250.0,
    "dump_ms": 1000.0,
}
# Fewer loaded samples than this say nothing of growth.
ENOUGH = 6


def number(row, name):
    """The column of a row, or None where it holds nothing."""
    text = row.get(name) or ""
    return float(text) if text else None


def column(rows, name):
    return [v for v in (number(r, name) for r in rows) if v is not None]


def growth(rows, name):
    """How much a column's median rose from the first third of the loaded
    samples to the last, the first fifth left out as warming up."""
    rows = rows[len(rows) // 5 :]
    values = column(rows, name)
    if len(values) < ENOUGH:
        return None
    third = len(values) // 3
    return statistics.median(values[-third:]) - statistics.median(values[:third])


def stalls(rows, limits):
    for row in rows:
        at = f"at {row['seconds']} s"
        shown, widest = number(row, "pace_shown"), number(row, "pace_widest_ms")
        if shown == 0:
            yield f"{at} a fresh window was shown no frame"
        elif widest is not None and widest > limits["widest_ms"]:
            yield f"{at} frames stalled for {widest:.0f} ms"
        dump = number(row, "dump_ms")
        if dump is not None and dump > limits["dump_ms"]:
            yield f"{at} xic took {dump:.0f} ms to answer"
        if number(row, "died"):
            yield f"{at} {row['died']} clients that were to stay had ended"
        if number(row, "x11_ends"):
            yield f"{at} X11 had ended {row['x11_ends']} times"
        if number(row, "errors"):
            yield f"{at} xic had logged {row['errors']} errors"


def judge(rows, limits=LIMITS):
    """Why the run failed; nothing if it passed."""
    load = [r for r in rows if r["phase"] == "load"]
    idle = {r["phase"]: r for r in rows if r["phase"].startswith("idle")}
    if not load:
        return ["no sample under load"]
    found = []
    for name in ("private_mib", "fds", "gpu_mib"):
        grown = growth(load, name)
        if grown is not None and grown > limits[name]:
            found.append(f"{name} grew by {grown:.1f} under load")
    if "idle-start" in idle and "idle-end" in idle:
        for name, limit in (("private_mib", "idle_private_mib"), ("fds", "idle_fds")):
            before = number(idle["idle-start"], name)
            after = number(idle["idle-end"], name)
            if before is None or after is None:
                continue
            if after - before > limits[limit]:
                found.append(f"{name} idle: {before:.1f} at the start, {after:.1f} at the end")
    else:
        found.append("the run did not reach its idle end")
    found.extend(stalls(load, limits))
    return found


def limits_of(text):
    """LIMITS with those `text` names as `name=value`, spaces between."""
    limits = dict(LIMITS)
    for word in text.split():
        name, _, value = word.partition("=")
        if name not in limits:
            raise SystemExit(f"soak: no limit called {name!r}")
        limits[name] = float(value)
    return limits


def main(path, limits=""):
    with open(path, newline="") as file:
        rows = list(csv.DictReader(file))
    found = judge(rows, limits_of(limits))
    load = [r for r in rows if r["phase"] == "load"]
    for name in ("private_mib", "fds", "gpu_mib", "pace_widest_ms"):
        values = column(load, name)
        if values:
            grown = growth(load, name)
            said = "" if grown is None else f", grown {grown:+.1f}"
            print(f"soak: {name}: {min(values):.1f} to {max(values):.1f}{said}")
    for why in found:
        print(f"soak: FAIL {why}")
    print(f"soak: {'FAIL' if found else 'PASS'}, {len(load)} samples under load, {path}")
    return 1 if found else 0


if __name__ == "__main__":
    import os

    sys.exit(main(sys.argv[1], os.environ.get("XIC_SOAK_LIMITS", "")))
