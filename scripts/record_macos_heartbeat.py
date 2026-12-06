"""Measure off-process scheduling against the diagnostic app's wall clock."""
import json
from pathlib import Path
import signal
import sys
import time

stopped = False


def stop(_signal, _frame):
    global stopped
    stopped = True


def main(output):
    signal.signal(signal.SIGTERM, stop)
    ticks = []
    period_ns = 10_000_000
    deadline = time.monotonic_ns() + 90_000_000_000
    while not stopped and time.monotonic_ns() < deadline:
        start = time.monotonic_ns()
        time.sleep(period_ns / 1e9)
        ticks.append([time.time_ns(), time.monotonic_ns() - start])
    output.write_text(json.dumps({"period_ns": period_ns, "ticks": ticks}))


if __name__ == "__main__":
    main(Path(sys.argv[1]))
