#!/usr/bin/python3
"""Test-only barrier in the direct child. Do not fork another process."""

import os
from pathlib import Path
import sys
import time


reader = Path(__file__).with_name("reader")
if Path(sys.argv[1]).name.startswith("Wait"):
    Path(os.environ["XDG_RUNTIME_DIR"], "waiting").write_text(str(os.getpid()))
    time.sleep(20)
os.execv(reader, [reader, *sys.argv[1:]])
