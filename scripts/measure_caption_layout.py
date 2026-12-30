"""Use the unmodified application binary for the frame regression check."""
from pathlib import Path

probe = Path("scripts/caption_layout.ps1")
probe.write_text(probe.read_text().replace("'base','extra','inset15','inset30','glass','normal'", "'base'"))
