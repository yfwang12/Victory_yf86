"""Round 13 (Stable10): sustained play after the warm-up, from game logs.

    python analyze-stable10.py LOG [LOG ...]

For each log (a baseline Stable8M session, or a Stable10 session with
VICTORY_TRIAL), from the world's first frame on, skipping the first 60 s:

- the frames as played: average FPS, 1% low, P99, frames over 50 ms, and
  the longest stretch below 30 FPS (consecutive 1-second windows under 30);
- with the per-frame split (Stable10): slow frames (over 33.3 ms) set beside
  the normal frames around them (within 5 s), part by part, so the time a
  slow frame lost shows where it went;
- with trials: each trial's effect, as the difference between phases that
  differ only in it, in the same 2^n-phase cycle (same place in the route),
  and all trials on against all off.

Writes Monitor\\stable10-results.md beside it and prints it.
"""
import bisect
import math
import pathlib
import re
import statistics as st
import sys

PRESENT = re.compile(r"rendered present intervals frame=(\d+) status=(-?\d+) us=\[([\d, ]+)\]")
SPLIT = re.compile(r"per-frame split, tenths of a ms \(round 13\)")
ARRAY = re.compile(r"(\w+)=\[([\d, ]*)\]")
FIELD = re.compile(r"(\w+)=(-?[\d.]+)")
PHASE = re.compile(r"trial phase ended, on: \[([^\]]*)\]")
SKIP_S = 60


def load(path):
    world = None
    frames = []  # (time s, us, split dict or None)
    pending = None
    phases = []
    names = None
    with open(path, encoding="utf-8", errors="replace") as f:
        for line in f:
            if world is None:
                if "world entry: the world's first frame" in line:
                    world = line[11:23]
                continue
            if "trials switch while the title runs" in line:
                m = re.search(r'names=\[([^\]]*)\]', line)
                if m:
                    names = [n.strip().strip('"') for n in m[1].split(",")]
            m = PRESENT.search(line)
            if m and m[2] == "0":
                us = [int(x) for x in m[3].split(",")]
                t = seconds(line)
                pending = [t, us]
                frames.append((t, us, None))
                continue
            if SPLIT.search(line) and frames and frames[-1][2] is None:
                cols = {k: [int(x) for x in v.split(",") if x.strip()] for k, v in ARRAY.findall(line)}
                t, us, _ = frames[-1]
                if all(len(v) == len(us) for v in cols.values()):
                    frames[-1] = (t, us, cols)
                continue
            m = PHASE.search(line)
            if m:
                d = {k: float(v) for k, v in FIELD.findall(line.split("]", 1)[1])}
                d["on"] = m[1].split()
                d["t"] = seconds(line)
                phases.append(d)
    return world, frames, phases, names


def seconds(line):
    h, m, s = line[11:13], line[14:16], line[17:26]
    return int(h) * 3600 + int(m) * 60 + float(s)


def played(frames):
    if not frames:
        return []
    start = frames[0][0] + SKIP_S
    return [f for f in frames if f[0] >= start]


def summary(us):
    if not us:
        return {}
    o = sorted(us)
    tail = o[-math.ceil(len(o) / 100):]
    return {
        "frames": len(us),
        "seconds": round(sum(us) / 1e6, 1),
        "avg_fps": round(len(us) * 1e6 / sum(us), 1),
        "low_1pct_fps": round(1e6 / st.mean(tail), 1),
        "p99_ms": round(o[math.ceil(len(o) * 0.99) - 1] / 1000, 1),
        "over_50ms": sum(x > 50_000 for x in o),
        "over_33ms": sum(x > 33_333 for x in o),
    }


def longest_under_30(windows):
    best = cur = 0.0
    at = None
    best_at = None
    for t, us, _ in windows:
        if len(us) * 1e6 / sum(us) < 30:
            if cur == 0:
                at = t
            cur += sum(us) / 1e6
            if cur > best:
                best, best_at = cur, at
        else:
            cur = 0.0
    return round(best, 1), best_at


def clock(t):
    if t is None:
        return "-"
    t = int(t) % 86400
    return f"{t // 3600:02}:{t // 60 % 60:02}:{t % 60:02} UTC"


