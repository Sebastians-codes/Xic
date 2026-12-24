#!/usr/bin/env python3
"""Frame pacing from xic's frame trace (XIC_DEBUG=frames, server/frame_trace.rs).

    frames_report.py LOG [PHASES]

PHASES has a line `NAME START_US END_US` for each stretch to report on
(CLOCK_MONOTONIC microseconds, as the trace has them); without it the whole
log is one. For each, the game is the surface that changed most often (the
largest of those, where several did), and the report gives:

  app       the game's own frame times: between its commits taking effect
  shown     between refreshes that showed a new frame of it: a histogram in
            refreshes and in milliseconds, p50/p99/max, missed refreshes
            (a gap of n refreshes misses n - 1), stalls (over 50 ms or 3
            refreshes), frames never shown
  latency   from the commit asked for to the refresh that showed it, and
            its stages: held (by what the commit waited on first: a fence, a
            fifo barrier, a commit time, or only its turn behind another; a
            commit with no new content, as FIFO clients send, can be the one
            held), from taking effect to shown,
            and that split into effect to picture (xic's wait for its frame;
            0 within one turn of xic's loop, whose clock it reads) and picture
            to shown (drawing, and the display or the host compositor), which
            is to sent (xic's wait for its GPU before the commit goes to the
            display or host) and sent to shown (the display or the host)
  direct    the share of pictures the display showed from the client's
            buffer itself (zero copy: direct scanout on the tty)

With --json the numbers are printed as JSON instead.
"""

import json
import re
import statistics
import sys

LINE = re.compile(r"\] frames: (\w+) (.*)$")
ZERO_COPY = 8
STALL_MS = 50.0


def parse(path):
    """The trace's events, in the order written."""
    events = []
    picture = None
    with open(path, errors="replace") as log:
        for line in log:
            found = LINE.search(line)
            if not found:
                continue
            kind, rest = found.group(1), found.group(2).split()
            try:
                e = event(kind, rest)
            except (ValueError, IndexError):
                continue  # a line cut off as the log was read
            if not e:
                continue
            # A picture's `shows` lines follow its `composed` line.
            if kind == "composed":
                picture = e["picture"]
            elif kind == "shows":
                if picture is None:
                    continue
                e["picture"] = picture
            events.append(e)
    return events


def size(text):
    w, h = text.split("x")
    return int(w) * int(h)


def event(kind, f):
    if kind == "held":
        return {"kind": kind, "t": int(f[0]), "surface": f[1], "why": f[2]}
    if kind == "applied":
        return {"kind": kind, "t": int(f[0]), "surface": f[1], "version": int(f[2]),
                "area": size(f[3])}
    if kind in ("composed", "sent"):
        return {"kind": kind, "t": int(f[0]), "picture": (int(f[2]), int(f[1]))}
    if kind == "shows":
        return {"kind": kind, "surface": f[0], "version": int(f[1]), "area": size(f[2])}
    if kind == "shown":
        return {"kind": kind, "picture": (int(f[1]), int(f[0])), "at": int(f[2]),
                "refresh": int(f[3]), "flags": int(f[4])}
    if kind == "discarded":
        return {"kind": kind, "picture": (int(f[1]), int(f[0]))}
    return None


def pct(values, share):
    if not values:
        return 0.0
    ordered = sorted(values)
    return ordered[min(len(ordered) - 1, int(len(ordered) * share / 100))]


def summary(values):
    return {
        "n": len(values),
        "p50": round(pct(values, 50), 2),
        "p99": round(pct(values, 99), 2),
        "max": round(max(values), 2) if values else 0.0,
    }


def game_of(applied):
    """The surface that changed most often, the largest where they tie closely.
    A commit with no new content is no change: Wine commits a window's own
    surface twice for each frame of the one the game draws in."""
    counts, latest = {}, {}
    for a in applied:
        n, area = counts.get(a["surface"], (0, 0))
        new = latest.get(a["surface"]) != a["version"]
        latest[a["surface"]] = a["version"]
        counts[a["surface"]] = (n + new, max(area, a["area"]))
    if not counts:
        return None
    most = max(n for n, _ in counts.values())
    close = [s for s, (n, _) in counts.items() if n >= most * 0.8]
    return max(close, key=lambda s: counts[s][1])


