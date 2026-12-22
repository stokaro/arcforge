sw_vers -productVersion; zsh install.sh
python3 -I - <<'P'
import os
for count in (10000, 30000, 100000):
    root = f"/Users/Shared/ways/many{count}"; os.makedirs(root, exist_ok=True)
    for n in range(count):
        with open(f"{root}/file-{n:06d}.txt", "wb") as f: f.write(f"File {n}.\n".encode() * 3)
P
rm -rf runs; mkdir runs
one() { python3 -I finder_compare.py "$@" 2>&1 | cut -c1-600; n=$1; python3 -I -c 'import json,sys; r=json.load(open(sys.argv[1])); print("ROWS", r["name"], r.get("rows_after"), "quiet", r.get("quiet_after"), r.get("finder_calls"), r.get("script"))' runs/$n.json; }
sizes() { for n in 10000 30000 100000; do one $1-$n $2/many$n runs --limit ${3:-400}; done; }
echo "== images"
hdiutil create -quiet -srcfolder /Users/Shared/ways -fs HFS+ -format UDRO -volname HFSWAY hfs.dmg; ls -la hfs.dmg
hdiutil create -quiet -srcfolder /Users/Shared/ways -fs APFS -format UDRO -volname APFSWAY apfs.dmg; ls -la apfs.dmg
echo "== SMB"
sudo sysadminctl -smbGuestAccess on 2>&1 | tail -1
sudo sharing -a /Users/Shared/ways -S Ways -s 001 -g 001 2>&1
sudo launchctl enable system/com.apple.smbd; sudo launchctl bootstrap system /System/Library/LaunchDaemons/com.apple.smbd.plist 2>&1; sudo launchctl kickstart system/com.apple.smbd; sleep 3
mkdir -p /tmp/smb; mount_smbfs -N //guest:@127.0.0.1/Ways /tmp/smb 2>&1; mount | grep -i smb
python3 -I caps.py /tmp/smb; smbutil statshares -m /tmp/smb 2>&1 | head -40
[ -d /tmp/smb/many10000 ] && sizes smb /tmp/smb
umount /tmp/smb
echo "== NFS"
echo "/Users/Shared/ways -ro -mapall=501 127.0.0.1" | sudo tee /etc/exports >/dev/null; sudo nfsd checkexports; sudo nfsd enable 2>&1; sudo nfsd start 2>&1; sudo nfsd update 2>&1; sleep 4; showmount -e 127.0.0.1
mkdir -p /tmp/nfs; sudo mount_nfs -o ro,vers=3,resvport,soft 127.0.0.1:/Users/Shared/ways /tmp/nfs 2>&1; mount | grep -i nfs
python3 -I caps.py /tmp/nfs; [ -d /tmp/nfs/many10000 ] && sizes nfs /tmp/nfs
sudo umount /tmp/nfs
echo "== HFS+ and APFS images"
hdiutil attach -readonly hfs.dmg | tail -1; python3 -I caps.py /Volumes/HFSWAY; sizes hfs /Volumes/HFSWAY; hdiutil detach /Volumes/HFSWAY
hdiutil attach -readonly apfs.dmg | tail -1; python3 -I caps.py /Volumes/APFSWAY; sizes apfsimage /Volumes/APFSWAY; hdiutil detach /Volumes/APFSWAY
echo "== HTTP"
python3 -I range_server.py $HOME /tmp/http.log & server=$!; sleep 1
time hdiutil attach -readonly http://127.0.0.1:8099/hfs.dmg 2>&1 | tail -2
[ -d /Volumes/HFSWAY ] && sizes http /Volumes/HFSWAY && hdiutil detach /Volumes/HFSWAY
awk '{c++; s+=$3} END {print "http requests", c, "bytes", s}' /tmp/http.log; head -5 /tmp/http.log; kill $server
echo "== image inside an FSKit volume"
python3 -I -c 'import zipfile; z=zipfile.ZipFile("image.zip","w",zipfile.ZIP_STORED); z.write("hfs.dmg"); z.close()'
mkdir -p /tmp/outer; mount -F -t arcforgefs -o rdonly,nobrowse image.zip /tmp/outer; ls -la /tmp/outer
time hdiutil attach -readonly /tmp/outer/hfs.dmg 2>&1 | tail -2
[ -d /Volumes/HFSWAY ] && sizes chain /Volumes/HFSWAY && hdiutil detach /Volumes/HFSWAY
umount /tmp/outer
echo finished
