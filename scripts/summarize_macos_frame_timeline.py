"""Correlate the traced render loop, composed frames, and an external clock."""
import csv
import json
from pathlib import Path
import sys


EVENT_LOOP_PHASES = (
    "repaint_callback", "repaint_received", "redraw_requested", "native_redraw_delivered",
)
METAL_HAL_PHASES = (
    "hal_present", "hal_present_make_command_buffer", "hal_present_commit", "hal_present_wait_scheduled",
    "hal_drawable_present", "hal_next_drawable",
)


def milliseconds(seconds):
    return round(seconds * 1000, 3)


def map_to_unix(report):
    first, last = report["hostClockCalibration"]
    origin = first["hostSeconds"]
    span = last["hostSeconds"] - origin
    drift = (last["unixNanoseconds"] - first["unixNanoseconds"]) / 1e9 - span
    if span <= 0 or abs(drift) > 0.002 or max(first["bracketNanoseconds"], last["bracketNanoseconds"]) > 200_000:
        raise ValueError(f"Unstable Unix calibration: drift {drift * 1000:.3f} ms")

    def convert(host):
        return first["unixNanoseconds"] + round((host - origin) * 1e9 * (1 + drift / span))

    return convert, milliseconds(drift)


def read_trace(folder, require_event_loop=False, require_metal_hal=False):
    events = []
    calibrations = {}
    components = ["appkit", "workspace", "eframe", "metal"]
    if require_event_loop or (folder / "event-loop.tsv").is_file():
        components.append("event-loop")
    if require_metal_hal or (folder / "metal-hal.tsv").is_file():
        components.append("metal-hal")
    for component in components:
        with (folder / f"{component}.tsv").open() as file:
            calibration = dict(line.rstrip().split("=", 1) for line in (next(file), next(file), next(file)))
            calibrations[component] = {key: int(value) for key, value in calibration.items()}
            if (max(int(calibration[key]) for key in ("clock_start_bracket_ns", "clock_end_bracket_ns")) > 200_000
                    or abs(int(calibration["clock_wall_drift_ns"])) > 2_000_000):
                raise ValueError(f"{component}: frame clock calibration outside tolerance")
            for event in csv.DictReader(file, delimiter="\t"):
                if event["phase"] == "discarded_events":
                    raise ValueError(f"{component}: the trace exceeded its record budget")
                events.append({
                    "phase": event["phase"],
                    "start": int(event["start_unix_ns"]),
                    "end": int(event["end_unix_ns"]),
                    "widths": (tuple(float(event[key]) for key in ("files_points", "inspector_points"))
                               if event["files_points"] else None),
                })
    required_phases = ("redraw", "metal_present", "laid_out_widths", "appkit_toggle_files", "appkit_toggle_inspector")
    if require_event_loop:
        required_phases += EVENT_LOOP_PHASES
    if require_metal_hal:
        required_phases += METAL_HAL_PHASES
    if any(not any(event["phase"] == phase for event in events) for phase in required_phases):
        raise ValueError("The traced run omitted a required render or pane phase")
    return sorted(events, key=lambda event: event["start"]), calibrations


def longest_spans(events, start, end):
    overlapping = [event for event in events if event["start"] <= end and event["end"] >= start]
    return [
        {"phase": event["phase"], "ms": round((event["end"] - event["start"]) / 1e6, 3),
         "start_before_interval_ms": round((start - event["start"]) / 1e6, 3)}
        for event in sorted(overlapping, key=lambda event: event["end"] - event["start"], reverse=True)[:12]
    ]


