"""Correlate the traced render loop, composed frames, and an external clock."""
from bisect import bisect_right
import csv
import json
import math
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


def host_ns(seconds):
    if not math.isfinite(seconds) or seconds < 0:
        raise ValueError("Invalid host-clock timestamp")
    return round(seconds * 1e9)


def read_trace(folder, require_event_loop=False, require_metal_hal=False):
    events = []
    components = ["appkit", "workspace", "eframe", "metal"]
    if require_event_loop or (folder / "event-loop.tsv").is_file():
        components.append("event-loop")
    if require_metal_hal or (folder / "metal-hal.tsv").is_file():
        components.append("metal-hal")
    for component in components:
        with (folder / f"{component}.tsv").open() as file:
            if next(file).strip() != "clock=macos-host":
                raise ValueError(f"{component}: expected macOS host-clock timestamps")
            for event in csv.DictReader(file, delimiter="\t"):
                if event["phase"] == "discarded_events":
                    raise ValueError(f"{component}: the trace exceeded its record budget")
                events.append({
                    "phase": event["phase"],
                    "start": int(event["start_host_ns"]),
                    "end": int(event["end_host_ns"]),
                    "widths": (tuple(float(event[key]) for key in ("files_points", "inspector_points"))
                               if event["files_points"] else None),
                    "frame_id": int(event["frame_id"]) if event.get("frame_id") else None,
                })
    required_phases = ("redraw", "metal_present", "laid_out_widths", "appkit_toggle_files", "appkit_toggle_inspector")
    if require_event_loop:
        required_phases += EVENT_LOOP_PHASES
    if require_metal_hal:
        required_phases += METAL_HAL_PHASES
    if any(not any(event["phase"] == phase for event in events) for phase in required_phases):
        raise ValueError("The traced run omitted a required render or pane phase")
    return sorted(events, key=lambda event: event["start"])


def longest_spans(events, start, end):
    overlapping = [event for event in events if event["start"] <= end and event["end"] >= start]
    return [
        {"phase": event["phase"], "ms": round((event["end"] - event["start"]) / 1e6, 3),
         "start_before_interval_ms": round((start - event["start"]) / 1e6, 3)}
        for event in sorted(overlapping, key=lambda event: event["end"] - event["start"], reverse=True)[:12]
    ]


def span_lookup(events, phase):
    spans = [event for event in events if event["phase"] == phase]
    starts = [event["start"] for event in spans]

    def find(at):
        index = bisect_right(starts, at) - 1
        if index >= 0 and spans[index]["end"] >= at:
            return spans[index]
        return None

    return find


def read_drawables(folder, events):
    present_at = span_lookup(events, "metal_present")
    redraw_at = span_lookup(events, "redraw")
    layouts = [event for event in events if event["phase"] == "laid_out_widths"]
    layout_times = [event["start"] for event in layouts]
    timings = []
    counts = dict(registered=0, missing_callback=0, zero_presented_time=0, unpaired=0)
    with (folder / "drawable-presentations.tsv").open() as file:
        if next(file).strip() != "discarded=0":
            raise ValueError("The Metal drawable recorder exceeded its budget")
        for row in csv.DictReader(file, delimiter="\t"):
            counts["registered"] += 1
            recorded = row["presented_host_seconds"]
            if not recorded:
                counts["missing_callback"] += 1
                continue
            actual_time = float(recorded)
            if actual_time == 0:
                counts["zero_presented_time"] += 1
                continue
            onscreen = host_ns(actual_time)
            registered = int(row["registered_host_ns"])
            # Registration precedes the call into Metal. A frame cannot be
            # presented before its handler is registered.
            if not 0 <= onscreen - registered <= 5_000_000_000:
                raise ValueError("Metal and the host presentation timestamps do not align")
            present = present_at(registered)
            redraw = redraw_at(present["start"]) if present else None
            index = bisect_right(layout_times, present["start"]) - 1 if present else -1
            if not redraw or index < 0 or layout_times[index] < redraw["start"]:
                counts["unpaired"] += 1
                continue
            timings.append({
                "onscreen": onscreen,
                "registered": registered,
                "layout": layout_times[index],
                "present_return": present["end"],
                "widths": layouts[index]["widths"],
            })
    counts["paired"] = len(timings)
    return sorted(timings, key=lambda item: item["onscreen"]), counts


def first_drawable_width_change(drawables, pane, opened, clicked, dispatch, endpoint):
    baseline = next((row for row in reversed(drawables) if row["onscreen"] < clicked), None)
    if baseline is None:
        return None
    direction = 1 if opened else -1
    return next((
        row for row in drawables
        if dispatch <= row["layout"] <= row["registered"] <= row["onscreen"] <= endpoint
        and (row["widths"][pane] - baseline["widths"][pane]) * direction > 1
    ), None)