def analyse(events, start, end):
    """The pacing of the game in [start, end)."""
    # What came long before or after is of other runs; a second before is
    # kept for the commits the first pictures show.
    events = [e for e in events if start - 1_000_000 <= e.get("t", e.get("at", start)) < end]
    applied = [e for e in events if e["kind"] == "applied" and start <= e["t"] < end]
    game = game_of(applied)
    if game is None:
        return {"error": "no commit in this stretch"}
    # When each version of the game took effect, and how long it was held.
    took, asked, held = {}, {}, {}
    # Those of one surface take effect in the order they were made.
    waiting = []
    last_version = None
    for e in events:
        if e["kind"] not in ("held", "applied") or e["surface"] != game:
            continue
        if e["kind"] == "held":
            waiting.append((e["t"], e["why"]))
            continue
        since, why = waiting.pop(0) if waiting else (None, None)
        if since is not None and start <= e["t"] < end:
            held.setdefault(why, []).append((e["t"] - since) / 1e3)
        if e["version"] != last_version and e["version"] not in took:
            took[e["version"]] = e["t"]
            asked[e["version"]] = e["t"] if since is None else since
        last_version = e["version"]
    commits = sorted(t for t in took.values() if start <= t < end)
    app = [(b - a) / 1e3 for a, b in zip(commits, commits[1:])]
    # What each picture held of the game, when it was made and shown.
    composed, sent, holds, shown = {}, {}, {}, {}
    for e in events:
        if e["kind"] == "composed":
            composed[e["picture"]] = e["t"]
        elif e["kind"] == "sent":
            sent.setdefault(e["picture"], e["t"])
        elif e["kind"] == "shows" and e["surface"] == game:
            holds[e["picture"]] = e["version"]
        elif e["kind"] == "shown":
            shown[e["picture"]] = e
    pictures = sorted(
        (s["at"], p) for p, s in shown.items() if start <= s["at"] < end and p in holds
    )
    if not pictures:
        return {"game": game, "app_ms": summary(app), "error": "no picture of it was shown"}
    refresh = statistics.median(shown[p]["refresh"] for _, p in pictures) / 1e6
    direct = sum(1 for _, p in pictures if shown[p]["flags"] & ZERO_COPY)
    new, seen, latency, waited, drawn, whole, gpu, host = [], set(), [], [], [], [], [], []
    stages = []
    previous = None
    for at, p in pictures:
        version = holds[p]
        if version == previous:
            continue
        previous = version
        new.append(at)
        stages.append(stage_of(version, p, at, took, asked, composed, sent))
        if version in seen:
            continue
        seen.add(version)
        if version in took:
            latency.append((at - took[version]) / 1e3)
            whole.append((at - asked[version]) / 1e3)
            if p in composed:
                waited.append((composed[p] - took[version]) / 1e3)
                drawn.append((at - composed[p]) / 1e3)
            if p in composed and p in sent:
                gpu.append((sent[p] - composed[p]) / 1e3)
                host.append((at - sent[p]) / 1e3)
    gaps = [(b - a) / 1e3 for a, b in zip(new, new[1:])]
    report = {
        "game": game,
        "refresh_ms": round(refresh, 3),
        "app_ms": summary(app),
        "app_fps": round(len(app) / (sum(app) / 1e3), 1) if app else 0.0,
        "shown_ms": summary(gaps),
        "shown_fps": round(len(gaps) / (sum(gaps) / 1e3), 1) if gaps else 0.0,
        "pictures": len(pictures),
        "direct_share": round(direct / len(pictures), 3),
        "request_to_shown_ms": summary(whole),
        "latency_ms": summary(latency),
        "held_ms": {w: summary(v) for w, v in sorted(held.items())},
        "effect_to_picture_ms": summary(waited),
        "picture_to_shown_ms": summary(drawn),
        "picture_to_sent_ms": summary(gpu),
        "sent_to_shown_ms": summary(host),
        "never_shown": len([t for v, t in took.items() if start <= t < end and v not in seen]),
    }
    report.update(misses(gaps, refresh, new, stages, start))
    return report


def stage_of(version, picture, at, took, asked, composed, sent):
    """When a frame shown at `at` was asked for, took effect, was drawn and
    went out."""
    return {
        "asked": asked.get(version),
        "took": took.get(version),
        "composed": composed.get(picture),
        "sent": sent.get(picture, composed.get(picture)),
        "at": at,
    }


def blame(before, after, refresh):
    """Who a gap of two or more refreshes before frame `after` is down to: the
    app, when it committed that frame a refresh or more after the one before;
    else xic or the host, with the stage that took longer than the frame
    before's."""
    ms = lambda a, b: (b - a) / 1e3 if a is not None and b is not None else None  # noqa: E731
    app = ms(before["asked"], after["asked"])
    found = {"app_gap_ms": app}
    if app is None or app > 1.5 * refresh:
        found["blame"] = "app"
        return found
    for name, a, b in (("held", "asked", "took"), ("to picture", "took", "composed"),
                       ("to sent", "composed", "sent"), ("sent to shown", "sent", "at")):
        then, now = ms(before[a], before[b]), ms(after[a], after[b])
        if then is not None and now is not None and now - then > refresh / 2:
            found["blame"] = f"{name} +{now - then:.1f} ms"
            return found
    found["blame"] = "xic or host"
    return found


