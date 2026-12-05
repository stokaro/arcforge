"""Compare pointer, frame, and observer timing during the same held drags."""

import json
from pathlib import Path
import statistics
import sys


def milliseconds(seconds):
    return round(seconds * 1000, 3)


def distribution(values):
    if not values:
        return {"count": 0}
    quantiles = statistics.quantiles(values, n=20, method="inclusive") if len(values) > 1 else values
    return {
        "count": len(values),
        "median_ms": milliseconds(statistics.median(values)),
        "p95_ms": milliseconds(quantiles[-1]),
        "max_ms": milliseconds(max(values)),
    }


def gaps(records, key):
    return [later[key] - earlier[key] for earlier, later in zip(records, records[1:])]


def describe_pane(report, pane, edge):
    inputs = [event for event in report["input"] if event["pane"] == pane]
    start, stop = inputs[0]["uptimeSeconds"], inputs[-1]["uptimeSeconds"]
    frames = [frame for frame in report["frames"] if start <= frame["presentationSeconds"] <= stop]
    measured = [frame for frame in frames if frame.get(edge) is not None]
    changes = [later for earlier, later in zip(measured, measured[1:]) if earlier[edge] != later[edge]]
    previous, current = max(
        zip(changes, changes[1:]),
        key=lambda pair: pair[1]["presentationSeconds"] - pair[0]["presentationSeconds"],
        default=(None, None),
    )
    hold = None
    if previous is not None:
        first, last = previous["presentationSeconds"], current["presentationSeconds"]
        hold = {
            "duration_ms": milliseconds(last - first),
            "edge_before_points": previous[edge],
            "edge_after_points": current[edge],
            "intervening_complete_frames": sum(first < frame["presentationSeconds"] < last for frame in frames),
            "intervening_pointer_posts": sum(first < event["uptimeSeconds"] < last for event in inputs),
        }
    return {
        "pointer_intervals": distribution(gaps(inputs, "uptimeSeconds")),
        "complete_frame_intervals": distribution(gaps(frames, "presentationSeconds")),
        "edge_change_intervals": distribution(gaps(changes, "presentationSeconds")),
        "longest_edge_hold": hold,
    }


def summarize(report):
    callbacks = [
        row for row in report.get("observerCallbacks", [])
        if row["complete"] and row.get("presentationSeconds") is not None
    ]
    cpu = [row for row in callbacks if row.get("cpuSeconds") is not None]
    return {
        "app_source": report["appSource"],
        "observer": report.get("observer", "original-inline"),
        "observer_work_on_complete_samples": distribution([row["workSeconds"] for row in callbacks]),
        "observer_thread_cpu_time": distribution([row["cpuSeconds"] for row in cpu]),
        "observer_wall_excluding_thread_cpu_time": distribution([
            max(0, row["workSeconds"] - row["cpuSeconds"]) for row in cpu
        ]),
        "buffer_lock_time": distribution([
            row["bufferLockSeconds"] for row in callbacks if row.get("bufferLockSeconds") is not None
        ]),
        "complete_sample_delivery_latency": distribution([
            frame["receivedSeconds"] - frame["presentationSeconds"] for frame in report["frames"]
        ]),
        "files": describe_pane(report, "files", "filesBodyEdge"),
        "inspector": describe_pane(report, "inspector", "inspectorBodyEdge"),
    }


captures = Path(sys.argv[1])
print(json.dumps({
    path.parent.name: summarize(json.loads(path.read_text()))
    for path in sorted(captures.glob("*/motion.json"))
}, indent=2))
