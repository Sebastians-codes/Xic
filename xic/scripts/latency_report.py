#!/usr/bin/env python3
"""Puts together what latency.sh or latency-tty.sh noted, all on
CLOCK_MONOTONIC: the motions sent (`NAME.inject`, absent on the tty, where
the kernel's own times stand in), xic's trace (`latency ...` lines of its
log, XIC_DEBUG=latency) and the answering window's lines
(`NAME.responder`, from `xic-bench --latency`). Prints a report per phase.

    latency_report.py DIR XIC_LOG

Sparse phases (motions apart) follow each motion through every stage:
  host     sent by us -> read by xic (nested: the host compositor's share;
           tty: the kernel's time of the report -> read by xic)
  loop     read by xic -> written to the client's socket
  deliver  written -> heard by the client
  client   heard -> the client's commit of a picture with it
  back     the client's commit -> read by xic
  compose  read by xic -> its picture composed and handed on
  display  composed -> shown, as the display or host said (nested on
           NVIDIA split at the GPU's fence: drawn, then shown by the host)
  total    the motion sent (or the kernel's time) -> shown
A flood phase counts what arrived at each stage and how late, and how old
the newest motion in each shown picture was."""

import bisect
import os
import sys

# Nested, the host's share split at the time it stamped the motion with
# (milliseconds, so to a millisecond): made is our sending -> that stamp,
# carried is that stamp -> read by xic. The protocol leaves the base of
# wl_pointer's time open: this holds only for a host that stamps in
# milliseconds of CLOCK_MONOTONIC, as KWin does; with another, made and
# carried mean nothing (the other stages do not use the stamp).
SPLIT = ["made", "carried"]
# Display split where the GPU said the frame was drawn (nested on NVIDIA,
# where the loop hears of the fence): drawn, then the host's or display's.
DISPLAY = ["drawn", "shown"]
STAGES = ["host", "loop", "deliver", "client", "back", "compose", "display", "total"]
# On the tty, a flick's start: a report after this long without one.
STILL = 50_000_000


def ms(ns):
    return ns / 1e6


def stats(values):
    """n, median, p95, p99, max in ms."""
    if not values:
        return "    -"
    values = sorted(values)

    def at(share):
        return values[min(len(values) - 1, int(len(values) * share))]

    return "%5d %7.2f %7.2f %7.2f %7.2f" % (
        len(values),
        ms(at(0.5)),
        ms(at(0.95)),
        ms(at(0.99)),
        ms(values[-1]),
    )


def read_xic(path):
    """{stage: [(ns, fields)]} of the trace lines, sorted by time."""
    stages = {}
    with open(path, errors="replace") as log:
        for line in log:
            words = line.split()
            if len(words) < 3 or words[0] != "latency" or not line.endswith("\n"):
                continue
            try:
                at = int(words[1])
            except ValueError:
                continue
            stages.setdefault(words[2], []).append((at, words[3:]))
    for lines in stages.values():
        lines.sort(key=lambda l: l[0])
    return stages


def read_lines(path):
    if not os.path.exists(path):
        return []
    with open(path) as lines:
        return [l.split() for l in lines if l.endswith("\n")]


class Window:
    """A sorted run of (ns, ...) to find the first at or after a time in."""

    def __init__(self, lines, start=None, end=None):
        self.lines = [l for l in lines if (start is None or l[0] >= start)
                      and (end is None or l[0] <= end)]
        self.times = [l[0] for l in self.lines]

    def last(self, at):
        index = bisect.bisect_right(self.times, at)
        return self.lines[index - 1] if index > 0 else None

    def first(self, at):
        index = bisect.bisect_left(self.times, at)
        return self.lines[index] if index < len(self.lines) else None

    def __len__(self):
        return len(self.lines)


def responder(name, folder):
    recv, commits, shown = [], [], {}
    for words in read_lines(f"{folder}/{name}.responder"):
        if words[0] == "recv":
            recv.append((int(words[1]), int(words[2])))
        elif words[0] == "commit":
            commits.append((int(words[1]), int(words[2]), int(words[3])))
        elif words[0] == "shown":
            shown[int(words[1])] = (int(words[2]), int(words[3]))
    return recv, commits, shown


def sources(name, folder, xic):
    """When each motion started, and its kind: sent by us, or the kernel's
    time of each evdev report on the tty."""
    sent = [(int(w[1]),) for w in read_lines(f"{folder}/{name}.inject")]
    if sent:
        return sent, "sent"
    # On the tty: each read of the devices: the kernel's times of its first
    # and last report, when it was read, and how many it had.
    kernel = []
    for at, fields in xic.get("evdev", []):
        kernel.append((int(fields[1]), at, int(fields[0]), int(fields[2])))
    return kernel, "kernel"


