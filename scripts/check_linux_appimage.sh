#!/usr/bin/env bash
# Exercise an AppImage and its no-FUSE launch path on the native architecture.
set -euo pipefail

if [[ $# != 1 ]]; then
    echo "Usage: $0 ARCFORGE.AppImage" >&2
    exit 2
fi

image=$(realpath -- "$1")
digest=$(sha256sum -- "$image")
cmp <(printf '%s  %s\n' "${digest%% *}" "$(basename "$image")") "$image.sha256"
offset_expected=$(sed -n 's/^ *"runtime_elf_bytes": \([0-9][0-9]*\),\{0,1\}$/\1/p' \
    "$(dirname "$image")/APPIMAGE-RUNTIME.json")
[[ $offset_expected =~ ^[1-9][0-9]*$ ]]
test -x "$image"

scratch=$(mktemp -d)
children=()
cleanup() {
    local child
    for child in "${children[@]}"; do wait "$child" || true; done
    rm -rf -- "$scratch"
}
trap cleanup EXIT
mkdir "$scratch"/{config,data,no-tools,runtime}
cp "$image" "$scratch/ArcForge fixture.AppImage"
image="$scratch/ArcForge fixture.AppImage"
test "$(sha256sum -- "$image" | cut -d ' ' -f 1)" = "${digest%% *}"
unset TARGET_APPIMAGE NO_CLEANUP ARCFORGE_PORTABLE_HOME
export XDG_CONFIG_HOME="$scratch/config" XDG_DATA_HOME="$scratch/data"
export TMPDIR="$scratch/runtime" APPIMAGE_EXTRACT_AND_RUN=1
cd "$scratch"

offset=$("$image" --appimage-offset)
test "$offset" = "$offset_expected"
"$image" --version

app_cli() {
    PATH="$scratch/no-tools" "$image" --cli "$@"
}

app_cli --version
printf 'ArcForge AppImage lifecycle fixture\n' > message.txt
app_cli create message.txt --output fixture.zip

# Hold both CLI processes on separate synthetic inputs while inspecting the
# paths they are running from. One launch relies on the command-line flag.
mkfifo first-input second-input
exec {first_input}<>first-input {second_input}<>second-input
timeout --signal=KILL 30s env -u APPIMAGE_EXTRACT_AND_RUN PATH="$scratch/no-tools" \
    "$image" --appimage-extract-and-run --cli list fixture.zip --password-stdin <&"$first_input" &
children+=("$!")
timeout --signal=KILL 30s env PATH="$scratch/no-tools" \
    "$image" --cli list fixture.zip --password-stdin <&"$second_input" &
children+=("$!")
shopt -s nullglob
for ((attempt = 0; attempt < 160; attempt++)); do
    extracted=("$TMPDIR"/appimage_extracted_*)
    if (( ${#extracted[@]} == 2 )) && [[ -x "${extracted[0]}/AppRun" && -x "${extracted[1]}/AppRun" ]]; then
        break
    fi
    sleep 0.1
done
isolated=false
if (( ${#extracted[@]} == 2 )) && [[ -x "${extracted[0]}/AppRun" && -x "${extracted[1]}/AppRun" ]] &&
    [[ $(stat -c '%a' "${extracted[0]}") == 700 && $(stat -c '%a' "${extracted[1]}") == 700 ]]; then
    isolated=true
fi
printf 'fixture-only\n' >&"$first_input"
printf 'fixture-only\n' >&"$second_input"
exec {first_input}>&- {second_input}>&-
pair_status=0
for child in "${children[@]}"; do wait "$child" || pair_status=1; done
children=()
remaining=("$TMPDIR"/appimage_extracted_*)
[[ $isolated == true && $pair_status == 0 && ${#remaining[@]} == 0 ]]

cp message.txt -- --appimage-extract-and-run
app_cli create --output literal.zip -- --appimage-extract-and-run
app_cli extract literal.zip --output extracted-literal
cmp message.txt extracted-literal/--appimage-extract-and-run

app_cli create message.txt --output fixture.7z --format 7z
app_cli create message.txt --output fixture.tar --format tar
app_cli test fixture.zip
app_cli test fixture.7z
for extension in zip 7z tar; do
    app_cli extract "fixture.$extension" --output "extracted-$extension"
    cmp message.txt "extracted-$extension/message.txt"
done
# ArcForge keeps the empty, user-specific recovery root between launches.
# Neither an unpacked image nor an active recovery session should remain.
recovery="$scratch/runtime/arcforge-$(id -u)"
if [[ -d "$recovery" && ! -L "$recovery" ]]; then
    rmdir "$recovery"
fi
rmdir "$scratch/runtime"
sed -n '/^PRETTY_NAME=/p' /etc/os-release
printf 'Verified ArcForge AppImage extraction, launch, ZIP/7z/TAR operations, and cleanup on %s\n' "$(uname -m)"
