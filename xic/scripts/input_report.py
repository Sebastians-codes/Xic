#!/usr/bin/env python3
"""How long the mouse's reports take through xic, from its latency trace.

    input_report.py LOG

From the kernel's time of the oldest report of a read to when it was written
to the clients. Not what the game then does with it.
"""

import sys


def delays(lines):
    """(kernel to read, kernel to sent, reports) of each read, in us."""
    found = []
    read = None
    moved = False
    for line in lines:
        words = line.split()
        if len(words) < 3 or words[0] != "latency":
            continue
        try:
            at, stage = int(words[1]), words[2]
            if stage == "evdev":
                read = (at, int(words[4]), int(words[3]))
                moved = False
            elif stage in ("relative", "motion"):
                moved = True
            elif stage == "sent" and read and moved:
                asked, first, count = read
                found.append(((asked - first) / 1e3, (at - first) / 1e3, count))
                read = None
        except (ValueError, IndexError):
            continue  # a line cut off as the log was read
    return found


def at(values, share):
    return values[min(len(values) - 1, int(len(values) * share))]


def main(path):
    with open(path, errors="replace") as log:
        lines = log.readlines()
    found = delays(lines)
    if not found:
        print("mouse: no report in this stretch")
        return
    print(f"mouse: {sum(f[2] for f in found)} reports in {len(found)} reads, in microseconds")
    print("                      p50      p99    p99.9      max")
    for name, column in (("kernel to xic", 0), ("kernel to the game", 1)):
        values = sorted(f[column] for f in found)
        shown = [at(values, s) for s in (0.5, 0.99, 0.999)] + [values[-1]]
        print(f"  {name:18}" + "".join(f" {v:8.0f}" for v in shown))
    slow = [l.split() for l in lines if l.startswith("latency ") and " slow " in l]
    for words in slow[:10]:
        print(f"  slow: {' '.join(words[3:5])} took {int(words[5]) / 1e6:.1f} ms")
    dropped = [l.strip() for l in lines if "dropped" in l or "lost" in l]
    for line in dropped[:3]:
        print(f"  {line}")


if __name__ == "__main__":
    main(sys.argv[1])
