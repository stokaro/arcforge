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
link=afc
# Versions before #860 made the same link under this name.
old=arcforge-cli
attribute=com.stokaro.arcforge.cli-link

answer() { printf '%s\n' "$1"; exit 0; }

# Authorization may take time. Recheck the same target after the system
# prompt, before creating folders or changing an existing link.
check_tool() {
    [ ! -L "$tool" ] && [ -f "$tool" ] && [ -x "$tool" ] || answer no-tool
}
case "$action" in
    install|repair) check_tool ;;
esac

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
[ ! -L "$parent" ] && [ ! -L "$folder" ] || answer folder
if [ "$folder" = /usr/local/bin ] && [ "$PWD" != "$folder" ]; then answer folder; fi

# A manual link, even to this same app, has no receipt. The receipt is
# on the symlink itself. A copy with a different inode is not ours.
stamp() { /usr/bin/stat -f '%i:%B' "$1"; }
check_link() {
    [ -L "$1" ] || answer conflict
    seen=$(stamp "$1")
    receipt=$(/usr/bin/xattr -s -p "$attribute" "$1" 2>/dev/null) || answer conflict
    [ "$receipt" = "$seen" ] || answer conflict
    [ "$action" = inspect ] || [ "$seen" = "$expected" ] || answer conflict
}
# Whether an old link at $1 has its intact receipt. It never answers.
old_is_ours() {
    [ -L "$1" ] || return 1
    old_receipt=$(/usr/bin/xattr -s -p "$attribute" "$1" 2>/dev/null) || return 1
    [ "$old_receipt" = "$(stamp "$1")" ]
}

case "$action" in
    inspect)
        if [ ! -L "$link" ] && [ ! -e "$link" ]; then
            if old_is_ours "$old"; then answer "old $(stamp "$old")"; fi
            answer missing
        fi
        check_link "$link"
        if [ ! -f "$link" ] || [ ! -x "$link" ]; then answer "stale $seen"; fi
        if [ "$(/usr/bin/readlink "$link")" = "$tool" ]; then answer "current $seen"; fi
        answer "other $seen" ;;
    remove|repair) check_link "$link" ;;
    install)
        if [ -L "$link" ] || [ -e "$link" ]; then answer conflict; fi ;;
    retire)
        old_is_ours "$old" || answer conflict
        [ "$(stamp "$old")" = "$expected" ] || answer conflict ;;
    *) exit 1 ;;
esac

# Prepare and mark the new link before touching an old one. ln -P links
# the symlink itself into the directory and cannot replace an existing name.
work=$(/usr/bin/mktemp -d .afc.XXXXXXXX)
previous="$work/previous"
retired=
cleanup() {
    # Never overwrite a newcomer, even on rollback. If another program
    # won the name, leave the prior link in its private backup folder.
    if [ -L "$previous/$link" ] || [ -e "$previous/$link" ]; then
        /bin/mv -hn "$previous/$link" . || :
    fi
    if [ -L "$work/old/$old" ]; then /bin/mv -hn "$work/old/$old" . || :; fi
    if [ -L "$work/$link" ]; then /bin/unlink "$work/$link" || :; fi
    /bin/rmdir "$previous" "$work/old" "$work" 2>/dev/null || :
}
trap cleanup EXIT
# The old link goes with every change, and only when it is ours: it is
# moved aside, checked there, and put back when it is not.
retire_old() {
    old_is_ours "$old" || return 0
    /bin/mkdir "$work/old"
    /bin/mv -hn "$old" "$work/old/" || return 0
    if old_is_ours "$work/old/$old"; then
        /bin/unlink "$work/old/$old"
        retired=" old"
    fi
}
if [ "$action" = retire ]; then
    retire_old
    [ -n "$retired" ] || answer conflict
    cleanup
    trap - EXIT
    answer "done$retired"
fi
if [ "$action" != remove ]; then
    /bin/ln -s "$tool" "$work/$link"
    /usr/bin/xattr -s -w "$attribute" "$(stamp "$work/$link")" "$work/$link"
    check_tool
fi
if [ "$action" != install ]; then
    /bin/mkdir "$previous"
    check_link "$link"
    /bin/mv -hn "$link" "$previous"
    check_link "$previous/$link"
fi
if [ "$action" != remove ]; then
    /bin/ln -P "$work/$link" . || answer conflict
fi
if [ "$action" != install ]; then
    /bin/unlink "$previous/$link"
fi
retire_old
cleanup
trap - EXIT
answer "done$retired"
