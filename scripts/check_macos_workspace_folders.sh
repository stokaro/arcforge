#!/usr/bin/env bash
# Only for the disposable direct-package replay. The packaged app owns
# all disk images. The probe never detaches a device from the command line.
set -euo pipefail
[[ "$GITHUB_ACTIONS" == true && "$RUNNER_ENVIRONMENT" == github-hosted ]]
[[ "$GITHUB_SHA" == "$(git rev-parse HEAD)" ]]
program=$1
[[ -x "$program" ]]
output="$RUNNER_TEMP/arcforge-direct-replay"
jq -e --arg sha "$GITHUB_SHA" --arg target "$TARGET" '
  .source_commit == $sha and .target == $target and .variant == "full"
  and .channel == "direct-download" and .app_sandbox == false
' "$output/package.json"
work=$(mktemp -d "$RUNNER_TEMP/arcforge-folders.XXXXXX")
run="$output/workspace-folders"
mkdir "$run"
root=$(mktemp -d /private/tmp/ArcForge.XXXXXX)
export REPLAY_SOURCE="$GITHUB_SHA" REPLAY_FIXTURES="$root/Archive fixtures" TMPDIR="$work/"
python3 -B scripts/macos_workspace.py prepare "$REPLAY_FIXTURES"
python3 -B scripts/macos_workspace.py prepare-folders "$REPLAY_FIXTURES"
xcrun swiftc -warnings-as-errors scripts/check_macos_keyboard_workflow.swift -o "$work/keyboard"
"$work/keyboard" "$program" --workspace-folders "$run"
jq -e --arg sha "$GITHUB_SHA" '
  .source_commit == $sha and .status == "passed" and .failures == [] and .sources_checked
  and .steps[0].detail.read_only and .steps[0].detail.members == 2 and .steps[0].detail.reused
  and .steps[1].detail.canceled and .steps[1].detail.retry_ejected
  and .steps[2].detail.stale_read_refused and .steps[2].detail.new_members == 2
  and .steps[3].detail.omitted == 1 and .steps[3].detail.other_still_readable
  and .steps[3].detail.remaining == 0
  and (["I03", "I04", "I07", "I08", "I09-folder", "I09", "I05"] - .frames == [])
' "$run/replay.json"
python3 -B scripts/macos_workspace.py folders "$REPLAY_FIXTURES"
prepare="$output/workspace-preparing"
mkdir "$prepare"
"$work/keyboard" "$program" --workspace-preparing "$prepare"
jq -e --arg sha "$GITHUB_SHA" '
  .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
  and .fixture == "Postcards.zip" and .frames == ["I02"]
  and (.steps | length == 1 and .[0].ok == true)
  and .steps[0].detail == {"cancel_available":true,"mounted":false,"selected":"Cover.txt","stopped":true}
  and (.steps[0].keys | index("Command-Period") != null)
' "$prepare/replay.json"
test -s "$prepare/I02.png"
hdiutil info > "$work/images"
if grep -q 'arcforge-volumes-' "$work/images"; then
  echo "An archive disk image is still attached" >&2
  exit 1
fi