def pair_composed_frames(frames, events):
    layouts = [event for event in events if event.get("frame_id") is not None]
    layout_by_id = {event["frame_id"]: event for event in layouts}
    if len(layout_by_id) != len(layouts):
        raise ValueError("The application reused a diagnostic frame ID")
    present_calls = [event["start"] for event in events if event["phase"] == "metal_present"]
    layout_times = [event["start"] for event in layouts]
    redraw_at = span_lookup(events, "redraw")
    counts = dict(complete=len(frames), decoded=0, repeated=0, unpaired=0, same_id_width_updates=0)
    result = []
    previous_id = 0
    for frame in frames:
        frame_id = frame.get("frameId")
        if frame_id is None:
            continue
        counts["decoded"] += 1
        observed = host_ns(frame["presentation"])
        if frame_id == previous_id:
            counts["repeated"] += 1
            previous = result[-1] if result and result[-1]["id"] == frame_id else None
            if previous is not None and frame["paneWidths"] != previous["observed_widths"]:
                # AppKit can change its pane while the archive's Metal surface
                # still has the same layout marker. Preserve that observation.
                result.append({**previous, "observed": observed, "observed_widths": frame["paneWidths"],
                               "same_surface_as_previous": True})
                counts["same_id_width_updates"] += 1
            continue
        if frame_id < previous_id or frame_id not in layout_by_id:
            raise ValueError("A composed image contains an out-of-order or unknown frame ID")
        previous_id = frame_id
        event = layout_by_id[frame_id]
        layout = event["start"]
        if not 0 <= observed - layout <= 5_000_000_000:
            raise ValueError("The layout and composed image host timestamps do not align")
        index = bisect_right(present_calls, layout)
        present = present_calls[index] if index < len(present_calls) else None
        redraw = redraw_at(layout)
        next_layout = bisect_right(layout_times, layout)
        if (present is None or redraw is None or not present <= min(observed, redraw["end"])
                or (next_layout < len(layout_times) and layout_times[next_layout] < present)):
            counts["unpaired"] += 1
            continue
        result.append({"id": frame_id, "layout": layout, "present_call": present, "observed": observed,
                       "widths": event["widths"], "observed_widths": frame["paneWidths"],
                       "same_surface_as_previous": False})
    counts["paired_surfaces"] = len(result) - counts["same_id_width_updates"]
    return result, counts


def transition_sample(step, frames, ticks, events, drawables=(), composed=()):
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
    dispatch = None
    if events:
        phase = "appkit_toggle_files" if pane == 0 else "appkit_toggle_inspector"
        clicked = host_ns(step["inputTime"])
        dispatch = next((event["start"] for event in events if event["phase"] == phase and event["start"] >= clicked), None)
        if dispatch is not None and dispatch - clicked < 1_450_000_000:
            sample["click_to_appkit_ms"] = round((dispatch - clicked) / 1e6, 3)
            endpoint = host_ns(step["inputTime"] + step["endpointPresentedMs"] / 1000)
            first = first_drawable_width_change(
                drawables, pane, step["opened"], clicked, dispatch, clicked + 1_450_000_000
            )
            if first is not None:
                sample["first_paired_drawable_width_change_ms"] = round((first["onscreen"] - clicked) / 1e6, 3)
                sample["first_drawable_layout_after_dispatch_ms"] = round((first["layout"] - dispatch) / 1e6, 3)
                sample["first_drawable_after_present_return_ms"] = round(
                    (first["onscreen"] - first["present_return"]) / 1e6, 3
                )
            direction = 1 if step["opened"] else -1
            paired = next((row for row in composed
                           if dispatch <= row["layout"] <= row["present_call"] <= row["observed"] <= endpoint
                           and (row["widths"][pane] - step["startPoints"]) * direction > 1
                           and (row["observed_widths"][pane] - step["startPoints"]) * direction > 1), None)
            if paired is not None:
                sample["first_paired_composed_change"] = {
                    "frame_id": paired["id"],
                    "layout_width_points": paired["widths"][pane],
                    "composed_width_points": paired["observed_widths"][pane],
                    "width_difference_points": round(paired["observed_widths"][pane] - paired["widths"][pane], 3),
                    "same_surface_as_previous": paired["same_surface_as_previous"],
                    "appkit_to_layout_ms": round((paired["layout"] - dispatch) / 1e6, 3),
                    "layout_to_present_call_ms": round((paired["present_call"] - paired["layout"]) / 1e6, 3),
                    "present_call_to_composed_ms": round((paired["observed"] - paired["present_call"]) / 1e6, 3),
                    "input_to_composed_ms": round((paired["observed"] - clicked) / 1e6, 3),
                }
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
    start = host_ns(active[before]["presentation"])
    end = host_ns(active[after]["presentation"])
    enclosed_ticks = [delay / 1e6 for arrived, delay in ticks if arrived >= start and arrived - delay <= end]
    sample.update({
        "hold_ms": milliseconds(gap),
        "repeated_complete_frames": after - before - 1,
        "max_pixel_buffer_lock_ms": round(max(p["bufferLockMs"] for p in active[before:after + 1]), 3),
        "longest_external_tick_ms": round(max(enclosed_ticks, default=0), 3),
        "first_width": active[before]["paneWidths"][pane],
        "last_width": active[after]["paneWidths"][pane],
    })
    if drawables:
        sample["drawables_displayed_inside"] = [
            {"width": round(row["widths"][pane], 3),
             "onscreen_after_hold_start_ms": round((row["onscreen"] - start) / 1e6, 3),
             "onscreen_after_present_return_ms": round((row["onscreen"] - row["present_return"]) / 1e6, 3),
             "layout_after_dispatch_ms": (round((row["layout"] - dispatch) / 1e6, 3)
                                          if dispatch is not None else None)}
            for row in drawables
            if start + 2_000_000 < row["onscreen"] < end - 2_000_000
        ]
    if composed:
        sample["paired_ids_during_hold"] = [
            {"frame_id": row["id"], "width": row["widths"][pane], "composed_width": row["observed_widths"][pane],
             "same_surface_as_previous": row["same_surface_as_previous"],
             "observed_after_hold_start_ms": round((row["observed"] - start) / 1e6, 3)}
            for row in composed if start <= row["observed"] <= end
        ]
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


