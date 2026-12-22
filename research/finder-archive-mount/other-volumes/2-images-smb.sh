sw_vers -productVersion
python3 -I - <<'P'
import os
for count in (10000, 30000, 100000):
    root = f"/Users/Shared/ways/many{count}"; os.makedirs(root, exist_ok=True)
    for n in range(count):
        with open(f"{root}/file-{n:06d}.txt", "wb") as f: f.write(f"File {n}.\n".encode() * 3)
P
rm -rf runs; mkdir runs
one() { python3 -I finder_compare.py "$@" > /dev/null 2>&1; n=$1; python3 -I -c 'import json,sys; r=json.load(open(sys.argv[1])); print("ROWS", r["name"], r.get("rows_after"), "quiet", r.get("quiet_after"))' runs/$n.json; }
sizes() { for n in 10000 30000 100000; do one $1-$n $2/many$n runs --limit 300; done; }
echo "== HTTP"
mkdir -p web; hdiutil create -quiet -srcfolder /Users/Shared/ways -fs HFS+ -format UDRO -volname HFSWAY web/hfs.dmg
python3 -I range_server.py $HOME/web /tmp/http.log > server.txt 2>&1 & server=$!; sleep 2
curl -sS -r 0-15 http://127.0.0.1:8099/hfs.dmg | wc -c; cat /tmp/http.log
hdiutil attach -readonly http://127.0.0.1:8099/hfs.dmg > attach.txt 2>&1; echo "attach $?"; cat attach.txt; awk '{c++; s+=$3} END {print "requests to attach", c, "bytes", s}' /tmp/http.log
mount | grep HFSWAY; python3 -I caps.py /Volumes/HFSWAY
ls /Volumes; if [ -d /Volumes/HFSWAY ]; then for i in 1 2; do sizes http$i /Volumes/HFSWAY; done; cmp /Volumes/HFSWAY/many100000/file-077777.txt /Users/Shared/ways/many100000/file-077777.txt && echo same; fi
awk '{c++; s+=$3} END {print "http requests", c, "bytes", s}' /tmp/http.log
[ -d /Volumes/HFSWAY ] && hdiutil detach /Volumes/HFSWAY; kill $server
log show --last 5m --predicate 'process CONTAINS "diskimages" OR process == "hdiutil"' 2>/dev/null | tail -30 | cut -c1-300
echo "== SMB"
sudo sysadminctl -smbGuestAccess on 2>&1 | tail -1
sudo sharing -a /Users/Shared/ways -S Ways -s 001 -g 001 2>&1
sudo launchctl enable system/com.apple.smbd; sudo launchctl bootstrap system /System/Library/LaunchDaemons/com.apple.smbd.plist 2>&1; sudo launchctl kickstart system/com.apple.smbd; sleep 3
for i in 1 2 3; do
  mkdir -p /tmp/smb$i; mount_smbfs -N -o rdonly,nobrowse //guest:@127.0.0.1:445/Ways /tmp/smb$i 2>&1; sizes smb$i /tmp/smb$i
  sleep 2; umount /tmp/smb$i && echo "unmounted"
done
echo "== HFS+ and APFS images"
hdiutil create -quiet -srcfolder /Users/Shared/ways -fs APFS -format UDRO -volname APFSWAY apfs.dmg
for i in 1 2; do
  hdiutil attach -readonly web/hfs.dmg > attach.txt 2>&1; sizes hfs$i /Volumes/HFSWAY; hdiutil detach /Volumes/HFSWAY 2>/dev/null
  hdiutil attach -readonly apfs.dmg > attach.txt 2>&1; sizes apfs$i /Volumes/APFSWAY; hdiutil detach /Volumes/APFSWAY 2>/dev/null
done
echo finished
