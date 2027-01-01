#!/usr/bin/env bash
# Extract a downloaded ZIP to a real share that cannot keep the download mark.
#
# Run this only in a disposable Mac test VM (scripts/macos_test_vm.py). It
# installs Samba with Homebrew, starts it as root on a local port and mounts a
# share that vetoes ._ files, as some NAS administrators set up. macOS then
# has nowhere to keep extended attributes, and answers EPERM.
#
#     check_macos_unmarked_share.sh DRIVER ARCFORGE OUTPUT_DIR
set -euo pipefail

[[ "${ARCFORGE_DISPOSABLE_MAC:-}" == 1 && "$(sysctl -n kern.hv_vmm_present)" == 1 ]]
driver=$1
program=$2
output=$3
[[ -x "$driver" && -x "$program" && ! -e "$output" ]]
mkdir -p "$output"

export HOMEBREW_NO_AUTO_UPDATE=1 HOMEBREW_NO_INSTALL_CLEANUP=1
brew=$(command -v brew || echo /opt/homebrew/bin/brew)
"$brew" list samba >/dev/null 2>&1 || "$brew" install -q samba >&2
smbd="$("$brew" --prefix samba)/sbin/samba-dot-org-smbd"
[[ -x "$smbd" ]]

root=$(mktemp -d /private/tmp/ArcForge.XXXXXX)
work=$(mktemp -d /private/tmp/share-server.XXXXXX)
share="$root/Projects"
mkdir "$share" "$work/files" "$work/state" "$root/Archive fixtures" "$root/recovery"
chmod 777 "$work/files"
chmod 755 "$work"
port=4450
cat >"$work/smb.conf" <<CONF
[global]
  server role = standalone server
  server smb transports = $port
  interfaces = lo0
  bind interfaces only = yes
  map to guest = Bad User
  guest account = $USER
  private dir = $work/state
  lock directory = $work/state
  state directory = $work/state
  cache directory = $work/state
  pid directory = $work/state
  ncalrpc dir = $work/state/ncalrpc
  disable spoolss = yes
  load printers = no
[Projects]
  path = $work/files
  read only = no
  guest ok = yes
  force user = $USER
  ea support = no
  nt acl support = no
  create mask = 0777
  directory mask = 0777
  store dos attributes = no
  map archive = no
  veto files = /._*/.DS_Store/
  delete veto files = yes
CONF

cleanup() {
  umount "$share" 2>/dev/null || diskutil unmount force "$share" >/dev/null || true
  if [[ -s "$work/state/smbd.pid" ]]; then
    sudo -n kill "$(sudo -n cat "$work/state/smbd.pid")" || true
  fi
}
trap cleanup EXIT

# The test image's account has this public password. Samba needs root, and it
# stops at the end of a piped input.
echo admin | sudo -S -v 2>/dev/null
# shellcheck disable=SC2024 # the log belongs to this account
sudo -n -b "$smbd" --foreground --no-process-group --debug-stdout \
  --configfile="$work/smb.conf" </dev/null >"$work/smbd.log" 2>&1
for _ in $(seq 60); do
  nc -z 127.0.0.1 "$port" 2>/dev/null && break
  sleep 0.5
done
nc -z 127.0.0.1 "$port"
mount_smbfs -N "//guest@127.0.0.1:$port/Projects" "$share"
# The server itself must take a file in a new folder. Otherwise a mistake in
# its setup would look like one of ArcForge.
mkdir "$share/control"
echo control >"$share/control/file"
rm -r "$share/control"

export REPLAY_SHARE="$share"
export REPLAY_FIXTURES="$root/Archive fixtures"
export TMPDIR="$root/recovery/"
"$driver" "$program" --workspace-share "$output"
