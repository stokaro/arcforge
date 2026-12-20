#!/bin/bash
# Prepare a disposable Ubuntu 26.04 container as the lab of the folder study
# (#881). Run as root inside a container started with
#
#   docker run -d --name LAB --device /dev/fuse --cap-add SYS_ADMIN \
#       --security-opt apparmor=unconfined --shm-size 1g ubuntu:26.04 sleep infinity
#
# then copy afc and arcforge-mount-probe (built from the probe branch) to
# /usr/local/bin. Never run this on a machine with real data.
set -euo pipefail
export DEBIAN_FRONTEND=noninteractive
apt-get update -q
apt-get install -y -q --no-install-recommends \
    nautilus gvfs gvfs-backends gvfs-fuse gvfs-daemons dolphin kio kio-extras kde-cli-tools \
    kio-fuse baloo6 localsearch tinysparql fuse3 libfuse3-dev archivemount libarchive-tools \
    libarchive-dev 7zip python3 python3-venv python3-pip python3-dev python3-gi at-spi2-core \
    dbus-x11 dbus-user-session xvfb xauth xdotool openbox imagemagick x11-utils \
    adwaita-icon-theme breeze-icon-theme breeze fonts-cantarell fonts-dejavu-core \
    fonts-noto-core libgl1-mesa-dri shared-mime-info xdg-utils qt6-qpa-plugins \
    build-essential pkg-config git libboost-dev time procps sqlite3 ca-certificates \
    glib-networking locales file qt6-svg-plugins kimageformat6-plugins

# An AppArmor profile of an Ubuntu 24.04 host attaches to /usr/bin/fusermount3
# by path, also inside the container, and the helper then fails to load libc
# ("cannot apply additional memory protection after relocation"). Keep the
# setuid helper at another path.
if [ ! -L /usr/bin/fusermount3 ]; then
    mv /usr/bin/fusermount3 /usr/local/sbin/fusermount3
    chmod 4755 /usr/local/sbin/fusermount3
    ln -s /usr/local/sbin/fusermount3 /usr/bin/fusermount3
fi

# fuse-archive 1.27: Google's repository is archived; its author continues it
# as mount-archive. The binary keeps its old name.
git clone -q https://github.com/fdegros/mount-archive /opt/mount-archive
git -C /opt/mount-archive checkout -q b4609b922f0996fdf5a0c27c8bb6bfa717d70678
make -C /opt/mount-archive -j"$(nproc)" >/dev/null
ln -sf /opt/mount-archive/out/fuse-archive /usr/local/bin/fuse-archive

python3 -m venv /opt/ratar
/opt/ratar/bin/pip install -q 'ratarmount[full]==1.3.0'
ln -sf /opt/ratar/bin/ratarmount /usr/local/bin/ratarmount

id lab >/dev/null 2>&1 || useradd -m -s /bin/bash lab
