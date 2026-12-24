#!/bin/bash
# What a host service sees of a caller, and of a file while it changes (#902).
# Run as a session user in the lab, without the prototype service.
#
#   bash probe.sh >probe.jsonl
set -u
here=$(dirname "$(realpath -- "$0")") app=com.stokaro.ArcForge name=com.stokaro.ArcForgeFolders1
log=~/probe.log
systemctl --user stop arcforge-folders 2>/dev/null
mkdir -p ~/Documents && cd ~/Documents || exit 1
case_() { printf '{"desktop": "%s", "case": "%s"}\n' "$XDG_CURRENT_DESKTOP" "$1"; }
start() {
    systemctl --user stop lab-probe 2>/dev/null
    rm -f "$log"
    systemd-run -q --user --unit=lab-probe --collect -p "StandardOutput=append:$log" python3 "$here/probe.py"
    gdbus wait --session --timeout 10 "$name"
}
in_app() { flatpak run "${@:2}" --command=folder-client "$app" $1; }

start
case_ "test Flatpak"; in_app hello >/dev/null; cat "$log"; : >"$log"
case_ "without the permission"; in_app hello --no-talk-name="$name"; cat "$log"; : >"$log"
case_ "another Flatpak"; flatpak run com.example.OtherArchiver hello >/dev/null; cat "$log"; : >"$log"
case_ "host program"; python3 "$here/client.py" hello >/dev/null; cat "$log"; : >"$log"
case_ "host program with a forged file"
printf '[Application]\nname=%s\n[Instance]\ninstance-id=1\n' "$app" >~/forged
bwrap --ro-bind /usr /usr --symlink usr/lib /lib --symlink usr/bin /bin --ro-bind /etc /etc --ro-bind /opt /opt \
    --dev /dev --proc /proc --bind "$XDG_RUNTIME_DIR" "$XDG_RUNTIME_DIR" --ro-bind ~/forged /.flatpak-info \
    python3 "$here/client.py" hello >/dev/null
cat "$log"
rm -f ~/forged

change() { # CASE COMMAND: hold the descriptor, change the file, print what is seen
    start
    rm -f probe.zip moved.zip
    python3 -c "import zipfile; zipfile.ZipFile('probe.zip', 'w').writestr('Notes.txt', 'A' * 400)"
    document=$(flatpak document-export --app="$app" -r "$PWD/probe.zip")
    flatpak run --command=folder-client "$app" open --file "$document" >/dev/null
    sleep 1
    : >"$log"
    case_ "$1"
    eval "$2"
    sleep 2
    cat "$log"
}
change "written, time restored" 'touch -r probe.zip ~/stamp; printf X | dd of=probe.zip bs=1 seek=60 conv=notrunc status=none; touch -r ~/stamp probe.zip'
change "truncated" 'truncate -s 100 probe.zip'
change "replaced" 'printf new >new.zip; mv new.zip probe.zip'
change "moved" 'mv probe.zip moved.zip'
change "deleted" 'rm probe.zip'
change "permission revoked" 'flatpak document-unexport "$PWD/probe.zip"'
change "document portal restarted" 'systemctl --user restart xdg-document-portal'
systemctl --user stop lab-probe
rm -f probe.zip moved.zip ~/stamp "$log"
