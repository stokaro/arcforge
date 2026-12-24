#!/bin/bash
# Start the desktop session of this user, "gnome" or "kde", at 1280 x 800.
# GNOME Shell runs headless. KWin runs in an Xvfb window, because its virtual
# backend has no OpenGL here.
set -eu
screen=1280x800
mkdir -p ~/.config/systemd/user ~/.local/share/dbus-1/services
if [ "$USER" = gnome ]; then
    settings="XDG_CURRENT_DESKTOP=GNOME XDG_SESSION_DESKTOP=gnome"
    manager="/usr/bin/nautilus --gapplication-service"
else
    settings="XDG_CURRENT_DESKTOP=KDE XDG_SESSION_DESKTOP=KDE KDE_FULL_SESSION=true KDE_SESSION_VERSION=6 QT_QPA_PLATFORM=wayland"
    manager="/usr/bin/dolphin --daemon"
fi
settings="$settings XDG_SESSION_TYPE=wayland WAYLAND_DISPLAY=wayland-lab LIBGL_ALWAYS_SOFTWARE=1"
printf '%s\n' $settings >~/.session-env
set -a; . ~/.session-env; set +a
# Both file managers are installed and claim the same name.
printf '[D-BUS Service]\nName=org.freedesktop.FileManager1\nExec=%s\n' "$manager" \
    >~/.local/share/dbus-1/services/org.freedesktop.FileManager1.service
gdbus call --session -d org.freedesktop.DBus -o / -m org.freedesktop.DBus.ReloadConfig >/dev/null
dbus-update-activation-environment --systemd $(printf '%s\n' $settings | cut -d= -f1)
# The portal backend of GNOME starts only in a graphical session. The shell
# asks for it at once, and a failed first start blocks it for two minutes.
printf '[Unit]\nDescription=Lab session\nBindsTo=graphical-session.target\n' >~/.config/systemd/user/lab-session.target
systemctl --user daemon-reload
systemctl --user start lab-session.target
if [ "$USER" = gnome ]; then
    gsettings set org.gnome.desktop.interface enable-animations false
    gsettings set org.gnome.desktop.interface enable-hot-corners false
    gsettings set org.gnome.desktop.session idle-delay 0
    gsettings set org.gnome.desktop.notifications show-banners false
    gsettings set org.gnome.shell welcome-dialog-last-shown-version 99.0
    systemd-run -q --user --unit=lab-shell --collect gnome-shell --headless --unsafe-mode --no-x11 \
        --virtual-monitor "$screen" --wayland-display wayland-lab
else
    printf '[Daemon]\nAutolock=false\nLockOnResume=false\n' >~/.config/kscreenlockerrc
    systemd-run -q --user --unit=lab-xvfb --collect Xvfb :77 -screen 0 "${screen}x24" -dpi 96 -nolisten tcp
    sleep 2
    systemd-run -q --user --unit=lab-kwin --collect --setenv=QT_QPA_PLATFORM= \
        kwin_wayland --x11-display :77 --width "${screen%x*}" --height "${screen#*x}" --socket wayland-lab --no-lockscreen
fi
for _ in $(seq 60); do [ -S "$XDG_RUNTIME_DIR/wayland-lab" ] && break; sleep .5; done
sleep 3
if [ "$USER" = kde ]; then
    systemd-run -q --user --unit=lab-kded --collect kded6
    systemd-run -q --user --unit=lab-plasma --collect plasmashell --no-respawn
else
    gdbus call --session -d org.gnome.Shell -o /org/gnome/Shell -m org.gnome.Shell.Eval 'Main.overview.hide(); 1' >/dev/null
fi
sleep 5
gdbus wait --session --timeout 60 org.freedesktop.portal.Desktop
gdbus call --session -d org.freedesktop.portal.Desktop -o /org/freedesktop/portal/desktop \
    -m org.freedesktop.DBus.Properties.Get org.freedesktop.portal.FileChooser version
