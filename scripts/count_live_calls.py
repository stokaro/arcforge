"""Log the Windows adapter's live event calls only in this temporary diagnostic build."""
from pathlib import Path
import json
import os
import shutil
import stat
import subprocess

manifest = json.loads(subprocess.check_output([
    "cargo", "metadata", "--locked", "--format-version", "1",
    "--filter-platform", os.environ["TARGET"]
]))
package, = [p for p in manifest["packages"] if p["name"] == "accesskit_windows"]
assert package["version"] == "0.35.2"
tmp = Path(os.environ["RUNNER_TEMP"])
dest = tmp / "observe-live-calls"
shutil.copytree(Path(package["manifest_path"]).parent, dest)
adapter = dest / "src/adapter.rs"
data = adapter.read_text(encoding="utf-8")
for anchor, expr in [
    ('if wrapper.name().is_some() && node.live() != Live::Off {', 'node'),
    ('|| new_name != old_wrapper.name())\n        {', 'new_node'),
]:
    assert data.count(anchor) == 1
    data = data.replace(anchor, anchor + '\n            eprintln!("UIA queue {:?} {:?}", ' + expr + '.id(), ' + expr + '.label());')
raise_event = 'unsafe { UiaRaiseAutomationEvent(&element, event_id) }.unwrap();'
assert data.count(raise_event) == 1
data = data.replace(raise_event, 'if event_id == UIA_LiveRegionChangedEventId { eprintln!("UIA raise"); }\n                    ' + raise_event)
adapter.chmod(stat.S_IWRITE | stat.S_IREAD)
adapter.write_text(data, encoding="utf-8")
(tmp / "observe.toml").write_text("paths = " + json.dumps([dest.as_posix()]), encoding="utf-8")
