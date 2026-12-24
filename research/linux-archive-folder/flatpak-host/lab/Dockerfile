# The disposable lab of the host service study (#902): GNOME 51 and Plasma 6.7
# with real Flatpak, one user for each desktop. It needs a privileged
# container for systemd, FUSE and bubblewrap. Never put real data in it.
FROM ubuntu:26.10
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update -q && apt-get install -y -q --no-install-recommends \
    systemd systemd-sysv libpam-systemd dbus dbus-user-session dbus-x11 \
    flatpak bubblewrap xdg-dbus-proxy xdg-desktop-portal xdg-desktop-portal-gtk \
    xdg-desktop-portal-gnome xdg-desktop-portal-kde \
    gnome-shell gnome-session-bin gnome-settings-daemon nautilus \
    plasma-workspace plasma-desktop kwin-wayland dolphin kio-extras breeze breeze-icon-theme \
    plasma-integration fuse3 python3 python3-gi gir1.2-gtk-4.0 \
    at-spi2-core adwaita-icon-theme fonts-cantarell fonts-noto-core libgl1-mesa-dri imagemagick xvfb xdotool \
    procps psmisc ca-certificates shared-mime-info desktop-file-utils xdg-utils xwayland \
 && apt-get clean
# Ubuntu ships this file in the gnome-session package, which wants GDM.
RUN mkdir -p /etc/xdg/xdg-desktop-portal \
 && printf '[preferred]\ndefault=gnome;gtk;\n' >/etc/xdg/xdg-desktop-portal/gnome-portals.conf
RUN useradd -m -s /bin/bash gnome && useradd -m -s /bin/bash kde \
 && systemctl mask systemd-udevd.service systemd-networkd-wait-online.service systemd-networkd.service \
    systemd-networkd.socket getty@tty1.service console-getty.service \
 && systemctl set-default multi-user.target
CMD ["/lib/systemd/systemd"]
