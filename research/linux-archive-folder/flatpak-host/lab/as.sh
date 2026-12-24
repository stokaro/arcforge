#!/bin/bash
# as.sh USER COMMAND...: run a command in that user's desktop session.
umask 022
user=$1; shift
id=$(id -u "$user")
exec setpriv --reuid "$id" --regid "$id" --init-groups env -i HOME="/home/$user" USER="$user" LOGNAME="$user" \
    SHELL=/bin/bash LANG=C.UTF-8 PATH=/usr/local/bin:/usr/bin:/bin:/usr/sbin XDG_RUNTIME_DIR="/run/user/$id" \
    DBUS_SESSION_BUS_ADDRESS="unix:path=/run/user/$id/bus" \
    bash -c 'cd; set -a; [ -f ~/.session-env ] && . ~/.session-env; set +a; exec "$@"' bash "$@"
