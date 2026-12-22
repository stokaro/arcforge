sw_vers -productVersion; mkdir -p web runs src/many10000 src/many30000 src/many100000
python3 -I - <<'P'
import os
for count in (10000, 30000, 100000):
    for n in range(count):
        with open(f"src/many{count}/file-{n:06d}.txt", "wb") as f: f.write(f"File {n}.\n".encode() * 3)
for name in ("slow20", "slow200", "slowkill", "slowbusy", "slowforce", "slowdead", "quick1", "quick2"):
    with open(f"src/{name}.bin", "wb") as f: f.write(f"MARK-{name}-".encode().ljust(64, b".") + os.urandom(2 << 20))
P
hdiutil create -quiet -srcfolder src -fs HFS+ -format UDTO -volname WAY web/raw; ls -la web
echo "[]" > rules.json; python3 -I slow_server.py web/raw.cdr http.log rules.json > server.txt 2>&1 & server=$!; for i in {1..50}; do curl -s -o /dev/null -r 0-1 http://127.0.0.1:8099/x && break; sleep 0.2; done; rm -f http.log
used() { awk '{c++; s+=$4} END {print "  requests", c, "bytes", s}' http.log; }
now() { python3 -c 'import time; print(time.time())'; }; since() { python3 -c "import time; print(round(time.time() - $1, 1), 's')"; }
U=http://127.0.0.1:8099/secret-path/raw.cdr
on() { diskutil image attach --readOnly $U > attach.txt 2>&1; echo "  attach $?"; for i in 1 2 3 4 5; do [ -d /Volumes/WAY ] && break; sleep 1; done; }
one() { python3 -I finder_compare.py "$@" > /dev/null 2>&1; n=$1; python3 -I -c 'import json,sys; r=json.load(open(sys.argv[1])); print("ROWS", r["name"], r.get("rows_after"), "quiet", r.get("quiet_after"))' runs/$n.json; }
echo "== Finder"
for i in 1 2; do on; used; for n in 10000 30000 100000; do one dhttp$i-$n /Volumes/WAY/many$n runs --limit 300; done; used; diskutil eject /Volumes/WAY 2>&1 | tail -1; done
echo "== who sees it"
on; sudo sysadminctl -addUser other -password "$(uuidgen)" > /dev/null 2>&1; echo "info: $(sudo -u other hdiutil info 2>&1 | grep -c secret-path)"; echo "diskutil: $(sudo -u other diskutil image info 2>&1 | grep -c secret-path) $(sudo -u other diskutil info /dev/$(mount | awk '/WAY/ {print $1}' | xargs basename) 2>&1 | grep -c secret-path)"; echo "ps: $(sudo -u other ps -axo command | grep secret-path | grep -vc grep)"; echo "ioreg: $(sudo -u other ioreg -lw0 | grep -c secret-path)"; hdiutil info | grep -i "image-path\|process\|helper"; ps -axo user,pid,command | grep -i "diskimage" | grep -v grep | cut -c1-150
python3 -I - <<'P'
import json, mmap
rules = []
with open("web/raw.cdr", "rb") as f:
    data = mmap.mmap(f.fileno(), 0, access=mmap.ACCESS_READ)
    for name, wait in (("slow20", 20), ("slow200", 200), ("slowkill", 60), ("slowbusy", 60), ("slowforce", 60), ("slowdead", 40)):
        at = data.find(f"MARK-{name}-".encode()); rules.append([at, at + (2 << 20), wait])
json.dump(rules, open("rules.json", "w"))
P
read_it() { s=$(now); r=$(dd if=/Volumes/WAY/$1.bin of=/dev/null bs=4096 count=1 2>&1 | tail -1 | cut -c1-60); echo "  $1 $(since $s) $r"; }
echo "== side by side"
read_it slow20 & w=$!; sleep 3; read_it quick1; s=$(now); ls -la /Volumes/WAY/many30000 | wc -l; echo "  listing $(since $s)"; wait $w
echo "== long"; read_it slow200
echo "== kill a waiting reader"
dd if=/Volumes/WAY/slowkill.bin of=/dev/null bs=4096 count=1 2>/dev/null & p=$!; sleep 3; kill -9 $p; s=$(now); while ps -p $p -o stat= | grep -v Z > /dev/null; do sleep 0.5; done; echo "  gone after $(since $s)"
echo "== eject with a waiting reader"
dd if=/Volumes/WAY/slowbusy.bin of=/dev/null bs=4096 count=1 > busy.txt 2>&1 & sleep 3; s=$(now); diskutil eject /Volumes/WAY 2>&1 | tail -1; echo "  plain $(since $s)"; tail -1 busy.txt; [ -d /Volumes/WAY ] || on
dd if=/Volumes/WAY/slowforce.bin of=/dev/null bs=4096 count=1 > busy.txt 2>&1 & sleep 3; s=$(now); diskutil unmount force /Volumes/WAY 2>&1 | tail -1; echo "  forced $(since $s)"; tail -1 busy.txt; mount | grep WAY; hdiutil info | grep image-path
echo "== server ends"
[ -d /Volumes/WAY ] || on; ( sleep 5; kill $server ) & read_it slowdead; read_it quick2; s=$(now); diskutil eject /Volumes/WAY 2>&1 | tail -1; echo "  eject $(since $s)"; mount | grep WAY; hdiutil info | grep image-path
grep -v "waited=0" http.log; cut -d= -f3 http.log | sort | uniq -c | sort -rn | head -5
echo finished
