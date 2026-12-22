sw_vers -productVersion; diskutil image 2>&1 | head -12; mkdir -p web src/many
python3 -I - <<'P'
import os
for n in range(3000):
    with open(f"src/many/file-{n:06d}.txt", "wb") as f: f.write(f"File {n}.\n".encode() * 3)
for name in ("hold", "404", "500", "drop", "short", "quick1", "quick2", "quick3", "quick4", "quick5"):
    with open(f"src/{name}.bin", "wb") as f: f.write(f"MARK-{name}-".encode().ljust(64, b".") + os.urandom(2 << 20))
P
hdiutil create -quiet -srcfolder src -fs HFS+ -format UDTO -volname WAY web/raw
python3 -I - <<'P'
import json, mmap
rules = []
with open("web/raw.cdr", "rb") as f:
    data = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)
    for name, wait in {"hold": 15, "404": "404:0", "500": "500:0", "drop": "drop:0", "short": "short:0"}.items():
        at = data.find(f"MARK-{name}-".encode()); rules.append([at, at + (2 << 20), wait])
json.dump(rules, open("rules.json", "w"))
P
chmod 755 slow_server3.py sbx; python3 -I slow_server3.py web/raw.cdr http.log rules.json > server.txt 2>&1 & server=$!; for i in {1..50}; do curl -s -o /dev/null -r 0-1 http://127.0.0.1:8099/x && break; sleep 0.2; done; rm -f http.log
now() { python3 -c 'import time; print(time.time())'; }; since() { python3 -c "import time; print(round(time.time() - $1, 1), 's')"; }
U=http://127.0.0.1:8099/secret/raw.cdr
read_it() { s=$(now); r=$(dd if=$1 of=/tmp/block.$$ bs=4096 count=1 2>&1 | grep -v records | tr '\n' ' ' | cut -c1-120); echo "  $1 $(since $s) $r"; }
echo "== who connects"; echo "  as $(id -un)"
diskutil image attach --readOnly $U; sleep 2
dd if=/Volumes/WAY/hold.bin of=/dev/null bs=4096 count=1 2> /dev/null & sleep 2
netstat -anvp tcp | head -2 | tail -1; netstat -anvp tcp | grep "127.0.0.1.8099 .*ESTAB"; ps -axo user,uid,pid,command | grep diskimagesiod | grep -v grep; wait %2 2>/dev/null
echo "== a second image and another user"
diskutil image attach --readOnly "$U?second" | tail -1; ps -axo user,uid,pid,command | grep diskimagesiod | grep -v grep
sudo sysadminctl -addUser other -password "$(uuidgen)" > /dev/null 2>&1
sudo -u other diskutil image attach --readOnly "$U" 2>&1 | tail -3; ps -axo user,uid,pid,command | grep diskimagesiod | grep -v grep; mount | grep WAY
for v in /Volumes/WAY*; do diskutil eject $v 2>&1 | tail -1; done; sudo -u other hdiutil info | grep http
echo "== errors"
[ -d /Volumes/WAY ] || diskutil image attach --readOnly $U | tail -1; sleep 2
for k in 404 quick1 500 quick2 drop quick3 short quick4; do read_it /Volumes/WAY/$k.bin; done; ls /Volumes/WAY/many | wc -l; diskutil eject /Volumes/WAY | tail -1
echo "== from the App Sandbox"
./sbx "diskutil image attach --readOnly $U" 2>&1 | tail -4; ls -d /Volumes/WAY* 2>&1; diskutil eject /Volumes/WAY > /dev/null 2>&1
./sbx "hdiutil attach -readonly $U" 2>&1 | tail -4; ls -d /Volumes/WAY* 2>&1; diskutil eject /Volumes/WAY > /dev/null 2>&1
echo "== DiskImageMounter"
open -a DiskImageMounter $U 2>&1; sleep 15; ls -d /Volumes/WAY* 2>&1; diskutil eject /Volumes/WAY > /dev/null 2>&1; screencapture -x mounter.png; osascript -e 'tell application "DiskImageMounter" to quit' > /dev/null 2>&1; pkill -x DiskImageMounter
echo "== SMB from the App Sandbox"
mkdir -p /Users/Shared/plain; echo other > /Users/Shared/plain/other.txt
sudo sysadminctl -smbGuestAccess on 2>&1 | tail -1; sudo sharing -a /Users/Shared/plain -S Plain -s 001 -g 001 2>&1
sudo launchctl enable system/com.apple.smbd; sudo launchctl bootstrap system /System/Library/LaunchDaemons/com.apple.smbd.plist 2>&1; sudo launchctl kickstart system/com.apple.smbd; sleep 3
./sbx 'mkdir -p "$HOME/p"; mount_smbfs -N -o rdonly //guest:@127.0.0.1/Plain "$HOME/p"; echo "exit $?"; ls "$HOME/p"' 2>&1; mount | grep smb
cat http.log | awk '$5!="waited=0" || $6 ~ /404|500|drop|short/' | head -30
echo finished
