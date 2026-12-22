sw_vers -productVersion; mkdir -p web src/many runs
python3 -I - <<'P'
import os
for n in range(30000):
    with open(f"src/many/file-{n:06d}.txt", "wb") as f: f.write(f"File {n}.\n".encode() * 3)
for name in ("slow20", "slow70", "slow200", "slowkill", "slowbusy", "slowdead", "quick"):
    with open(f"src/{name}.bin", "wb") as f: f.write(f"MARK-{name}-".encode().ljust(64, b".") + os.urandom(2 << 20))
P
hdiutil create -quiet -srcfolder src -fs HFS+ -format UDRO -volname WAY web/hfs.dmg
hdiutil create -quiet -srcfolder src -fs HFS+ -format UDTO -volname WAY web/raw; ls -la web
serve() { echo "[]" > rules.json; rm -f http.log; python3 -I slow_server.py $1 http.log rules.json > server.txt 2>&1 & server=$!; for i in {1..50}; do curl -s -o /dev/null -r 0-1 http://127.0.0.1:8099/x && break; sleep 0.2; done; rm -f http.log; }
used() { awk '{c++; s+=$4} END {print "  requests", c, "bytes", s}' http.log; }
U=http://127.0.0.1:8099
for k in "hfs.dmg:" "hfs.dmg:-noverify" "raw.cdr:" "raw.cdr:-noverify"; do
  f=${k%%:*}; o=${k#*:}; serve web/$f; echo "== attach $f $o"
  s=$(date +%s); hdiutil attach -readonly $=o $U/$f > attach.txt 2>&1; echo "  code $? $(( $(date +%s) - s )) s"; grep -v WARN attach.txt; used
  hdiutil detach /Volumes/WAY > /dev/null 2>&1; kill $server
done
serve web/raw.cdr
echo "== diskutil image attach"; diskutil image attach --readOnly $U/raw.cdr > attach.txt 2>&1; echo "  code $?"; head -5 attach.txt; used; diskutil eject /Volumes/WAY > /dev/null 2>&1
echo "== private mount point"
mkdir -p -m 700 private; hdiutil attach -readonly -noverify -mountrandom $PWD/private $U/raw.cdr > attach.txt 2>&1; M=$(find private -mindepth 1 -maxdepth 1); echo "$M"; mount | grep private
sudo sysadminctl -addUser other -password "$(uuidgen)" > /dev/null 2>&1; sudo -u other ls "$PWD/$M" 2>&1 | head -2; echo "-- info as another user"; sudo -u other hdiutil info 2>&1 | grep -c 8099; ps -axo user,command | grep 8099 | grep -v grep | cut -c1-160
D=$(mount | grep private | awk '{print $1}')
hdiutil detach $D > /dev/null 2>&1
echo "== slow reads"
hdiutil attach -readonly -noverify $U/raw.cdr > attach.txt 2>&1; mount | grep WAY
python3 -I - <<'P'
import json, mmap
rules = []
with open("web/raw.cdr", "rb") as f:
    data = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)
    for name, wait in (("slow20", 20), ("slow70", 70), ("slow200", 200), ("slowkill", 90), ("slowbusy", 90), ("slowdead", 40)):
        at = data.find(f"MARK-{name}-".encode()); print(name, at); rules.append([at, at + (2 << 20), wait])
json.dump(rules, open("rules.json", "w"))
P
read_it() { s=$(date +%s); dd if=/Volumes/WAY/$1.bin of=/dev/null bs=4096 count=1 2>&1 | tail -1 | cut -c1-60; echo "  $1 $(( $(date +%s) - s )) s"; }
read_it slow20 & sleep 3; read_it quick; s=$(date +%s); ls /Volumes/WAY/many | wc -l; echo "  listing $(( $(date +%s) - s )) s"; wait %read_it 2>/dev/null; sleep 20
read_it slow70; read_it slow200
echo "== kill a waiting reader"
dd if=/Volumes/WAY/slowkill.bin of=/dev/null bs=4096 count=1 2>/dev/null & p=$!; sleep 3; kill -9 $p; s=$(date +%s); while ps -p $p -o stat= | grep -v Z > /dev/null; do sleep 1; done; echo "  gone after $(( $(date +%s) - s )) s"
echo "== eject with a waiting reader"
dd if=/Volumes/WAY/slowbusy.bin of=/dev/null bs=4096 count=1 > busy.txt 2>&1 & sleep 3; s=$(date +%s); hdiutil detach /Volumes/WAY 2>&1 | grep -v WARN; echo "  plain $(( $(date +%s) - s )) s"; s=$(date +%s); hdiutil detach -force /Volumes/WAY 2>&1 | grep -v WARN; echo "  forced $(( $(date +%s) - s )) s"; cat busy.txt | head -2; mount | grep WAY
echo "== server ends"
sleep 5; hdiutil attach -readonly -noverify $U/raw.cdr > attach.txt 2>&1; kill $server; sleep 1; read_it slowdead; read_it quick; s=$(date +%s); hdiutil detach /Volumes/WAY 2>&1 | grep -v WARN; echo "  detach $(( $(date +%s) - s )) s"; mount | grep WAY
grep -v "waited=0" http.log | head -40
echo finished
