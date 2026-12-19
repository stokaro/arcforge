"""Time how long Finder takes to show a folder of a mounted archive.

    python3 -I finder_listing.py ARCHIVE MOUNTPOINT FOLDER OUT LIMIT_SECONDS LOOKUPS

Mounts ARCHIVE, opens FOLDER in a Finder list view window and samples the
module's counters every 2 seconds. Finder looks every entry up twice after it
has listed the folder, so the run is done when the lookups reach LOOKUPS
(twice the folder size) and nothing changes for 10 seconds. Writes
long.json and a screenshot to OUT. Run it only in a disposable VM.
"""
import json, os, subprocess, sys, time
archive, mountpoint, folder, out, limit, target_lookups = sys.argv[1], sys.argv[2], sys.argv[3], sys.argv[4], float(sys.argv[5]), int(sys.argv[6])
os.makedirs(out, exist_ok=True); os.makedirs(mountpoint, exist_ok=True)
subprocess.run(["osascript", "-"], input='tell application "Finder" to close every window', text=True, capture_output=True)
subprocess.run(["/sbin/mount", "-F", "-t", "arcforgefs", "-o", "rdonly,nosuid,nodev", archive, mountpoint], check=True)
def counters():
    d = json.loads(subprocess.run(["xattr", "-p", "org.arcforge.probe.stats", mountpoint], capture_output=True, text=True).stdout)
    c = d["counters"]
    return {"enumerations": c["enumerations"], "entries": c["enumeratedEntries"], "lookups": c["lookups"], "rss_mib": d["max_rss_bytes"] >> 20}
script = f'''
set f to (POSIX file "{os.path.realpath(os.path.join(mountpoint, folder))}") as alias
tell application "Finder"
    activate
    set w to make new Finder window to f
    set current view of w to list view
    set bounds of w to {{160, 90, 1500, 900}}
end tell
'''
start = time.monotonic()
subprocess.run(["osascript", "-"], input=script, text=True, capture_output=True)
rows = []; done_at = None; quiet_since = None; last = None
while time.monotonic() - start < limit:
    t = round(time.monotonic() - start, 1)
    c = counters(); rows.append({"t": t} | c)
    if done_at is None and c["lookups"] >= target_lookups:
        done_at = t
        subprocess.run(["screencapture", "-x", os.path.join(out, "done.png")])
    key = (c["entries"], c["lookups"])
    if key != last: last, quiet_since = key, t
    if done_at is not None and t - quiet_since > 10: break
    time.sleep(2)
if done_at is None:
    subprocess.run(["screencapture", "-x", os.path.join(out, "limit.png")])
res = {"done_at": done_at, "quiet_since": quiet_since, "last": rows[-1], "rows": rows}
json.dump(res, open(os.path.join(out, "long.json"), "w"), indent=1)
print(json.dumps({k: v for k, v in res.items() if k != "rows"}))
for r in rows[::10]: print(r)
