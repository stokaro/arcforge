#!/bin/bash
# Make a volume group of LVM with a volume of every kind that ArcForge reads, on
# five physical volumes, and write lines with the name of the volume to each. It
# needs a kernel with dm-raid, dm-mirror, dm-thin-pool, dm-snapshot and dm-cache,
# as a runner of GitHub has. lvm_kinds.py packs the result.
#
# usage: lvm_kinds.sh OUTPUT_FOLDER
set -eu
out=$1; mkdir -p "$out"; cd "$out"
export LC_ALL=C.UTF-8
sudo modprobe -a dm_raid dm_mirror dm_thin_pool dm_snapshot dm_cache dm_cache_smq
text() { python3 -c "import sys; n=int(sys.argv[2]); s=''.join(f'{i:07} {sys.argv[1]} has this line.\n' for i in range(n//20)); sys.stdout.write(s[:n])" "$1" "$2"; }
devices=()
for i in 0 1 2 3 4; do truncate -s 40M "pv$i.img"; devices+=("$(sudo losetup -f --show "pv$i.img")"); done
sudo pvcreate -q --dataalignment 64k --metadatasize 252k "${devices[@]}"
sudo vgcreate -q -s 64k vg_kinds "${devices[@]}"
where=()
make() { name=$1; size=$2; shift 2; sudo lvcreate -q -y -Wn -Zn -n "$name" -L "$size" "$@" vg_kinds "${where[@]}"; }
make r1 2M --type raid1 -m1 --nosync || make r1 2M --type raid1 -m1
make r1sync 2M --type raid1 -m1
make mir 2M --type mirror -m1 --mirrorlog core
make r0 2M --type raid0 -i2 -I 8k
make r0m 2M --type raid0_meta -i2 -I 8k
make r4 2M --type raid4 -i2 -I 8k
make r5 3M --type raid5 -i2 -I 8k
make r5la 3M --type raid5_la -i3 -I 8k
make r5ra 3M --type raid5_ra -i3 -I 8k
make r5rs 3M --type raid5_rs -i3 -I 8k
make r6 3M --type raid6 -i3 -I 8k
make r6nr 3M --type raid6_nr -i3 -I 8k
make r6nc 3M --type raid6_nc -i3 -I 8k
make r10 2M --type raid10 -i2 -m1 -I 8k
make origin 2M
where=("${devices[0]}"); make cached 2M; where=()
sudo lvcreate -q -y --type thin-pool -L 8M --poolmetadatasize 2M -c 64k -n pool vg_kinds
sudo lvcreate -q -y -Wn -V 20M --thinpool pool -n thin vg_kinds
for lv in r1 r1sync mir r0 r0m r4 r5 r5la r5ra r5rs r6 r6nr r6nc r10 origin cached; do
  size=$(sudo blockdev --getsize64 "/dev/vg_kinds/$lv"); text "$lv" "$size" | sudo dd of="/dev/vg_kinds/$lv" bs=64k iflag=fullblock conv=fsync status=none
done
text thin 1500000 | sudo dd of=/dev/vg_kinds/thin bs=64k iflag=fullblock conv=fsync,notrunc status=none
text "thin far" 300000 | sudo dd of=/dev/vg_kinds/thin bs=64k seek=200 iflag=fullblock conv=fsync,notrunc status=none
sudo lvcreate -q -y -s -n thinsnap vg_kinds/thin; sudo lvchange -ay -K vg_kinds/thinsnap
text "thin after" 200000 | sudo dd of=/dev/vg_kinds/thin bs=64k seek=3 iflag=fullblock conv=fsync,notrunc status=none
sudo lvcreate -q -y -s -L 1M -c 4k -n snap vg_kinds/origin
text "origin after" 300000 | sudo dd of=/dev/vg_kinds/origin bs=4k seek=10 iflag=fullblock conv=fsync,notrunc status=none
text "snap after" 50000 | sudo dd of=/dev/vg_kinds/snap bs=4k seek=200 iflag=fullblock conv=fsync,notrunc status=none
sudo lvcreate -q -y --type cache-pool -L 1M --poolmetadatasize 1M -n fast vg_kinds "${devices[1]}" && sudo lvconvert -q -y --type cache --cachemode writethrough --cachepool fast vg_kinds/cached || true
sync; sleep 5
sudo vgcfgbackup -q -f "$PWD/lvm-meta.txt" vg_kinds; sudo chmod a+r lvm-meta.txt
sudo vgchange -q -an vg_kinds
for d in "${devices[@]}"; do sudo losetup -d "$d"; done
sudo chown -R "$(id -u)" .