def split_table(windows):
    rows = []  # (time, us, {col: value})
    for t, us, cols in windows:
        if cols:
            for i, x in enumerate(us):
                rows.append((t, x, {k: v[i] / 10 for k, v in cols.items()}))
    if not rows:
        return None
    keys = [k for k in rows[0][2]]
    slow = [r for r in rows if r[1] > 33_333]
    times = [r[0] for r in rows]
    pairs = []
    for s in slow:
        lo, hi = bisect.bisect_left(times, s[0] - 5), bisect.bisect_right(times, s[0] + 5)
        near = [r for r in rows[lo:hi] if r[1] <= 33_333]
        if near:
            pairs.append((s, near))
    if not pairs:
        return None
    out = ["| part (ms) | normal frames nearby | slow frames (>33.3 ms) | difference |", "|---|---|---|---|"]
    a = st.mean(st.mean(r[1] for r in near) for _, near in pairs) / 1000
    b = st.mean(s[1] for s, _ in pairs) / 1000
    out.append(f"| frame time | {a:.1f} | {b:.1f} | {b - a:+.1f} |")
    for k in keys:
        a = st.mean(st.mean(r[2][k] for r in near) for _, near in pairs)
        b = st.mean(s[2][k] for s, _ in pairs)
        out.append(f"| {k} | {a:.1f} | {b:.1f} | {b - a:+.1f} |")
    out.append(f"\n{len(pairs)} slow frames, each against the normal frames within 5 s of it.")
    return "\n".join(out)


def trial_table(phases, names):
    if not phases or not names:
        return None
    n = len(names)
    cycle = 1 << n
    by = {}
    for p in phases:
        number = int(p["phase"])
        by[number] = p
    metrics = ["mean_ms", "p99_ms", "low_1pct_fps", "over_50ms", "over_33ms"]
    out = ["| trial | pairs | mean ms off → on | P99 ms off → on | 1% low fps off → on | >50 ms off → on (per phase) | >33.3 ms off → on (per phase) |",
           "|---|---|---|---|---|---|---|"]
    flips = [(name, 1 << i) for i, name in enumerate(names)] + [("all on vs all off", cycle - 1)]
    for name, mask in flips:
        diffs = {m: ([], []) for m in metrics}
        count = 0
        for number, p in by.items():
            bits = int(p["bits"])
            if bits & mask:
                continue
            other = number - number % cycle + (bits | mask)
            q = by.get(other)
            if q is None or p["frames"] < 50 or q["frames"] < 50:
                continue
            if mask == cycle - 1 and bits != 0:
                continue
            count += 1
            for m in metrics:
                diffs[m][0].append(p[m])
                diffs[m][1].append(q[m])
        if not count:
            out.append(f"| {name} | 0 | - | - | - | - | - |")
            continue
        cells = [f"{st.mean(diffs[m][0]):.1f} → {st.mean(diffs[m][1]):.1f}" for m in metrics]
        out.append(f"| {name} | {count} | " + " | ".join(cells) + " |")
    out.append(f"\nPhases: {len(phases)}, {cycle} to a cycle; a pair is two phases of the same cycle that differ only in the trial.")
    return "\n".join(out)


def main():
    logs = [pathlib.Path(a) for a in sys.argv[1:]]
    if not logs:
        sys.exit(__doc__)
    report = []
    for log in logs:
        world, frames, phases, names = load(log)
        report.append(f"## {log.name}")
        if world is None:
            report.append("No world entry in this log.")
            continue
        windows = played(frames)
        us = [x for _, u, _ in windows for x in u]
        s = summary(us)
        longest, at = longest_under_30(windows)
        report.append(f"World entered {world} UTC; counted from {SKIP_S} s after it.")
        report.append("| 1% low fps | P99 ms | frames >50 ms | longest stretch <30 fps | starting | avg fps | frames | seconds |")
        report.append("|---|---|---|---|---|---|---|---|")
        report.append(f"| {s.get('low_1pct_fps')} | {s.get('p99_ms')} | {s.get('over_50ms')} | {longest} s | {clock(at)} | {s.get('avg_fps')} | {s.get('frames')} | {s.get('seconds')} |")
        table = split_table(windows)
        if table:
            report.append("\n### Where slow frames' time went\n" + table)
        table = trial_table(phases, names)
        if table:
            report.append(f"\n### Trials ({', '.join(names)})\n" + table)
        report.append("")
    text = "\n".join(report)
    target = pathlib.Path(__file__).resolve().parent / "Monitor" / "stable10-results.md"
    target.parent.mkdir(exist_ok=True)
    target.write_text(text, encoding="utf-8")
    print(text)


if __name__ == "__main__":
    main()
