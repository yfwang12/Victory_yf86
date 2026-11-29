"""Summarize visible present intervals in a VIctory play log after world entry."""
import argparse
import hashlib
import json
import math
import re
from datetime import datetime
from pathlib import Path

ENTRY = "world entry: the world's first frame"
PRESENT = re.compile(r"rendered present intervals frame=(\d+) status=(\d+) us=\[([\d, ]+)\]")


def metrics(values):
    ordered = sorted(values)
    count = len(ordered)
    if not count:
        return None
    tail = ordered[-math.ceil(count / 100):]
    return {
        "intervals": count,
        "sample_seconds": round(sum(values) / 1e6, 3),
        "average_fps": round(count * 1e6 / sum(values), 2),
        "low_1pct_fps": round(len(tail) * 1e6 / sum(tail), 2),
        "p99_ms": ordered[math.ceil(count * 0.99) - 1] / 1000,
        "over_50ms": sum(x > 50_000 for x in values),
        "over_100ms": sum(x > 100_000 for x in values),
    }


def summarize(path):
    entry = None
    blocks = []
    digest = hashlib.sha256()
    with path.open("rb") as stream:
        for raw in stream:
            digest.update(raw)
            line = raw.decode("utf-8", errors="replace")
            if entry is None:
                if ENTRY in line:
                    entry = datetime.fromisoformat(line.split()[0].replace("Z", "+00:00"))
                    entry_frame = int(re.search(r"\bframe=(\d+)", line)[1])
                continue
            hit = PRESENT.search(line)
            if hit and int(hit[2]) == 0:
                end = datetime.fromisoformat(line.split()[0].replace("Z", "+00:00"))
                values = [int(v) for v in hit[3].split(",")]
                # A batch spanning world entry may also contain loading intervals.
                eligible = min(len(values), int(hit[1]) - entry_frame)
                if eligible <= 0:
                    continue
                values = values[-eligible:]
                if values:
                    blocks.append((end, [v for v in values if v > 0]))
    if not blocks:
        raise ValueError(f"No visible present samples after world entry in {path.name}")
    last = blocks[-1][0]
    return {
        "log": path.name,
        "sha256": digest.hexdigest(),
        "world_entry_utc": entry.isoformat(),
        "world_entry_frame": entry_frame,
        "last_sample_utc": last.isoformat(),
        "world_to_last_sample_seconds": round((last - entry).total_seconds(), 3),
        "world_session": metrics([v for _, batch in blocks for v in batch]),
        "after_first_60s": metrics([v for t, batch in blocks if (t - entry).total_seconds() >= 60 for v in batch]),
        "final_5min": metrics([v for t, batch in blocks if (last - t).total_seconds() < 300 for v in batch]),
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("log", type=Path)
    print(json.dumps(summarize(parser.parse_args().log), indent=2))
