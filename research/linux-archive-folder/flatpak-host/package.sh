#!/bin/bash
# Remove and install the test package while both sessions run (#902). Run as
# root in the lab.
#
#   bash package.sh FOLDERS.deb
set -u
here=$(dirname "$(realpath -- "$0")") deb=$(realpath -- "$1")
as() { bash "$here/lab/as.sh" "$@"; }
client() { as "$1" flatpak run --command=folder-client com.stokaro.ArcForge "${@:2}"; }
state() {
    as "$1" sh -c 'printf "%s mounts, service %s" "$(grep fuse.arcforge /proc/self/mounts |
        grep -c "$XDG_RUNTIME_DIR/")" "$(systemctl --user is-active arcforge-folders)"' 2>/dev/null
}
say() { printf '{"desktop": "%s", "scenario": "package", "step": "%s", "result": "%s"}\n' "$@"; }
for user in gnome kde; do
    as "$user" python3 -c "import sys; sys.path.insert(0, '$here'); import scenarios as s; s.service(); s.opened('package.zip')"
    say "$user" "folder open" "$(state "$user")"
done
start=$(date +%s%N)
apt-get remove -y -q arcforge-folders-study >/dev/null 2>&1
say both "removed in ms" "$((($(date +%s%N) - start) / 1000000))"
say both "files left" "$(find /usr -path '*arcforge-folders*' -o -name 'com.stokaro.ArcForgeFolders1*' | wc -l)"
for user in gnome kde; do
    say "$user" "after removal" "$(state "$user")"
    as "$user" systemctl --user stop arcforge-folders 2>/dev/null
    say "$user" "service stopped by hand" "$(state "$user")"
    as "$user" python3 "$here/scenarios.py" missing
    as "$user" python3 "$here/flows.py" "/home/$user/shots" work menu
done
start=$(date +%s%N)
apt-get install -y -q --no-install-recommends "$deb" >/dev/null 2>&1
say both "installed in ms" "$((($(date +%s%N) - start) / 1000000))"
for user in gnome kde; do
    say "$user" "first request after installation" "$(client "$user" hello | grep -c '"ok": \[1, ""\]') answered"
done
