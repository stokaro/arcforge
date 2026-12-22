sw_vers -productVersion; mkdir -p web src/many; for n in {1..2000}; do echo "File $n" > src/many/file-$n.txt; done; head -c 200000000 /dev/urandom > src/big.bin
hdiutil create -quiet -srcfolder src -fs HFS+ -format UDTO -volname WAY web/raw; echo "[]" > rules.json
chmod 755 slow_server3.py; python3 -I slow_server3.py web/raw.cdr http.log rules.json > server.txt 2>&1 & for i in {1..50}; do curl -s -o /dev/null -r 0-1 http://127.0.0.1:8099/x && break; sleep 0.2; done; rm -f http.log
U=http://127.0.0.1:8099/secret/raw.cdr; mkdir -m 700 private; mkdir private/at
diskutil image attach -help 2>&1 | head -40
diskutil image attach -readOnly $U 2>&1 | tail -3; sleep 2; mount | grep WAY; awk '{c++; s+=$4} END {print "  requests", c, "bytes", s}' http.log; netstat -anvp tcp | grep 8099 | head -4; ps -axo user,pid,command | grep -i "diskimage" | grep -v grep; ls /Volumes/WAY/many | wc -l; diskutil eject /Volumes/WAY
diskutil image attach -readOnly -mountPoint $PWD/private/at $U 2>&1 | tail -3; mount | grep private
