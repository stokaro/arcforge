sw_vers -productVersion; mkdir -p web src/many /Users/Shared/plain
python3 -I - <<'P'
import os
for n in range(3000):
    with open(f"src/many/file-{n:06d}.txt", "wb") as f: f.write(f"File {n}.\n".encode() * 3)
for name in ("headers", "100", "102", "103", "pad", "chunk", "long", "smbslow", "smbkill", "smbforce", "quick1", "quick2"):
    with open(f"src/{name}.bin", "wb") as f: f.write(f"MARK-{name}-".encode().ljust(64, b".") + os.urandom(2 << 20))
open("/Users/Shared/plain/other.txt", "w").write("other")
P
hdiutil create -quiet -srcfolder src -fs HFS+ -format UDTO -volname WAY web/raw
python3 -I - <<'P'
import json, mmap
rules = []
waits = {"smbslow": 300, "smbkill": 90, "smbforce": 90, "long": 45} | {kind: f"{kind}:100" for kind in ("headers", "100", "102", "103", "pad", "chunk")}
with open("web/raw.cdr", "rb") as f:
    data = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)
    for name, wait in waits.items():
        at = data.find(f"MARK-{name}-".encode()); rules.append([at, at + (2 << 20), wait])
json.dump(rules, open("later.json", "w"))
P
echo "[]" > rules.json; python3 -I slow_server2.py web/raw.cdr http.log rules.json > server.txt 2>&1 & server=$!; for i in {1..50}; do curl -s -o /dev/null -r 0-1 http://127.0.0.1:8099/x && break; sleep 0.2; done; rm -f http.log
now() { python3 -c 'import time; print(time.time())'; }; since() { python3 -c "import time; print(round(time.time() - $1, 1), 's')"; }
U=http://127.0.0.1:8099/raw.cdr
read_it() { s=$(now); r=$(dd if=$1 of=/tmp/block.$$ bs=4096 count=1 2>&1 | tail -1 | cut -c1-60); echo "  $1 $(since $s) $r $(head -c 14 /tmp/block.$$)"; }
echo "== SMB from a slow disk"
hdiutil attach -readonly $U > attach.txt 2>&1; ls -d /Volumes/WAY; cp later.json rules.json
sudo sysadminctl -smbGuestAccess on 2>&1 | tail -1
sudo sharing -a /Volumes/WAY -S Way -s 001 -g 001 2>&1; sudo sharing -a /Users/Shared/plain -S Plain -s 001 -g 001 2>&1
sudo launchctl enable system/com.apple.smbd; sudo launchctl bootstrap system /System/Library/LaunchDaemons/com.apple.smbd.plist 2>&1; sudo launchctl kickstart system/com.apple.smbd; sleep 3
mkdir -p /tmp/way /tmp/plain; mount_smbfs -N -o rdonly //guest:@127.0.0.1/Way /tmp/way; mount_smbfs -N -o rdonly //guest:@127.0.0.1/Plain /tmp/plain; mount | grep smb; ls /tmp/way | head -3
read_it /tmp/way/quick2.bin
read_it /tmp/way/long.bin; read_it /tmp/way/smbslow.bin & w=$!; sleep 3; read_it /tmp/plain/other.txt; s=$(now); ls -la /tmp/plain | wc -l; echo "  listing $(since $s)"; wait $w
dd if=/tmp/way/smbkill.bin of=/dev/null bs=4096 count=1 2>/dev/null & p=$!; sleep 3; kill -9 $p; s=$(now); while ps -p $p -o stat= | grep -v Z > /dev/null; do sleep 0.5; done; echo "  killed reader gone after $(since $s)"
sleep 95
dd if=/tmp/way/smbforce.bin of=/dev/null bs=4096 count=1 > busy.txt 2>&1 & sleep 3; s=$(now); umount /tmp/way 2>&1; echo "  plain $(since $s)"; s=$(now); diskutil unmount force /tmp/way 2>&1 | tail -1; echo "  forced $(since $s)"; sleep 1; tail -1 busy.txt; mount | grep smb
grep -v "waited=0" http.log
echo finished
