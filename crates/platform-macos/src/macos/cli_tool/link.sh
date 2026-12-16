#!/bin/sh
# The app passes this fixed program to /bin/sh. The system action uses
# the same program and system binaries, never the executable in the bundle.
set -eu
PATH=/usr/bin:/bin
export PATH
unset CDPATH
umask 022
action=$1
folder=$2
tool=$3
expected=$4
link=arcforge-cli
attribute=com.stokaro.arcforge.cli-link

answer() { printf '%s\n' "$1"; exit 0; }

# Anchor the work in this directory. Do not follow a redirected .local,
# /usr/local or bin. Inspecting a location never creates a folder.
parent=$(/usr/bin/dirname "$folder")
if [ -L "$parent" ] || [ -L "$folder" ]; then answer folder; fi
if [ ! -d "$folder" ]; then
    if [ -e "$folder" ]; then answer folder; fi
    case "$action" in
        inspect) answer missing ;;
        install) /bin/mkdir -p "$folder" ;;
        *) answer conflict ;;
    esac
fi
cd -P "$folder"
[ "$PWD" = "$folder" ] || answer folder

# A manual link, even to this same app, has no receipt. The receipt is
# on the symlink itself. A copy with a different inode is not ours.
stamp() { /usr/bin/stat -f '%i:%B' "$1"; }
check_link() {
    [ -L "$link" ] || answer conflict
    seen=$(stamp "$link")
    receipt=$(/usr/bin/xattr -s -p "$attribute" "$link" 2>/dev/null) || answer conflict
    [ "$receipt" = "$seen" ] || answer conflict
    [ "$action" = inspect ] || [ "$seen" = "$expected" ] || answer conflict
}

case "$action" in
    inspect)
        if [ ! -L "$link" ] && [ ! -e "$link" ]; then answer missing; fi
        check_link
        if [ ! -f "$link" ]; then answer "stale $seen"; fi
        if [ "$(/usr/bin/readlink "$link")" = "$tool" ]; then answer "current $seen"; fi
        answer "other $seen" ;;
    remove)
        check_link
        /bin/unlink "$link"
        answer "done" ;;
    install)
        if [ -L "$link" ] || [ -e "$link" ]; then answer conflict; fi ;;
    repair) check_link ;;
    *) exit 1 ;;
esac

# Prepare and mark the new link before touching an old one. ln -P links
# the symlink itself into the directory and cannot replace an existing name.
work=$(/usr/bin/mktemp -d .arcforge-cli.XXXXXXXX)
trap '/bin/unlink "$work/$link" 2>/dev/null || :; /bin/rmdir "$work" 2>/dev/null || :' EXIT
/bin/ln -s "$tool" "$work/$link"
/usr/bin/xattr -s -w "$attribute" "$(stamp "$work/$link")" "$work/$link"
if [ "$action" = repair ]; then
    check_link
    /bin/unlink "$link"
fi
/bin/ln -P "$work/$link" . || answer conflict
answer "done"