# How long before the window notes a commit xic may have read it: the window
# notes it only once written.
EARLY = 2_000_000
# And how much later at most: a commit with no line of xic's that close (the
# window's first, before the phase) is left unpaired.
LATE = 100_000_000


def pair_commits(commits, xic_commits):
    """{picture: xic's line for it}: the window's commits and xic's commit
    lines, each taken once, in order, a line counting as many commits as it
    says. Commits come milliseconds apart, so the first unused line from
    EARLY before the window's note to LATE after is that commit's."""
    lines = [line for line in xic_commits.lines for _ in range(int(line[1][1]))]
    paired, at = {}, 0
    for noted, picture, _ in commits.lines:
        while at < len(lines) and lines[at][0] < noted - EARLY:
            at += 1
        if at < len(lines) and lines[at][0] <= noted + LATE:
            paired[picture] = lines[at]
            at += 1
    return paired


def follow(t0, floor, xic, recv, commits, shown):
    """The stages of one motion that started at t0, matched in order: each
    stage's line is the first at or after t0 that the motion before did not
    take (`floor`, updated). None where it is lost."""
    inputs = xic["inputs"].first(max(t0, floor["input"]))
    if not inputs:
        return None
    floor["input"] = inputs[0] + 1
    # xic notes "sent" once every client is written to, so the window may
    # have heard it a moment before: written is whichever came first.
    heard = recv.first(max(inputs[0], floor["heard"]))
    if not heard:
        return None
    floor["heard"] = heard[0] + 1
    sent = xic["sent"].first(inputs[0])
    sent = (min(sent[0], heard[0]),) if sent else heard
    # The first picture with it that was shown; those replaced before were
    # discarded.
    later = commits.lines[bisect.bisect_left(commits.times, heard[0]):]
    commit = next((c for c in later if c[2] >= heard[1] and c[1] in shown), None)
    if not commit:
        return None
    # xic's reading of that commit, paired once for all (`paired`): a picture
    # may answer several motions.
    back = floor["paired"].get(commit[1])
    if not back:
        return None
    composed = xic["composed"].first(back[0])
    at = shown.get(commit[1])
    if not composed:
        return None
    committed = min(commit[0], back[0])
    marks = [t0, inputs[0], sent[0], heard[0], committed, back[0], composed[0], at[0]]
    found = {stage: marks[i + 1] - marks[i] for i, stage in enumerate(STAGES[:-1])}
    found["total"] = at[0] - t0
    gpu = xic["gpu"].first(composed[0])
    if gpu and gpu[0] <= at[0]:
        found["drawn"], found["shown"] = gpu[0] - composed[0], at[0] - gpu[0]
    host = xic["host"].first(max(t0, floor["host"]))
    if host and host[0] <= inputs[0]:
        floor["host"] = host[0] + 1
        stamp = unwrapped(int(host[1][0]), t0)
        found["made"], found["carried"] = stamp - t0, inputs[0] - stamp
    # The longest turn of xic's since it last traced: whether xic was busy
    # while the motion waited.
    wake = xic["wake"].last(inputs[0])
    if wake and len(wake[1]) > 5:
        found["busiest"] = [int(n) for n in wake[1][3:6]]
    return found


def unwrapped(milliseconds, near):
    """A 32-bit millisecond stamp as nanoseconds of the clock `near` is on."""
    near_ms = near // 1_000_000
    full = near_ms - ((near_ms - milliseconds) % (1 << 32))
    if near_ms - full > 1 << 31:
        full += 1 << 32
    return full * 1_000_000


def sparse(name, starts, xic, recv, commits, shown):
    found = {stage: [] for stage in STAGES + SPLIT + DISPLAY}
    lost, held = 0, 0
    why = {"in a turn waiting for a CPU": 0, "in a turn on a CPU": 0,
           "in a turn blocked in the kernel": 0, "not in a long turn": 0}
    paired = pair_commits(commits, xic["commit"])
    floor = {"input": 0, "heard": 0, "host": 0, "paired": paired}
    for start in starts:
        stages = follow(start[0], floor, xic, recv, commits, shown)
        if stages is None:
            lost += 1
            continue
        for stage, value in stages.items():
            if stage in found:
                found[stage].append(value)
        # Held up on the way to xic: was xic in one long turn meanwhile, and
        # what was it doing?
        carried = stages.get("carried", 0)
        if carried > 5_000_000:
            held += 1
            turn, ran, waited = stages.get("busiest", [0, 0, 0])
            if turn < carried // 2:
                why["not in a long turn"] += 1
            elif waited >= turn // 2:
                why["in a turn waiting for a CPU"] += 1
            elif ran >= turn // 2:
                why["in a turn on a CPU"] += 1
            else:
                why["in a turn blocked in the kernel"] += 1
    print(f"{len(starts)} motions, {lost} not followed to the screen")
    if held:
        reasons = ", ".join(f"{why} {n}" for why, n in why.items() if n)
        print(f"{held} reached xic over 5 ms after the host stamped them; xic was {reasons}")
    print("stage        n  median     p95     p99     max  (ms)")
    for stage in STAGES:
        print(f"{stage:8} {stats(found[stage])}")
        parts = {"host": SPLIT, "display": DISPLAY}.get(stage, [])
        for part in parts:
            if found[part]:
                print(f"  {part:6} {stats(found[part])}")


