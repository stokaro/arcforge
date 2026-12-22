sw_vers -productVersion; mkdir -p web src/many
python3 -I - <<'P'
import os
for n in range(30000):
    with open(f"src/many/file-{n:06d}.txt", "wb") as f: f.write(f"File {n}.\n".encode() * 3)
with open("src/big.bin", "wb") as f: f.write(os.urandom(300 << 20))
P
hdiutil create -quiet -srcfolder src -fs HFS+ -format UDTO -volname WAY web/raw; ls -la web | tail -1; echo "[]" > rules.json
chmod 755 slow_server3.py sbo; python3 -I slow_server3.py web/raw.cdr http.log rules.json > server.txt 2>&1 & server=$!; for i in {1..50}; do curl -s -o /dev/null -r 0-1 http://127.0.0.1:8099/x && break; sleep 0.2; done; rm -f http.log
used() { awk '{c++; s+=$4} END {print "  requests", c, "bytes", s}' http.log; rm -f http.log; }
up() { ls -d /Volumes/* | grep WAY || echo "  not mounted"; }
U=http://127.0.0.1:8099/secret/raw.cdr
echo "== diskutil"; diskutil image attach --readOnly $U 2>&1 | tail -2; sleep 2; up; used; diskutil eject /Volumes/WAY 2>&1 | tail -1
echo "== hdiutil"; hdiutil attach -readonly $U 2>&1 | tail -2; sleep 2; up; used; diskutil eject /Volumes/WAY 2>&1 | tail -1
echo "== sandboxed application"
./sbo open $U; sleep 15; up; used; mount | grep WAY; ps -axo user,pid,command | grep -i "diskimagesiod\|hdiejectd\|DiskImageMounter\|diskimages-helper" | grep -v grep; hdiutil info | grep -B1 -A12 "http:" | grep -i "path\|process\|user\|read"
screencapture -x opened.png; ./sbo read /Volumes/WAY; ./sbo show /Volumes/WAY; sleep 3; screencapture -x shown.png; used
time ./sbo eject /Volumes/WAY; sleep 1; up; osascript -e 'tell application "Finder" to close windows' > /dev/null 2>&1
echo "== twice, and without a suffix"
./sbo open $U; sleep 5; ./sbo open "$U"; sleep 5; up; ./sbo eject /Volumes/WAY; sleep 1; up; used
echo "== wrong image"; ./sbo open http://127.0.0.1:8098/none.cdr; sleep 8; screencapture -x wrong.png; up
echo finished