def misses(gaps, refresh, new, stages, start):
    """Refreshes in each gap, the misses they make, and the stalls."""
    if refresh <= 0:
        return {"refreshes": {}, "missed": None, "stalls": [], "late": []}
    counts = {}
    missed = 0
    stalls, late = [], []
    for at, gap, before, after in zip(new[1:], gaps, stages, stages[1:]):
        n = max(1, round(gap / refresh))
        missed += n - 1
        key = str(n) if n < 5 else "5+"
        counts[key] = counts.get(key, 0) + 1
        found = {"at_s": round((at - start) / 1e6, 3), "ms": round(gap, 1)}
        if n > 1:
            found.update(blame(before, after, refresh))
            late.append(found)
        if gap > STALL_MS or n > 3:
            stalls.append(found)
    order = sorted(counts, key=lambda k: int(k.rstrip("+")))
    return {"refreshes": {k: counts[k] for k in order}, "missed": missed, "stalls": stalls,
            "late": late}


def histogram(values, width=1.0, most=40):
    """Lines of a text histogram of milliseconds."""
    bins = {}
    for v in values:
        b = min(round(v / width), most)
        bins[b] = bins.get(b, 0) + 1
    if not bins:
        return []
    top = max(bins.values())
    out = []
    for b in sorted(bins):
        n = bins[b]
        label = f"{b * width:5.1f}+" if b == most else f"{b * width:5.1f}"
        out.append(f"    {label} ms {n:6d} {'#' * max(1 if n else 0, round(n * 40 / top))}")
    return out


def text(name, r, gaps):
    def s(key, v=None):
        v = v or r[key]
        return f"p50 {v['p50']:.2f}  p99 {v['p99']:.2f}  max {v['max']:.2f} ms (n {v['n']})"

    lines = [f"== {name}"]
    if "error" in r and "shown_ms" not in r:
        return lines + [f"  {r['error']}"]
    lines += [
        f"  game surface {r['game']}, refresh {r['refresh_ms']:.3f} ms "
        f"({1e3 / r['refresh_ms']:.1f} Hz)" if r["refresh_ms"] else "  refresh unknown",
        f"  app frames     {r['app_fps']:7.1f} fps  {s('app_ms')}",
        f"  shown frames   {r['shown_fps']:7.1f} fps  {s('shown_ms')}",
        f"  refreshes/gap  {r['refreshes']}  missed {r['missed']}  never shown {r['never_shown']}",
        f"  commit→shown   {s('request_to_shown_ms')}",
    ] + [
        f"    held {w:8s}{s(None, v)}" for w, v in r["held_ms"].items()
    ] + [
        f"  effect→shown   {s('latency_ms')}",
        f"    to picture   {s('effect_to_picture_ms')}",
        f"    to shown     {s('picture_to_shown_ms')}",
        f"      to sent    {s('picture_to_sent_ms')}",
        f"      to shown   {s('sent_to_shown_ms')}",
        f"  direct scanout {r['direct_share'] * 100:.0f}% of {r['pictures']} pictures",
        f"  late frames    {len(r['late'])}"
        + "".join(f"\n    at {x['at_s']:.3f} s: {x['ms']} ms, {x['blame']}" for x in r["late"][:10]),
        f"  stalls         {len(r['stalls'])}"
        + "".join(f"\n    at {x['at_s']:.3f} s: {x['ms']} ms" for x in r["stalls"][:10]),
        "  shown frame times:",
    ]
    return lines + histogram(gaps, width=max(r["refresh_ms"] / 4, 0.5))


def phases(path):
    out = []
    with open(path) as f:
        for line in f:
            parts = line.split()
            if len(parts) == 3:
                out.append((parts[0], int(parts[1]), int(parts[2])))
    return out


def shown_gaps(events, game, start, end):
    """The shown frame times again, for the histogram."""
    holds, at = {}, {}
    for e in events:
        if e["kind"] == "shows" and e["surface"] == game:
            holds[e["picture"]] = e["version"]
        elif e["kind"] == "shown" and start <= e["at"] < end:
            at[e["picture"]] = e["at"]
    new, previous = [], None
    for t, p in sorted((t, p) for p, t in at.items() if p in holds):
        if holds[p] != previous:
            new.append(t)
            previous = holds[p]
    return [(b - a) / 1e3 for a, b in zip(new, new[1:])]


def main():
    args = [a for a in sys.argv[1:] if a != "--json"]
    as_json = "--json" in sys.argv[1:]
    if not args:
        sys.exit(__doc__)
    events = parse(args[0])
    times = [e.get("t", e.get("at", 0)) for e in events]
    stretches = phases(args[1]) if len(args) > 1 else [("all", min(times, default=0),
                                                        max(times, default=0) + 1)]
    results = {}
    for name, start, end in stretches:
        results[name] = analyse(events, start, end)
    if as_json:
        print(json.dumps(results, indent=1))
        return
    for name, start, end in stretches:
        r = results[name]
        gaps = shown_gaps(events, r.get("game"), start, end) if "shown_ms" in r else []
        print("\n".join(text(name, r, gaps)))
        print()


if __name__ == "__main__":
    main()
