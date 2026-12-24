#!/bin/bash
# Build and install the two test packages of the host service study (#902).
# Run as root in the disposable lab, never on a machine with real data.
#
#   bash build-apps.sh BUNDLE_DIR CLIENT.py
#
# BUNDLE_DIR holds afc, arcforge and arcforge-alert-gtk from a CI bundle.
# com.stokaro.ArcForge is the real application with the test client next to
# it. com.example.OtherArchiver has only the client. Both may call one exact
# bus name and get no device, host file, network or other bus access.
set -euo pipefail; umask 022
bundle=$(realpath -- "$1") client=$(realpath -- "$2")
service=com.stokaro.ArcForgeFolders1
work=$(mktemp -d)
trap 'rm -rf -- "$work"' EXIT
cd "$work"
for app in com.stokaro.ArcForge com.example.OtherArchiver; do
    mkdir -p "$app/files/bin"
    install -m 0755 "$client" "$app/files/bin/folder-client"
    command=folder-client
    if [ "$app" = com.stokaro.ArcForge ]; then
        install -m 0755 "$bundle/afc" "$bundle/arcforge" "$bundle/arcforge-alert-gtk" "$app/files/bin/"
        command=arcforge
        mkdir -p "$app/files/share/applications"
        printf '[Desktop Entry]\nType=Application\nName=ArcForge\nExec=arcforge -- %%F\nMimeType=application/zip;\n' \
            >"$app/files/share/applications/$app.desktop"
    fi
    printf '[Application]\nname=%s\nruntime=org.gnome.Platform/%s/50\n' \
        "$app" "$(flatpak --default-arch)" >"$app/metadata"
    flatpak build-finish --command="$command" --socket=wayland --socket=fallback-x11 \
        --share=ipc --talk-name="$service" "$app" >/dev/null
    flatpak build-export repo "$app" >/dev/null
    flatpak build-bundle repo "$app.flatpak" "$app"
    flatpak uninstall --system --noninteractive -y "$app" >/dev/null 2>&1 || true
    flatpak install --system --noninteractive -y --bundle "$app.flatpak" >/dev/null
    echo "== $app"
    flatpak info --system --show-permissions "$app"
done