def flood(name, starts, xic, recv, commits, shown):
    # What came before the first motion sent is not of the flood.
    inputs = [i for i in xic["inputs"].lines if i[0] >= starts[0][0]]
    recv = Window([r for r in recv.lines if r[0] >= starts[0][0]])
    span = (starts[-1][0] - starts[0][0]) / 1e9 if len(starts) > 1 else 0
    print(f"{len(starts)} motions sent in {span:.2f} s "
          f"({len(starts) / span if span else 0:.0f}/s)")
    print(f"xic read {len(inputs)}, the client heard {len(recv.lines)}, "
          f"in {len(commits.lines)} pictures, {len(shown)} shown")
    sents = xic["sent"].lines
    sizes = [int(f[0]) for _, f in sents]
    if sizes:
        print(f"written to clients in {len(sizes)} turns, up to {max(sizes)} motions in one")
    wakes = [int(f[0]) for _, f in xic["wake"].lines]
    if wakes:
        print(f"xic woke {len(wakes)} times while flooded")
    # In order, while every motion arrives: how late each was read and heard.
    late_read = [i[0] - s[0] for s, i in zip(starts, inputs)]
    late_heard = [r[0] - s[0] for s, r in zip(starts, recv.lines)]
    first_heard = recv.lines[0][1] if recv.lines else 1
    hosts = [h for h in xic["host"].lines if h[0] >= starts[0][0]]
    late_made = [unwrapped(int(h[1][0]), s[0]) - s[0] for s, h in zip(starts, hosts)]
    print("stage        n  median     p95     p99     max  (ms)")
    if late_made:
        print(f"{'made':8} {stats(late_made)}  the host's stamp, to a ms")
    print(f"{'read':8} {stats(late_read)}")
    print(f"{'heard':8} {stats(late_heard)}")
    if len(inputs) != len(starts):
        print("(counts differ: lateness above pairs motions by order and is rough)")
    # How old the newest motion in each shown picture was.
    ages = []
    for at, picture, count in commits.lines:
        when = shown.get(picture)
        index = count - first_heard
        if when and 0 <= index < len(starts):
            ages.append(when[0] - starts[index][0])
    print(f"{'age':8} {stats(ages)}  newest motion in a shown picture")
    flooded = [i for i in inputs if i[0] <= starts[-1][0]]
    gaps = [b[0] - a[0] for a, b in zip(flooded, flooded[1:])]
    if gaps:
        print(f"longest time between two motions read by xic: {ms(max(gaps)):.2f} ms")
    print("(the window is paced: it draws on frame callbacks, as a game does)")


def machine(name, folder):
    """What the phase's .machine file says of the machine and the priorities."""
    path = f"{folder}/{name}.machine"
    if os.path.exists(path):
        with open(path) as said:
            for line in said:
                print(f"    {line.rstrip()}")


def heard_from(inputs, reads, heard_at):
    """The read whose report the window heard at `heard_at`: xic's last input
    before that, and the device read it came from. None before any."""
    got = bisect.bisect_right(inputs.times, heard_at) - 1
    if got < 0:
        return None
    read_times = [r[1] for r in reads]
    read = bisect.bisect_right(read_times, inputs.lines[got][0]) - 1
    return reads[read] if read >= 0 else None


