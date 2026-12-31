#!/usr/bin/env bash
# Additional tests for a verified direct package on a disposable Mac.
# Exercise each document in a clean process. Only the settings for the
# next-launch check are shared. Do not copy scratch files into evidence.
set -euo pipefail

[[ "$GITHUB_ACTIONS" == true && "$RUNNER_ENVIRONMENT" == github-hosted ]]
[[ "$GITHUB_SHA" == "$(git rev-parse HEAD)" ]]
program=$1
[[ -x "$program" ]]
root=$(mktemp -d "$RUNNER_TEMP/arcforge-preview.XXXXXX")
output="$RUNNER_TEMP/arcforge-direct-replay"
test -f "$output/package.json"
jq -e --arg sha "$GITHUB_SHA" --arg target "$TARGET" '
  .source_commit == $sha and .target == $target and .variant == "full"
' "$output/package.json"
mkdir "$output/documents"
python3 -B scripts/macos_workspace.py documents "$root/documents"
# The changed-source check needs its own process, settings and scratch
# directory. Keep both generated ZIPs available for byte comparisons.
# So does the check that suspends the Quick Look service.
for mode in changed stall; do
  mkdir "$root/documents/$mode"
  cp "$root/documents/large/Pages.pdf" "$root/documents/large/Pages.zip" "$root/documents/$mode/"
done
xcrun swiftc -warnings-as-errors scripts/probe_macos_embedded_pdf.swift -o "$root/document"
export ARCFORGE_VM_REPLAY=1
export ARCFORGE_REPLAY_APPLICATION="$program"
check_document() (
  set -e
  cd "$root/documents/$1"
  export ARCFORGE_PORTABLE_HOME="$root/settings-$2"
  "$root/document" "$3"
  if [[ "$3" == --large-change ]]; then
    test -s out/08-changed-archive.png
    test -s out/09-reopened-archive.png
    cmp out/Pages.zip ../rtf/Note.zip
    cmp Pages.zip ../large/Pages.zip
  fi
)

failed=0
for mode in pdf relaunch rtf large changed stall; do
  case "$mode" in
    pdf) option=--viewer-setting; settings=pdf ;;
    relaunch) option=--built-in; settings=pdf ;;
    rtf) option=--rtf; settings=rtf ;;
    large) option=--large; settings=large ;;
    changed) option=--large-change; settings=changed ;;
    stall) option=--large-stall; settings=stall ;;
  esac
  set +e
  check_document "$mode" "$settings" "$option"
  result=$?
  set -e
  mkdir "$output/documents/$mode"
  if [[ -d "$root/documents/$mode/out" ]]; then
    find "$root/documents/$mode/out" -type f -name '*.png' -exec cp {} "$output/documents/$mode/" \;
  fi
  jq -n --arg mode "$mode" --arg sha "$GITHUB_SHA" --argjson result "$result" \
    '{mode:$mode,source_commit:$sha,exit_code:$result}' > "$output/documents/$mode/result.json"
  if [[ "$result" != 0 ]]; then
    echo "$mode exited with $result" >&2
    failed=1
  fi
done
exit "$failed"