def main(root, require_event_loop=False, require_metal_hal=False, require_drawables=False,
         require_composed_ids=False, require_direct_redraw=False):
    results = {}
    for folder in sorted(root.glob("trial-*")):
        report_path = folder / "motion.json"
        if not report_path.is_file():
            results[folder.name] = {"error": "composed replay did not produce a report"}
            continue
        report = json.loads(report_path.read_text())
        try:
            heartbeat = json.loads((folder / "heartbeat.json").read_text())
            if heartbeat["clock"] != "macos-host" or report["clock"] != "macos-host":
                raise ValueError("The capture and heartbeat must use the macOS host clock")
            if report["scale"] != 2:
                raise ValueError("Expected a measured 2× display")
            traced = folder.name.endswith("-traced")
            events = read_trace(folder, require_event_loop, require_metal_hal) if traced else []
            drawables, counts = (read_drawables(folder, events)
                                 if traced and require_drawables else ([], None))
            composed, composed_counts = (pair_composed_frames(report["frames"], events)
                                         if traced and require_composed_ids else ([], None))
            holds = [transition_sample(step, report["frames"], heartbeat["ticks"], events, drawables, composed)
                     for step in report["transitions"]]
            results[folder.name] = {
                "clock": "macos-host",
                "complete_transitions": len(report["transitions"]),
                "issues": report["issues"],
                "holds": holds,
                "trace_coverage": (sum("click_to_appkit_ms" in hold and
                                       hold["present_calls_returned_after_dispatch"] > 0 for hold in holds)
                                   if traced else None),
                "drawable_callbacks": counts,
                "drawable_coverage": (sum(hold.get("first_paired_drawable_width_change_ms") is not None
                                          for hold in holds) if counts else None),
                "composed_frame_ids": composed_counts,
                "composed_id_coverage": (sum("first_paired_composed_change" in hold for hold in holds)
                                         if composed_counts else None),
                "direct_redraw_requests": sum(event["phase"] == "direct_redraw_requested" for event in events),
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
    if require_drawables and not any(
        name.endswith("-traced") and result.get("trace_coverage") == 4
        and result.get("drawable_coverage") == 4 for name, result in results.items()
    ):
        raise ValueError("No traced replay measures AppKit, Metal present and a displayed width after all four clicks")
    if require_composed_ids and not any(
        result.get("trace_coverage") == 4 and result.get("composed_id_coverage") == 4
        for result in results.values()
    ):
        raise ValueError("No traced replay pairs the composed image with its layout after all four clicks")
    if require_direct_redraw:
        for variant, uses_direct_redraw in (("direct", True), ("proxy", False)):
            if not any(name.endswith(f"-{variant}-traced") and result.get("composed_id_coverage") == 4
                       and bool(result["direct_redraw_requests"]) == uses_direct_redraw
                       for name, result in results.items()):
                raise ValueError(f"No complete {variant} redraw replay with the expected request route")


if __name__ == "__main__":
    main(Path(sys.argv[1]), "--require-event-loop" in sys.argv[2:], "--require-metal-hal" in sys.argv[2:],
         "--require-drawables" in sys.argv[2:], "--require-composed-ids" in sys.argv[2:],
         "--require-direct-redraw" in sys.argv[2:])
