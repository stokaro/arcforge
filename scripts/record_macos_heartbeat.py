"""Measure off-process scheduling against the Core Animation host clock."""
import ctypes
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
    quartz = ctypes.CDLL("/System/Library/Frameworks/QuartzCore.framework/QuartzCore")
    clock = quartz.CACurrentMediaTime
    clock.argtypes = []
    clock.restype = ctypes.c_double

    def host_ns():
        return round(clock() * 1e9)

    ticks = []
    period_ns = 10_000_000
    deadline = host_ns() + 90_000_000_000
    while not stopped and host_ns() < deadline:
        start = host_ns()
        time.sleep(period_ns / 1e9)
        arrived = host_ns()
        ticks.append([arrived, arrived - start])
    output.write_text(json.dumps({"clock": "macos-host", "period_ns": period_ns, "ticks": ticks}))


if __name__ == "__main__":
    main(Path(sys.argv[1]))