def tty(name, reads, xic, recv, commits, shown, log):
    """The machine's own mouse: flick starts followed through every stage
    from the kernel's time of their first report, and the bursts counted.
    The phase starts with the read the window first heard: motion before went
    to whatever had the pointer while the window came up. The window's
    motions and xic's inputs are paired by time, never by count: the window
    also hears a few motions xic makes itself, not from the mouse."""
    # phase() reports a window that heard nothing before coming here; this
    # holds without it too.
    first = heard_from(xic["inputs"], reads, recv.lines[0][0]) if recv.lines else None
    if first:
        reads = [r for r in reads if r[1] >= first[1]]
    if not reads or not recv.lines:
        print("the window heard no motion: nothing to follow")
        return
    starts, last = [], None
    for begun, read, count, newest in reads:
        if last is None or begun - last >= STILL:
            starts.append((begun,))
        last = newest
    print("flick starts (a report after 50 ms of none), from the kernel's time of it:")
    sparse(name, starts, xic, recv, commits, shown)
    reports = sum(r[2] for r in reads)
    span = (reads[-1][3] - reads[0][0]) / 1e9 if len(reads) > 1 else 0
    print(f"{reports} reports in {len(reads)} reads over {span:.1f} s, up to "
          f"{max(r[2] for r in reads)} in one read")
    print("stage        n  median     p95     p99     max  (ms)")
    print(f"{'newest':8} {stats([r[1] - r[3] for r in reads])}  a read's last report -> read")
    print(f"{'oldest':8} {stats([r[1] - r[0] for r in reads])}  a read's first report -> read")
    # Pictures: each commit's newest motion, the moment the window heard it,
    # back through xic's input to the read and the kernel's time.
    heard_at = {count: at for at, count in recv.lines}
    ages = []
    for _, picture, count in commits.lines:
        when, at = shown.get(picture), heard_at.get(count)
        read = heard_from(xic["inputs"], reads, at) if when and at else None
        if read:
            ages.append(when[0] - read[3])
    print(f"{'age':8} {stats(ages)}  newest report in a shown picture -> its flip")
    lost = [l for l in open(log, errors="replace") if "events lost, read too late" in l]
    print(f"xic said the kernel dropped events {len(lost)} times in the whole run"
          f"{': ' + lost[-1].strip() if lost else ''}")


def long_turns(wakes):
    """What xic's turns of 20 ms or more were doing, from its wake lines."""
    kinds = {"waiting for a CPU": [], "on a CPU": [], "blocked in the kernel": []}
    for _, fields in wakes.lines:
        if len(fields) < 6 or int(fields[3]) < 20_000_000:
            continue
        turn, ran, waited = (int(n) for n in fields[3:6])
        if waited >= turn // 2:
            kinds["waiting for a CPU"].append(turn)
        elif ran >= turn // 2:
            kinds["on a CPU"].append(turn)
        else:
            kinds["blocked in the kernel"].append(turn)
    said = [f"{len(t)} {kind} (longest {ms(max(t)):.0f} ms)" for kind, t in kinds.items() if t]
    print(f"    xic's turns of 20 ms or more: {', '.join(said) if said else 'none'}")


def phase(name, folder, xic, log):
    starts, kind = sources(name, folder, xic)
    recv, commits, shown = responder(name, folder)
    if not starts or not recv:
        print(f"\n## {name}: nothing to report ({len(starts)} motions, {len(recv)} heard)")
        return
    if kind == "kernel":
        # The reads span every phase: this one is while its window ran.
        begin = min(recv[0][0], commits[0][0] if commits else recv[0][0]) - 200_000_000
        end = max(recv[-1][0], commits[-1][0] if commits else 0) + 200_000_000
    else:
        begin = min(starts[0][0], recv[0][0]) - 200_000_000
        end = max(starts[-1][0], recv[-1][0]) + 1_000_000_000
    # A tty mouse gives xic a relative and an absolute input for each
    # report; the window answers one of them.
    kind_of = "relative" if "relative" in name else "motion"
    window = {
        "inputs": Window(xic.get(kind_of, []), begin, end),
        "sent": Window(xic.get("sent", []), begin, end),
        "commit": Window(xic.get("commit", []), begin, end),
        "composed": Window(xic.get("composed", []), begin, end),
        "wake": Window(xic.get("wake", []), begin, end),
        "host": Window(xic.get("host", []), begin, end),
        "gpu": Window(xic.get("gpu", []), begin, end),
    }
    recv_window = Window(recv)
    commit_window = Window(commits)
    print(f"\n## {name}")
    machine(name, folder)
    long_turns(window["wake"])
    if kind == "kernel":
        reads = [s for s in starts if begin <= s[1] <= end]
        if reads:
            tty(name, reads, window, recv_window, commit_window, shown, log)
    elif "flood" in name:
        flood(name, starts, window, recv_window, commit_window, shown)
    else:
        sparse(name, starts, window, recv_window, commit_window, shown)


def main(args):
    folder, log = args[0], args[1]
    xic = read_xic(log)
    names = sorted(
        {f[: -len(".responder")] for f in os.listdir(folder) if f.endswith(".responder")},
        key=lambda n: os.path.getmtime(f"{folder}/{n}.responder"),
    )
    print("# xic input latency")
    for name in names:
        phase(name, folder, xic, log)


if __name__ == "__main__":
    main(sys.argv[1:])