def transition_sample(step, frames, to_unix, ticks, events):
    active = [sample for sample in frames if step["inputTime"] <= sample["presentation"]
              and sample["presentation"] <= step["inputTime"] + 1.45]
    pane = 0 if step["pane"] == "Sidebar" else 1
    changed = []
    last_width = step["startPoints"]
    for index, sample in enumerate(active):
        width = sample["paneWidths"][pane]
        if abs(width - last_width) >= 0.5:
            changed.append(index)
            last_width = width
    sample = {"pane": step["pane"], "opened": step["opened"],
              "click_to_first_composed_change_ms": (
                  milliseconds(active[changed[0]]["presentation"] - step["inputTime"]) if changed else None
              )}
    if events:
        phase = "appkit_toggle_files" if pane == 0 else "appkit_toggle_inspector"
        clicked = to_unix(step["inputTime"])
        dispatch = next((event["start"] for event in events if event["phase"] == phase and event["start"] >= clicked), None)
        if dispatch is not None and dispatch - clicked < 1_450_000_000:
            sample["click_to_appkit_ms"] = round((dispatch - clicked) / 1e6, 3)
            endpoint = to_unix(step["inputTime"] + step["endpointPresentedMs"] / 1000)
            sample["endpoint_presented_ms"] = step["endpointPresentedMs"]
            sample["phases_before_dispatch"] = longest_spans(events, clicked, dispatch)
            sample["present_calls_returned_after_dispatch"] = sum(
                event["phase"] == "metal_present" and dispatch <= event["end"] <= endpoint + 20_000_000
                for event in events
            )
            sample["first_stage_after_dispatch_ms"] = {
                phase: next((round((event["start"] - dispatch) / 1e6, 3) for event in events
                             if event["phase"] == phase and dispatch <= event["start"] <= endpoint), None)
                for phase in (*EVENT_LOOP_PHASES, "redraw", "metal_acquire", "metal_present")
            }

    if len(changed) < 2:
        return sample

    gap, before, after = max(
        (active[j]["presentation"] - active[i]["presentation"], i, j)
        for i, j in zip(changed, changed[1:])
    )
    start = to_unix(active[before]["presentation"])
    end = to_unix(active[after]["presentation"])
    enclosed_ticks = [delay / 1e6 for arrived, delay in ticks if arrived >= start and arrived - delay <= end]
    sample.update({
        "hold_ms": milliseconds(gap),
        "repeated_complete_frames": after - before - 1,
        "max_pixel_buffer_lock_ms": round(max(p["bufferLockMs"] for p in active[before:after + 1]), 3),
        "longest_external_tick_ms": round(max(enclosed_ticks, default=0), 3),
        "first_width": active[before]["paneWidths"][pane],
        "last_width": active[after]["paneWidths"][pane],
    })
    if events:
        overlapping = [event for event in events if event["start"] <= end and event["end"] >= start]
        sample["phase_spans"] = longest_spans(overlapping, start, end)
        sample["redraw_starts_inside"] = sum(event["phase"] == "redraw" and start <= event["start"] <= end for event in events)
        sample["present_calls_returned_inside"] = sum(event["phase"] == "metal_present" and start <= event["end"] <= end for event in events)
        sample["layout_widths_inside"] = [
            event["widths"][pane] for event in overlapping if event["widths"] is not None
        ]
        sample["event_loop_inside_ms"] = {
            phase: [round((event["start"] - start) / 1e6, 3) for event in overlapping if event["phase"] == phase]
            for phase in EVENT_LOOP_PHASES
        }
    return sample


def main(root, require_event_loop=False, require_metal_hal=False):
    results = {}
    for folder in sorted(root.glob("trial-*")):
        report_path = folder / "motion.json"
        if not report_path.is_file():
            results[folder.name] = {"error": "composed replay did not produce a report"}
            continue
        report = json.loads(report_path.read_text())
        try:
            to_unix, drift = map_to_unix(report)
            ticks = json.loads((folder / "heartbeat.json").read_text())["ticks"]
            traced = folder.name.endswith("-traced")
            events, calibrations = (
                read_trace(folder, require_event_loop, require_metal_hal) if traced else ([], {})
            )
            holds = [transition_sample(step, report["frames"], to_unix, ticks, events)
                     for step in report["transitions"]]
            results[folder.name] = {
                "clock_drift_ms": drift,
                "complete_transitions": len(report["transitions"]),
                "issues": report["issues"],
                "holds": holds,
                "trace_calibrations": calibrations,
                "trace_coverage": (sum("click_to_appkit_ms" in hold and
                                       hold["present_calls_returned_after_dispatch"] > 0 for hold in holds)
                                   if traced else None),
            }
        except (OSError, ValueError, KeyError, StopIteration) as error:
            results[folder.name] = {"error": str(error)}

    (root / "timeline-summary.json").write_text(json.dumps(results, indent=2) + "\n")
    if not any(name.endswith("control") and result.get("complete_transitions") == 4
               for name, result in results.items()):
        raise ValueError("No complete comparable control replay")
    if not any(name.endswith("traced") and result.get("trace_coverage") == 4
               for name, result in results.items()):
        raise ValueError("No replay aligns every input with AppKit and the Metal present call")


if __name__ == "__main__":
    main(Path(sys.argv[1]), "--require-event-loop" in sys.argv[2:], "--require-metal-hal" in sys.argv[2:])
