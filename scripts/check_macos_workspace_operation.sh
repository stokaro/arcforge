#!/usr/bin/env bash
# Exercise one operation from the verified direct package on a hosted Mac.
# Run each in a fresh process and folder, including after a failed replay.
set -euo pipefail

[[ "$GITHUB_ACTIONS" == true && "$RUNNER_ENVIRONMENT" == github-hosted ]]
[[ "$GITHUB_SHA" == "$(git rev-parse HEAD)" ]]
keyboard=$1
program=$2
mode=$3
profile=$4
[[ -x "$keyboard" && -x "$program" ]]
output="$RUNNER_TEMP/arcforge-direct-replay"
jq -e --arg sha "$GITHUB_SHA" --arg target "$TARGET" '
  .source_commit == $sha and .target == $target and .variant == "full"
' "$output/package.json"

case "$mode" in
  cancel) verify=canceled ;;
  moved|denied) verify=before ;;
  extract) verify=completed ;;
  save) verify=saved ;;
  *) exit 2 ;;
esac
run="$output/workspace-$mode"
case "$profile" in
  assisted) run="$output/workspace-voiceover-$mode" ;;
  light) ;;
  *) exit 2 ;;
esac
mkdir "$run"

# Every recovery directory and source stays outside the evidence upload.
root=$(mktemp -d /private/tmp/ArcForge.XXXXXX)
export REPLAY_SOURCE="$GITHUB_SHA"
export REPLAY_FIXTURES="$root/Archive fixtures"
export TMPDIR="$root/recovery/"
mkdir "$TMPDIR"
python3 -B scripts/macos_workspace.py prepare "$REPLAY_FIXTURES"
if [[ $mode == save ]]; then
  python3 -B scripts/macos_workspace.py prepare-damage "$REPLAY_FIXTURES"
fi

unset ARCFORGE_ASSISTED_WORKSPACE
if [[ $profile == assisted ]]; then
  export ARCFORGE_ASSISTED_WORKSPACE=1
fi
"$keyboard" "$program" "--workspace-$mode" "$run"
jq -e --arg sha "$GITHUB_SHA" --arg mode "$mode" --arg profile "$profile" \
  -f scripts/check_macos_workspace_operation.jq "$run/replay.json"
python3 -B scripts/macos_workspace.py "$verify" "$REPLAY_FIXTURES"
