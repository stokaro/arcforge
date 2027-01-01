#!/usr/bin/env bash
# Run after verify-package on the disposable macOS desktop. Keep the paid
# binaries on the runner. Only the reports and synthetic frames go to CI.
set -euo pipefail

[[ "$GITHUB_ACTIONS" == true && "$RUNNER_ENVIRONMENT" == github-hosted ]]
[[ "$GITHUB_SHA" == "$(git rev-parse HEAD)" ]]
export PACKAGE_COMMIT="$GITHUB_SHA"
work="$(mktemp -d "$RUNNER_TEMP/arcforge-full.XXXXXX")"
output="$RUNNER_TEMP/arcforge-direct-replay"
mkdir "$output"

# The version starts with a digit; arcforge-library-... is the C library.
archives=(dist/arcforge-[0-9]*-"$TARGET".zip)
test "${#archives[@]}" -eq 1
archive="${archives[0]}"
(cd dist && shasum -c "$(basename "$archive").sha256")
ditto -x -k "$archive" "$work/bundle"
apps=("$work"/bundle/*/ArcForge.app)
test "${#apps[@]}" -eq 1
app="${apps[0]}"
info="$app/Contents/Resources/BUILD-INFO.json"
jq -e --arg sha "$PACKAGE_COMMIT" --arg target "$TARGET" '
  .source_commit == $sha and .source_dirty == false and .target == $target
  and .channel == "direct-download" and .variant == "full"' "$info"
codesign --verify --deep --strict --verbose=2 "$app"
codesign --display --entitlements - --xml "$app" > "$work/entitlements.plist"
if [[ -s "$work/entitlements.plist" ]]; then
  plutil -convert json -o - "$work/entitlements.plist" | jq -e 'has("com.apple.security.app-sandbox") | not'
fi
test ! -e "$app/Contents/_MASReceipt"
test ! -e "$app/Contents/embedded.provisionprofile"
cli="$app/Contents/MacOS/afc"
test -x "$cli"

# Use the actual F2 helper protocol and the other panel's empty directory.
# No MC install or edits to the runner's existing configuration are needed.
mkdir "$work/source" "$work/other"
(
  cd "$work/source"
  expected='Notes from Midnight Commander.'
  printf '%s\n' "$expected" > Notes.txt
  /usr/bin/zip -q Archive.zip Notes.txt
  original="$(shasum -a 256 Archive.zip)"
  packet="$(printf '%s\n|other|\n%s\n|selection|\nArchive.zip' "$PWD" "$work/other")"
  printf '%s\n' "$packet" | XDG_STATE_HOME="$work/state" "$cli" __mc-extract --other-panel
  test "$(find . -mindepth 1 | LC_ALL=C sort)" = "$(printf './Archive.zip\n./Notes.txt')"
  for file in Notes.txt "$work/other/Archive/Notes.txt"; do
    test -f "$file"
    test ! -L "$file"
    printf '%s\n' "$expected" | cmp - "$file"
  done
  test "$(find "$work/other" -mindepth 1 | LC_ALL=C sort)" = "$(printf '%s\n%s' "$work/other/Archive" "$work/other/Archive/Notes.txt")"
  test "$original" = "$(shasum -a 256 Archive.zip)"
)
jq --arg archive "$(shasum -a 256 "$archive" | cut -d ' ' -f1)" '
  {source_commit, variant, channel, target, archive_sha256: $archive,
   app_sandbox: false, store_receipt: false, embedded_profile: false, mc_other_panel_verified: true}' \
  "$info" > "$output/package.json"

# Additional hosted steps reuse the verified executable on this runner.
program="$app/Contents/MacOS/arcforge"
test -x "$program"
if [[ -n ${GITHUB_OUTPUT:-} ]]; then
  printf 'program=%s\n' "$program" >> "$GITHUB_OUTPUT"
fi
export ARCFORGE_TEXTEDIT_REPLAY="$work/replay"
xcrun swiftc scripts/replay_macos_textedit_save.swift -o "$ARCFORGE_TEXTEDIT_REPLAY"
xcrun swift scripts/capture_macos_settings_activity.swift "$app" "$output" full-editor
jq -e --arg sha "$PACKAGE_COMMIT" '
  .package_source_commit == $sha and .typed_path_opened and .portable_recent_without_bookmark
  and .copy_in_app_container == false and .copy_in_private_session and .editor.replacement_observed
  and .editor_update_staged and .archive_unchanged_before_save and .zip_verified_after_save
  and .failures == []' "$output/report.json"

# Reuse the same verified direct bundle for both keyboard passes. Keep
# generated inputs and portable preferences out of the evidence upload.
python3 -B -m unittest discover -s scripts -p 'test_macos_workspace.py'
python3 -B -m unittest discover -s scripts -p 'test_macos_workspace_keychain.py'
python3 -B -m unittest discover -s scripts -p 'test_macos_spotlight_check.py'
xcrun swiftc -warnings-as-errors scripts/check_macos_keyboard_workflow.swift -o "$work/keyboard"
xcrun swiftc -O -warnings-as-errors scripts/check_macos_workspace_pixels.swift -o "$work/preview-pixels"
# Use the same verified bundle in each scene. The probes only run on an
# isolated hosted Mac. Read the system preference from a separate process
# before launching a fresh app and restore it even if a probe fails.
xcrun swiftc -warnings-as-errors scripts/set_hosted_macos_reduce_motion.swift -o "$work/motion"
xcrun swiftc -warnings-as-errors scripts/check_macos_marquee.swift -o "$work/marquee"
xcrun swiftc -warnings-as-errors scripts/check_macos_pane_width_restoration.swift -o "$work/dividers"
original_motion=$("$work/motion" read)
restore_motion() {
  "$work/motion" "$original_motion"
  test "$("$work/motion" read)" = "$original_motion"
}
trap restore_motion EXIT
export PRODUCT_SOURCE="$PACKAGE_COMMIT"
export ARCFORGE_PROBE_ROWS=200

# Crash recovery follows the system temporary directory independently
# of the portable profile. Keep the editor's recoverable copy intact.
isolate_recovery() {
  local scratch
  scratch=$(mktemp -d "$work/recovery.XXXXXX")
  export TMPDIR="$scratch/"
}

check_pointer() (
  set -e
  local run="$output/pointer-reduce-$2"
  isolate_recovery
  mkdir "$run"
  local fixture="$run/marquee-demo.zip"
  python3 -B scripts/generate_ui_fixture.py "$fixture" --long-outline "$ARCFORGE_PROBE_ROWS"
  local original
  original=$(shasum -a 256 "$fixture")
  ARCFORGE_FIXTURE_SHA256="${original%% *}" "$work/marquee" "$program" "$run"
  test "$(shasum -a 256 "$fixture")" = "$original"
  jq -e --arg sha "$PACKAGE_COMMIT" --argjson reduced "$2" '
    def near($point):
      type == "array" and length == 2 and ($point|type == "array" and length == 2)
      and all(.[], $point[]; type == "number")
      and ((.[0]-$point[0]) * (.[0]-$point[0]) + (.[1]-$point[1]) * (.[1]-$point[1]) <= 4);
    .bundle_source_commit == $sha and .harness_commit == $sha
    and .reduce_motion == $reduced and .status == "captured"
    and [.trace[].stage] == ["00-initial",
        "down-01-in-list", "down-02-outside-window", "down-03-released", "down-04-stable",
        "up-01-in-list", "up-02-outside-window", "up-03-released", "up-04-stable"]
    and .trace[5].visible_rows_before_frame[-1] == 199
    and .trace[5].visible_rows_after_frame == .trace[5].visible_rows_before_frame
    and (.trace as $events | all([4,8][]; . as $i | $events[$i] as $stable |
        ($stable.stable_seconds | type == "number" and . >= 2) and ($stable.samples | type == "number" and floor == . and . >= 3)
        and ($stable.count | type == "number" and floor == . and . > 0 and . <= 200)
        and $stable.count > ($events[$i-1].selected_pixels_at_before_row_centers | length)
        and $stable.count == $events[$i-1].selected_count
        and $stable.count > $events[$i-3].selected_count
        and $events[$i-3].selected_count == ($events[$i-3].selected_pixels_at_before_row_centers | length)
        and ($events[$i-1].pointer | near($events[$i-2].pointer))
        and ($stable.pointer | near($events[$i-2].pointer))))
  ' "$run/marquee.json"
)

check_dividers() (
  set -e
  local run="$output/dividers-reduce-$2"
  isolate_recovery
  mkdir -p "$run/settings"
  printf '%s\n' '{"appearance":"light","pane_sizes":{"favorites":230,"inspector":300}}' > "$run/settings/settings.json"
  local fixture="$run/Field notes.zip"
  cp "$output/workspace-$1/Archive fixtures/Field notes.zip" "$fixture"
  "$work/dividers" "$program" "$run" "$fixture"
  cmp "$output/workspace-$1/Archive fixtures/Field notes.zip" "$fixture"
  jq -e --arg sha "$PACKAGE_COMMIT" --argjson reduced "$2" '
    .app_source == $sha and .reduce_motion == $reduced and (.transitions | length) == 20
  ' "$run/sidebar.json"
)

check_workspace() (
  set -e
  local run="$output/workspace-$1"
  local contrast transparency
  contrast=$("$work/motion" read --contrast)
  transparency=$("$work/motion" read --transparency)
  restore_display() {
    local failed=0
    "$work/motion" "$contrast" --contrast || failed=1
    "$work/motion" "$transparency" --transparency || failed=1
    test "$("$work/motion" read --contrast)" = "$contrast" || failed=1
    test "$("$work/motion" read --transparency)" = "$transparency" || failed=1
    return "$failed"
  }
  trap restore_display EXIT
  "$work/motion" false --contrast
  "$work/motion" false --transparency
  isolate_recovery
  mkdir "$run"
  python3 -B scripts/macos_workspace.py prepare "$run/Archive fixtures"
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" "--workspace-$1" "$run"
  restore_display
  trap - EXIT
  jq -e --arg sha "$PACKAGE_COMMIT" --arg appearance "$1" --argjson reduced "$2" '
    .source_commit == $sha and .appearance == $appearance and .untouched
    and .sidebar_reversal.reduce_motion == $reduced and .inspector_reversal.reduce_motion == $reduced
    and .status == "passed" and .failures == []
    and (["C20", "B02", "B04", "B05", "B06", "B07", "B02-return", "M04", "M06-search", "M14", "C10", "C11", "D01-selection", "I25", "B12"] - .frames == [])
    and (.display_options | .requested == false and .increase_contrast == false and .reduce_transparency == false)
    and (.window_points as $size | [.steps[] | select(.ok and (.name | startswith("M14 "))) | .detail] | length == 1
      and (.[0].effective_options | .requested == true and .increase_contrast == true and .reduce_transparency == true)
      and .[0].restored_window_points == $size and ($size == (if $appearance == "light" then [1092,666] else [900,580] end))
      and .[0].keyboard == "archive list" and .[0].mode == "Outline" and .[0].inspector == "image"
      and .[0].increase_contrast == true and .[0].reduce_transparency == true and .[0].restored == true)
    and ([.steps[] | select(.ok and (.name | startswith("I25 "))) | .detail] == [{
      selected: ["Alpine lake.png", "Blue hour.png", "First light.png"],
      inspector: "Overview", system_services: true, dismissed: true
    }])
    and ([.steps[] | select(.ok and (.name | startswith("B12 "))) | .detail] == [{
      archive: "alpine", files: "maps", before_refresh: ["Maps.zip"],
      after_refresh: ["Maps.zip", "New maps.zip"], restored: "toolbar search", inspector: "image"
    }])
    and (.frames | index("B26") != null)
    and ([.steps[] | select(.ok and (.name | startswith("B26 "))) | .detail] | length == 1
      and .[0].keyboard == "archive list" and .[0].mode == "Outline" and .[0].inspector == "image"
      and (.[0].pitch_points | length == 3 and all(.[]; type == "number")
        and (.[0] >= 19 and .[0] <= 21) and (.[1] >= 35 and .[1] <= 37)
        and ((.[2] - .[0]) | if . < 0 then -. else . end) <= 0.5))
  ' "$run/replay.json"
  "$work/preview-pixels" "$run"
  python3 -B scripts/macos_workspace.py before "$run/Archive fixtures"
)

# Keep names of runner accounts and checkout directories out of the
# displayed destination, recent paths and the resulting screen captures.
# The hosted VM discards these synthetic files with the rest of the run.
prepare_private_fixture() {
  local root
  root=$(mktemp -d /private/tmp/ArcForge.XXXXXX)
  export REPLAY_FIXTURES="$root/Archive fixtures"
  python3 -B scripts/macos_workspace.py prepare "$REPLAY_FIXTURES"
}

check_opening() (
  set -e
  local run="$output/workspace-opening"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-opening "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched
    and .steps[0].detail.initial_opt_in == false and .steps[0].detail.retry_opt_in == false
    and .steps[0].detail.selection_retained and .steps[1].detail.selection_retained
    and .steps[2].detail.scanned
    and (["A08", "A09", "A09-return", "A11", "A11-return", "A17"] - .frames == [])
  ' "$run/replay.json"
)

check_files() (
  set -e
  local run="$output/workspace-files"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-files "$run"
  python3 -B scripts/macos_workspace.py before "$REPLAY_FIXTURES"
  cmp "$REPLAY_FIXTURES/Field notes.zip" "$REPLAY_FIXTURES/../Projects/Field notes.zip"
  cmp "$REPLAY_FIXTURES/Delivery.zip" "$REPLAY_FIXTURES/../Projects/Letters.zip"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and all(.steps[]; .ok == true)
    and [.steps[].detail] == [
      {"appeared":"Letters.zip","selection":["Alpine lake.png"],"finder":["Projects"]},
      {"finder":["Field notes.zip"],"selection":[]},
      {"canceled":["Rename Archive…","Move to Trash"],"restored":"Alpine lake.png"},
      {"unpinned":"Projects","intact":["Field notes.zip","Letters.zip"]}
    ]
    and (["B13","B14","B14-info","B14-save","B13-unpinned"] - .frames == [])
  ' "$run/replay.json"
)

check_filter_selection() (
  set -e
  local run="$output/workspace-filter"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-filter "$run"
  python3 -B scripts/macos_workspace.py before "$REPLAY_FIXTURES"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    ["Alpine lake.png", "Blue hour.png", "First light.png"] as $photos
    | ($photos | map("Illustrations/" + .)) as $paths
    | .source_commit == $sha and .status == "passed" and .failures == [] and .untouched
    and (.steps | length == 5 and all(.[]; .ok == true))
    and .steps[0].detail == {"preview":$paths, "selected":["README.txt"]}
    and .steps[1].detail == {"selected":$photos, "before":"readme", "query":"", "focus":"archive list"}
    and .steps[2].detail == {"entries":[
        "Decide · Illustrations/Alpine lake.png  (entry 1)",
        "Decide · Illustrations/Blue hour.png  (entry 2)",
        "Create · Illustrations/First light.png  (entry 3)"], "selected":$photos}
    and .steps[3].detail == {"restored":$paths}
    and .steps[4].detail == {"saved":"PNG illustrations", "resumed":"-1",
        "corrected":[$paths[0]], "restored":$paths}
    and (["B18", "J14-selected", "J14-plan", "J14-path", "J14-staged", "J14-undo",
          "J24", "J24-restored", "J24-corrected", "J24-reset"] - .frames == [])
  ' "$run/replay.json"
)

check_metadata() (
  set -e
  local run="$output/workspace-metadata"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-metadata "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Catalog.zip" and (.steps | length == 6 and all(.ok == true))
    and .steps[0].detail == {"default_keep":true, "warned":true, "restored":true}
    and .steps[1].detail == {"pairs":2, "canceled":true}
    and .steps[2].detail == {"times":3, "permissions":3, "canceled":true}
    and .steps[3].detail == {"files":3, "forks":2, "marked":4, "destination_verified":true, "copied_report":true}
    and .steps[4].detail == {"choice":"Keep as ._ Files", "files":5, "orphan":true}
    and .steps[5].detail == {"choice":"Leave Out", "files":3, "orphan":true}
    and .frames == ["D17","D17-warning","D17-compact","D18","D16","E13","E13-activity"]
  ' "$run/replay.json"
)

check_protection() (
  set -e
  local run="$output/workspace-protection"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-protection "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Transfer.zip" and (.steps | length == 3 and all(.ok == true))
    and .steps[0].detail == {"files":["Ask","Replace","Replace if newer","Keep both","Skip"],
                             "folders":["Merge","Ask","Keep both","Skip"],"canceled":"Ask","chosen":"Replace"}
    and .steps[1].detail == {"kept":"Transfer 2.zip","skipped":"Alias.zip","same_file":true,"replace_blocked":true}
    and .steps[2].detail == {"policy":"Ask"}
    and .frames == ["D23","D21-paths","D21","D21-ready"]
  ' "$run/replay.json"
)

check_extraction_presets() (
  set -e
  local run="$output/workspace-presets"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-presets "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Field notes.zip" and (.steps | length == 6 and all(.ok == true))
    and .steps[0].detail == {"default":"Review Copies (Default)","bypassed":true}
    and .steps[1].detail == {"whole":true,"members":89}
    and .steps[2].detail == {"selected":3,"policy":"Keep both","reveal":true}
    and .steps[3].detail == {"selected":3,"folder":"Pictures"}
    and .steps[4].detail == {"settings":true}
    and .steps[5].detail == {"offline":true,"redirected":false}
    and .frames == ["D25","D26","D26-review","D12","D12-review","D12-named","D12-offline"]
  ' "$run/replay.json"
)

check_empty_folder() (
  set -e
  local run="$output/workspace-empty"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-empty "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Packages.zip" and (.steps | length == 1) and .steps[0].ok == true
    and .steps[0].detail == {"stopped":true,"blocked":true,"created":"Exports"}
    and .frames == ["D13-expanded","D13","D13-review","D13-result"]
  ' "$run/replay.json"
)

check_flat() (
  set -e
  local run="$output/workspace-flat"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-flat "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Prints.zip" and (.steps | length == 1) and .steps[0].ok == true
    and .steps[0].detail == {"north":"View.png", "south":"View (1).png", "other":"What\u0027s new?.txt", "verified":true,
                            "invalid_blocked":true, "restored":true, "limits":"matched"}
    and .frames == ["D05","D04","D24","D28","D27","D10"]
  ' "$run/replay.json"
)

check_split_zip() (
  set -e
  local run="$output/workspace-split"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-split "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and (.steps | length == 2 and all(.ok == true))
    and .steps[0].detail == {"draft":"Alpine prints.zip", "selected":true, "untouched":true, "parts_and_save":true}
    and .steps[1].detail == {"opening":"Alpine prints (3).zip", "companion":"Alpine prints (3).z01",
                             "selected":[], "originals":true, "information":true, "clean_history":true, "text_history":true}
    and .frames == ["F07", "F11", "F11-canceled", "F11-rechecked", "F23", "F23-history", "F23-information"]
  ' "$run/replay.json"
)

check_navigation() (
  set -e
  local run="$output/workspace-navigation"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-navigation "$run"
  python3 -B scripts/macos_workspace.py before "$REPLAY_FIXTURES"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched and all(.steps[]; .ok == true)
    and (.steps | length == 4)
    and .steps[0].detail == {"back":"Illustrations","forward":"Blue hour.png","enclosing":"Field notes.zip"}
    and (.steps[1].detail | .lead == "72.txt" and .next == "71.txt"
        and (.before_y | type == "number") and (.after_y | type == "number")
        and .before_y > 0 and (.before_y - .after_y | fabs) <= 1)
    and (.window_points as $desktop | .steps[2].detail |
        .lead == "71.txt" and .next == "70.txt" and .clicked == "50.txt" and .last == "79.txt"
        and (.before_y | type == "number") and (.after_y | type == "number")
        and .before_y > 0 and (.before_y - .after_y | fabs) <= 1
        and .restored == $desktop
        and ([$desktop, .full] | all(.[]; type == "array" and length == 2 and all(.[]; type == "number" and . > 0)))
        and .full[0] > $desktop[0] and .full[1] > $desktop[1])
    and .steps[3].detail == {
      "ascending":["First light.png","Alpine lake.png","Blue hour.png"],
      "descending":["Blue hour.png","Alpine lake.png","First light.png"],
      "original":["Alpine lake.png","Blue hour.png","First light.png"], "lead":"Blue hour.png"}
    and (["B24-back", "B24-forward", "B24-survey", "B24-restored",
          "M12", "M12-restored", "M12-click", "B19-menu", "B19-ascending", "B19-descending"] - .frames == [])
  ' "$run/replay.json"
)

check_context() (
  set -e
  local run="$output/workspace-context"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-context "$run"
  python3 -B scripts/macos_workspace.py before "$REPLAY_FIXTURES"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched and all(.steps[]; .ok == true)
    and [.steps[].detail] == [
      {"checked":["as Outline"], "selection":["Alpine lake.png"]},
      {"commands":["Open as Archive","Preview","Extract Selected…"], "selection":["Alpine lake.png"]},
      {"entries":["Decide · Illustrations/Alpine lake.png  (entry 1)",
                  "Decide · Illustrations/Blue hour.png  (entry 2)",
                  "Create · Illustrations/First light.png  (entry 3)"],
       "selection":["Alpine lake.png","Blue hour.png","First light.png"]},
      {"focus":"archive list", "selection":[]},
      {"scope":"Extract Archive", "focus":"archive list", "selection":[]},
      {"selection":["Illustrations","Blue hour.png"], "bytes":8707, "packed":1850,
       "entries":["Decide · Illustrations/Alpine lake.png  (entry 1)",
                  "Decide · Illustrations/Blue hour.png  (entry 2)",
                  "Create · Illustrations/First light.png  (entry 3)"]},
      {"default_listed":true, "picker_canceled":true, "selection":["Blue hour.png"]},
      {"cancel_default":true, "password_after_consent":true, "source_unchanged":true}
    ]
    and (["B03", "B16", "B17-other", "B17", "B17-plan", "B17-path", "B21", "B01", "B01-plan"] - .frames == [])
    and (["C20-folder", "C20-overlap", "C20-plan", "C20-path", "C17-row", "C17", "C18"] - .frames == [])
  ' "$run/replay.json"
)

check_search() (
  set -e
  local run="$output/workspace-search"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-search "$run"
  python3 -B scripts/macos_workspace.py before "$REPLAY_FIXTURES"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    ["Illustrations", "Alpine lake.png", "Blue hour.png", "First light.png"] as $rows
    | .source_commit == $sha and .status == "passed" and .failures == [] and .untouched and all(.steps[]; .ok == true)
    and [.steps[].detail] == [
      {"focus":"Illustrations", "selected":[]},
      {"rows":$rows, "query":".png", "selected":[]},
      {"extract_all":true, "extract_selected":false, "restored":"archive list"},
      {"rows":$rows, "query":".png", "selected":["Alpine lake.png"],
       "reviewed":"Decide · Illustrations/Alpine lake.png  (entry 1)"}
    ]
    and (["B09", "B10", "B11", "B25", "B25-plan", "B25-path"] - .frames == [])
  ' "$run/replay.json"
)

enable_keyboard_navigation() {
  keyboard_mode=$(defaults read -g AppleKeyboardUIMode 2>/dev/null || true)
  restore_keyboard() {
    if [[ -n "$keyboard_mode" ]]; then
      defaults write -g AppleKeyboardUIMode -int "$keyboard_mode"
    else
      defaults delete -g AppleKeyboardUIMode
    fi
    test "$(defaults read -g AppleKeyboardUIMode 2>/dev/null || true)" = "$keyboard_mode"
  }
  trap restore_keyboard EXIT
  defaults write -g AppleKeyboardUIMode -int 2
}

check_checksum() (
  set -e
  local run="$output/workspace-checksum" keyboard_mode
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  enable_keyboard_navigation
  REPLAY_PREVIEW_PIXELS="$work/preview-pixels" REPLAY_SOURCE="$PACKAGE_COMMIT" \
    "$work/keyboard" "$program" --workspace-checksum "$run"
  restore_keyboard
  trap - EXIT
  python3 -B scripts/macos_workspace.py before "$REPLAY_FIXTURES"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Field notes.zip" and all(.steps[]; .ok == true)
    and .image_samples >= 1 and .image_seconds > 0
    and [.steps[].detail] == [
      {"member":"Alpine lake.png","dimensions":"960 × 640","recorded_crc":"692b4356"},
      {"verified_digits":64},
      {"path":"Illustrations/Alpine lake.png","reviews_canceled":2,
       "original_bytes":"49 6C 6C 75 73 74 72 61 74 69 6F 6E 73 2F 41 6C 70 69 6E 65 20 6C 61 6B 65 2E 70 6E 67"},
      {"member":"Alpine lake.png","opened_with_return":true,"tab_advanced":true}
    ]
    and .frames == ["C01-recorded", "C01-menu", "C01", "C02-result", "C03", "C19", "C19-review", "C29", "C29-preview"]
  ' "$run/replay.json"
  "$work/preview-pixels" "$run" --checksum
)

check_reading() (
  set -e
  local run="$output/workspace-reading"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-reading "$run"
  python3 -B scripts/macos_workspace.py before "$REPLAY_FIXTURES"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Survey.zip" and all(.steps[]; .ok == true)
    and (.steps[5].detail.missing_rows as $missing |
      ($missing | type == "number" and floor == . and . > 250 and . < 402)
    and [.steps[].detail] == [
      {"member":"Notes.txt", "last_offset":"00015f28", "verified_copies":2},
      {"bytes":89904, "selected":"Other.txt"},
      {"member":"Profile.dat", "hex_verified":true},
      {"member":"Overview.pdf","incomplete":"Partial.pdf","hex_verified":2},
      {"member":"README.md","source_visible":true,"hex_verified":true},
      {"member":"Lake.png","note":"The file ends too early: \($missing) rows are missing.",
       "missing_rows":$missing,"hex_verified":true}
    ])
    and .frames == ["C04", "C04-end", "C04-window", "C05", "C05-window",
                    "C27", "C27-hex", "C06", "C06-hex", "C06-error", "C06-error-hex",
                    "C07", "C07-source", "C07-hex", "C15", "C15-hex"]
  ' "$run/replay.json"
  "$work/preview-pixels" "$run" --reading
)

check_budgets() (
  set -e
  local run="$output/workspace-budgets"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-budgets "$run"
  python3 -B scripts/macos_workspace.py before "$REPLAY_FIXTURES"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Surveys.zip" and all(.steps[]; .ok == true)
    and [.steps[].detail] == [
      {"member":"Index.csv","bytes":188743680},
      {"member":"Index.csv","offset":4096,"page_bytes":4096,"verified_copies":2},
      {"member":"Stations.csv","bytes":44040192},
      {"member":"Stations.csv","stopped":true,"retried":true,"focus_after_stop":"Inspector"},
      {"member":"Survey.log","stopped":true,"released":true,"verified_bytes":150994944}
    ]
    and .frames == ["C12", "C13", "C13-second", "C13-text", "C08", "C09", "C09-stopped", "C09-loaded",
                    "C14-offer", "C14", "C14-stopped", "C14-loaded"]
  ' "$run/replay.json"
)

check_records() (
  set -e
  local run="$output/workspace-records"
  isolate_recovery
  mkdir -p "$run/Archive fixtures"
  python3 -B scripts/macos_workspace.py prepare-records "$run/Archive fixtures"
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-records "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched
    and [.steps[].detail] == [
      {"hidden":".Private.txt, Hidden, Index 0", "selection_cleared":true},
      {"records":["Notes.txt, Index 15","Notes.txt, Index 41"], "selected":41, "crc32":"cb106bbb"},
      {"appearances":["Dark","System","Light"], "draft":"Draft.txt", "undo_restored":true}
    ]
    and (["N05", "N05-hidden", "N06", "N04-dark", "N04-system", "N04-light"] - .frames == [])
  ' "$run/replay.json"
)

check_documents() (
  set -e
  local run="$output/workspace-documents"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-documents "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == []
    and .steps[1].detail.documents == 2 and .steps[1].detail.test_enabled
    and .steps[1].detail.selected_with_down
    and .verified_owners and .steps[-1].detail.remaining_recents == 1
    and .steps[-1].detail.unchanged
    and (["A01", "M13", "N02", "N03", "A20", "A14"] - .frames == [])
  ' "$run/replay.json"
)

check_transfer() (
  set -e
  local run="$output/workspace-transfer"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  python3 -B scripts/macos_workspace.py prepare-move "$REPLAY_FIXTURES"
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-transfer "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == []
    and .steps[0].detail.staged == "Documents/Instructions.txt"
    and .steps[0].detail.source_kept and .steps[0].detail.unchanged
    and .steps[1].detail.committed == 90 and .steps[1].detail.undo_restored
    and .steps[1].detail.source_unchanged and .steps[2].detail.verified_destination
    and .steps[2].detail.remaining == ["Field notes.zip"]
    and (.frames | type == "array")
    and (["G24", "G24-source", "G24-staged", "G24-undo", "G24-saved"] - .frames == [])
  ' "$run/replay.json"
  python3 -B scripts/macos_workspace.py moved "$REPLAY_FIXTURES"
)

check_nested() (
  set -e
  local run="$output/workspace-nested"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-nested "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == []
    and .steps[0].detail.staged == "Revised.txt" and .steps[0].detail.canceled
    and .steps[0].detail.parent_unchanged and .steps[1].detail.parent_unchanged
    and .steps[1].detail.child_entries == 89 and .steps[1].detail.selected == "Field notes.zip"
    and .steps[2].detail.undo_kept_copy and .steps[2].detail.copy_unchanged
    and .steps[2].detail.published == ["Field notes.zip"]
    and (.frames | type == "array")
    and (["G12-cancel", "G12", "G13", "G13-undo", "G13-saved"] - .frames == [])
  ' "$run/replay.json"
  python3 -B scripts/macos_workspace.py nested "$REPLAY_FIXTURES"
)

check_recovery() (
  set -e
  local run="$output/workspace-recovery"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-recovery "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .steps[0].detail == {"deferred":true, "entries":89}
    and .steps[1].detail == {"recovered":"Revised (recovered 2).zip", "entries":89}
    and .steps[2].detail == {"discarded":true, "preserved":true}
    and (.frames | index("G28") != null)
  ' "$run/replay.json"
  python3 -B scripts/macos_workspace.py recovered "$REPLAY_FIXTURES"
)

check_repair() (
  set -e
  local run="$output/workspace-repair"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  python3 -B scripts/macos_workspace.py prepare-repair "$REPLAY_FIXTURES"
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-repair "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched
    and .steps[0].detail.copy == "Survey repaired.rar" and .steps[0].detail.canceled_first
    and .steps[1].detail.insufficient and .steps[1].detail.written == 0
    and .steps[2].detail.missing == "Range.part2.rar" and .steps[2].detail.canceled_first
    and .steps[2].detail.changed_set_canceled and .steps[2].detail.opened == "data.bin"
    and (["H03", "H03-result", "H04-insufficient", "H04-changed", "H04", "H04-result", "H04-open"] - .frames == [])
  ' "$run/replay.json"
  python3 -B scripts/macos_workspace.py repaired "$REPLAY_FIXTURES"
  cd "$REPLAY_FIXTURES/Survey"
  "$cli" repair "Survey repaired.rar" --output "$work/checked.rar" --json |
    jq -e '.data.report | .data_repaired == false and .end_record_rebuilt == false
      and .recovery_record_rebuilt == false and .post_commit_warnings == []'
  cmp "Survey repaired.rar" "$work/checked.rar"
  "$cli" test "Survey repaired.rar"
  "$cli" volumes check Range.part1.rar --json |
    jq -e '.data.check | (.volumes | length) == 4 and all(.volumes[]; .condition == "intact")
      and (.recovery_volumes | length) == 2 and all(.recovery_volumes[]; .usable)'
  "$cli" test Range.part1.rar
)

check_tools() (
  set -e
  local run="$output/workspace-tools"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  python3 -B scripts/macos_workspace.py prepare-tools "$REPLAY_FIXTURES"
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-tools "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .steps[0].detail == {"format":"7z", "canceled_first":true, "rechecked":true}
    and .steps[1].detail == {"removed":"._Notes.txt", "retained":7, "undo_redo":true}
    and (["H05", "H05-partial", "H05-approved", "H06", "H06-saved"] - .frames == [])
  ' "$run/replay.json"
  python3 -B scripts/macos_workspace.py tools "$REPLAY_FIXTURES"
)

check_installers() (
  set -e
  local run="$output/workspace-installers" root
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  root=$(mktemp -d "$work/installers.XXXXXX")
  mkdir "$root/Original" "$root/Moved"
  ditto "$app" "$root/Original/ArcForge.app"
  codesign --verify --deep --strict "$root/Original/ArcForge.app"
  python3 -B scripts/macos_workspace.py prepare-installers "$root"
  local version
  version=$("$cli" --version)
  REPLAY_SOURCE="$PACKAGE_COMMIT" REPLAY_INSTALL_VERSION="$version" REPLAY_INSTALL_CHECK="$PWD/scripts/macos_workspace.py" \
    "$work/keyboard" "$root/Original/ArcForge.app/Contents/MacOS/arcforge" --workspace-installers "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and [.steps[].detail] == [
      {"canceled":true, "scope":"Only for Me", "path_warning":true},
      {"moved":true, "cancel_kept_stale_link":true, "repaired":true},
      {"cancel_kept_link":true, "managed_removed":true, "legacy_removed":true, "manual_untouched":true},
      {"canceled":true, "bundle_matches":true},
      {"cancel_kept_importer":true, "removed":true, "shell_profiles_intact":true, "sibling_intact":true}
    ]
    and (["N01", "K06", "K07", "K08", "K09", "K10", "N01-removed"] - .frames == [])
  ' "$run/replay.json"
  python3 -B scripts/macos_workspace.py installers "$root" --state removed
  codesign --verify --deep --strict "$root/Moved/ArcForge.app"
  python3 -B scripts/macos_workspace.py before "$REPLAY_FIXTURES"
)

check_help() (
  set -e
  local run="$output/workspace-help"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-help "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and all(.steps[]; .ok == true)
    and [.steps[].detail] == [
      {"commands":["ArcForge Help", "Release Notes", "License and Notices", "Report an Issue…", "Copy Diagnostics", "Desktop Setup…", "Show Settings File in Finder"]},
      {"build":$sha, "renderer":"Metal", "copied":true, "selected":"Alpine lake.png"},
      {"copied":true, "checks":["ZIP Open With", "Finder Services", "Quick Look", "Completion notifications"], "selected":"Alpine lake.png"},
      {"bundle_version_matches":true, "edition":"Direct download · Ultimate", "selected":"Alpine lake.png"},
      {"found":"Extract Selected", "shortcut":"Shift-Command-R", "destination_canceled":true,
       "queries_unchanged":true, "selected":"Alpine lake.png"}
    ]
    and (["K01", "K02", "K03", "K04", "B15-archive", "K05", "K05-selected"] - .frames == [])
  ' "$run/replay.json"
  python3 -B scripts/macos_workspace.py before "$REPLAY_FIXTURES"
)

check_columns() (
  set -e
  local run="$output/workspace-columns" keyboard_mode
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  enable_keyboard_navigation
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-columns "$run"
  restore_keyboard
  trap - EXIT
  jq -e --arg sha "$PACKAGE_COMMIT" '
    [.steps[].detail] as $changes |
    .source_commit == $sha and .status == "passed" and .failures == []
    and ($changes | length == 4)
    and all(.steps[]; .ok and .detail.selected == "Alpine lake.png")
    and ([$changes[0].before, $changes[0].after] | all(type == "number" and . > 0))
    and ($changes[0].before - $changes[0].after | . >= 21 and . <= 23)
    and $changes[0].columns == ["Name","Size","Modified","Kind","Ratio"]
    and $changes[1].columns == ["Name","Modified","Kind","Ratio"]
    and $changes[2].columns == ["Name","Modified","Size","Kind","Ratio"]
    and $changes[1].manual_width == $changes[0].after
    and $changes[2].manual_width == $changes[0].after and $changes[2].unchanged
    and $changes[3].name_fixed == true and $changes[3].columns == $changes[2].columns
    and ($changes[3].auto_width | type == "number")
    and ($changes[3].auto_width - $changes[0].before | . >= -1 and . <= 1)
    and (["J03-drag","J03-settings","J03-restored","B08"] - .frames == [])
  ' "$run/replay.json"
  python3 -B scripts/macos_workspace.py before "$REPLAY_FIXTURES"
)

check_settings() (
  set -e
  local run="$output/workspace-settings"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-settings "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and [.steps[].detail] == [
      {"windows":1, "reactivated":true, "selected":"Alpine lake.png"},
      {"page":"Advanced", "concurrency":"Automatic", "retention":"The last 1,000 operations"},
      {"query":"quarantine", "preview":"Extracting", "restored":"Advanced"},
      {"focused":"row.20", "toggled":false, "owner_selection":"Alpine lake.png"},
      {"return_kept_light":true, "confirmed":true, "appearance":"System", "owner_selection":"Alpine lake.png"},
      {"selected":["settings.json"], "settings_intact":true, "history_intact":true, "reset_enabled":false}
    ]
    and (["J01", "J12", "J13", "J13-focus", "J18", "J21", "J21-finder"] - .frames == [])
  ' "$run/replay.json"
  printf '%s' '{"appearance":' | cmp - "$run/settings/settings.json"
  printf '%s\n' 'history sentinel' | cmp - "$run/settings/activity.jsonl"
  python3 -B scripts/macos_workspace.py before "$REPLAY_FIXTURES"
)

check_names() (
  set -e
  local run="$output/workspace-names"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  python3 -B scripts/macos_workspace.py prepare-names "$REPLAY_FIXTURES"
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-names "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .steps[0].detail == {"entry":7, "selected":"South.txt", "canceled_first":true}
    and .steps[1].detail == {"selected":"Tromsø.txt", "canceled_reset":true, "dirty":false}
    and .steps[2].detail == {"copy":"Routes.zip", "undo_redo":true}
    and (["H24", "H24-local", "H07", "H08-comment", "H08", "H08-review", "H08-saved"] - .frames == [])
  ' "$run/replay.json"
  python3 -B scripts/macos_workspace.py names "$REPLAY_FIXTURES"
)

check_listing() (
  set -e
  local run="$output/workspace-listing"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  python3 -B scripts/macos_workspace.py prepare-listing "$REPLAY_FIXTURES"
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-listing "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .steps[0].detail.collapsed == true and .steps[0].detail.staged == "Plums"
    and .steps[0].detail.after_escape == "document"
    and .steps[0].detail.after_left == "Selection" and .steps[0].detail.after_up == "Current View"
    and [.steps[1:][].detail.file] == [
      "Field list selection listing.csv", "Field list current view listing.txt",
      "Field list full archive listing.csv"
    ]
    and [.steps[1:][].detail.explanation] == [
      "2 records. Includes selected folder contents once.", "2 records in display order.",
      "4 records in archive order."
    ]
    and (["H14", "H14-selection", "H14-view", "H14-all"] - .frames == [])
  ' "$run/replay.json"
  python3 -B scripts/macos_workspace.py listing "$REPLAY_FIXTURES"
)

check_mail() (
  set -e
  local run="$output/workspace-mail"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  python3 -B scripts/macos_workspace.py prepare-mail "$REPLAY_FIXTURES"
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-mail "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == []
    and .steps[0].detail.selected == "Inbox" and .steps[0].detail.folder == "Mail"
    and .steps[1].detail.messages == 10 and .steps[1].detail.untouched
    and .steps[1].detail.missing == "Inbox/0003 Page 2.eml: image2.png:"
    and (["H15", "H27", "H27-activity"] - .frames == [])
  ' "$run/replay.json"
  python3 -B scripts/macos_workspace.py mail "$REPLAY_FIXTURES"
)

check_updates() (
  set -e
  local run="$output/workspace-updates"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-updates "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Proofs.zip" and (.steps | length == 4 and all(.ok == true))
    and .steps[0].detail == {"command":"Update Files…","new":"add","prefix":"","replaced":1,"canceled":true}
    and .steps[1].detail == {"command":"Update Folder…","new":"add","prefix":"Prints/","replaced":1,"canceled":true}
    and .steps[2].detail == {"command":"Freshen Files…","new":"skip","prefix":"","replaced":1,"canceled":true}
    and .steps[3].detail == {"command":"Freshen Folder…","new":"skip","prefix":"Prints/","replaced":1,"canceled":true}
    and .frames == ["H20","H20-update","H20-update-folder","H20-freshen","H20-freshen-folder"]
  ' "$run/replay.json"
)

check_forks() (
  set -e
  local run="$output/workspace-forks"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  cp tests/fixtures/mac-files/macbinary3.bin "$REPLAY_FIXTURES/"
  cp tests/fixtures/mac-files/manifest.txt "$REPLAY_FIXTURES/mac-manifest.txt"
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-forks "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "macbinary3.bin" and (.steps | length == 3 and all(.ok == true))
    and .steps[0].detail == {"member":"Resume 1.txt","companion":"._Resume 1.txt","resource_bytes":347,"same_document":true}
    and .steps[1].detail == {"choice":"Apply to Files","data_verified":true,"metadata_verified":true}
    and .steps[2].detail == {"choice":"Keep as ._ Files","data_verified":true,"metadata_verified":true}
    and .frames == ["H23-item","H23","H23-apply","H23-keep"]
  ' "$run/replay.json"
)

check_trash() (
  set -e
  local run="$output/workspace-trash"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-trash "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Field notes.zip" and (.steps | length == 3 and all(.ok == true))
    and .steps[0].detail == {"archive":"Field notes.zip","removed_from_recent":true,
                            "removed_from_files":true,"closed":true,"same_bytes":true}
    and .steps[1].detail == {"command":"Put Back","same_path":true,"same_bytes":true}
    and .steps[2].detail == {"recent":"Field notes.zip","member":"README.txt"}
    and .frames == ["H18-menu","H18-closed","H18","H18-restored"]
  ' "$run/replay.json"
)

check_relocation() (
  set -e
  local run="$output/workspace-relocation"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  local mount="${REPLAY_FIXTURES%/*}/Travel SSD"
  local image="$work/relocation.sparseimage"
  hdiutil create -quiet -size 96m -type SPARSE -volname ArcForge-Test -fs APFS -nospotlight "$image"
  hdiutil attach -quiet -nobrowse -owners on -mountpoint "$mount" "$image"
  trap 'diskutil eject "$mount"' EXIT
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-relocation "$run"
  diskutil eject "$mount"
  trap - EXIT
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Field notes.zip" and (.steps | length == 3 and all(.ok == true))
    and .steps[0].detail == {"canceled":true,"renamed":"Travel notes.zip","recent":true,"bytes":true}
    and .steps[1].detail == {"volumes":2,"destination":"Projects","review_untouched":true}
    and .steps[2].detail == {"same_bytes":true,"original":["Travel notes.zip"],"verified":true,"recent":"Projects"}
    and .frames == ["H17","H17-renamed","H16","H26","H26-finder"]
  ' "$run/replay.json"
)

check_preferences() (
  set -e
  local run="$output/workspace-preferences"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-preferences "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Field notes.zip" and (.steps | length == 16 and all(.ok == true))
    and ([.steps[:7][].detail.page] == ["Extracting","Creating and Saving","Opening Files",
        "Formats","Places","Filters","Presets"])
    and (.steps[0].detail.controls | contains(["row.20","row.21","row.22"]))
    and (.steps[1].detail.controls | contains(["row.30","row.84"]))
    and (.steps[2].detail.controls | contains(["row.40","row.43","row.44"]))
    and (.steps[3].detail.controls | contains(["row.50","row.50.search","row.50.detail"]))
    and (.steps[4].detail.controls | contains(["row.60","row.61"]))
    and (.steps[5].detail.controls | contains(["row.90","row.91"]))
    and (.steps[6].detail.controls | contains(["row.100","row.100.filter","row.101"]))
    and .steps[7].detail == {"pattern":"Release-{name}","example":"Release-Photos.7z","canceled":true,"saved":true}
    and .steps[8].detail == {"creation":"Weekly","extraction":"Review copies","placement":"new_folder",
                             "canceled":true,"saved":true}
    and .steps[9].detail == {"selected":"ZIP","sorted":true,"search":"zip","narrowed":true}
    and .steps[10].detail == {"picker_on_settings":true,"moved":true,"renamed":true,
                              "offline_kept":true,"folder_intact":true}
    and .steps[11].detail == {"different_id":true,"same_rules":true,"clipboard_verified":true}
    and .steps[12].detail == {"canceled":true,"invalid_preserved":true,"defaults_kept":true,
                              "selected":"Weekly 2","imported":["Weekly 2","Print handoff"]}
    and .steps[13].detail == {"approved_after_save":true,"canceled":true,"revoked_after_edit":true,
                              "time_limit_seconds":60,"program_ran":false}
    and .steps[14].detail == {"encoding":"CP850","canceled":true,"selection_kept":true}
    and .steps[15].detail == {"next_sheet":"expanded","default":"Review copies","limit":"standard","cancel":true}
    and .frames == ["J04","J05","J06","J07","J08","J09","J10","J15","J19","J10-default",
                    "J07-zip","J08-offline","J09-copy","J16-refused","J16-review","J16",
                    "J20","J20-edited","J06-draft","J06-review","J04-expanded"]
  ' "$run/replay.json"
)

check_policies() (
  set -e
  local run="$output/workspace-policies"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-policies "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Private.zip" and (.steps | length == 6 and all(.ok == true))
    and .steps[0].detail == {"initial":"No Limits","retained":"Standard"}
    and .steps[1].detail == {"choices":["Apply to Files","Keep as ._ Files","Leave Out","Ask"],
                             "initial":"Apply to Files","retained":"Ask"}
    and .steps[2].detail == {"actions":["Change Password…","Remove Password…"],"unchanged":true}
    and .steps[3].detail == {"return_canceled":true,"staged":true,"undone":true}
    and .steps[4].detail == {"secure_fields":2,"mismatch_blocked":true,"matched":true,"undone":true}
    and .steps[5].detail == {"direct":true,"return_canceled":true,"escape_canceled":true,"unchanged":true}
    and .frames == ["H09","H10","H11","H13","H13-staged","H12-mismatch","H12","H13-direct","H12-direct"]
  ' "$run/replay.json"
)

check_collection() (
  set -e
  local run="$output/workspace-collection"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-collection "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Field notes.zip" and (.steps | length == 5 and all(.ok == true))
    and .steps[0].detail == {"selection":["README.txt"],"same_window":true}
    and .steps[1].detail == {"unrecognized":"Sample.dat","selection":["README.txt"]}
    and .steps[2].detail == {"name":"Field  \"plan\".zip","member":"Field notes.zip","cancel_preserved_selection":true}
    and .steps[3].detail == {"ignored":"Before.txt","copied":["Guide.txt","Itinerary.txt","Sketch.txt"]}
    and .steps[4].detail == {"retained":["Guide.txt","Itinerary.txt"],"restarted_empty":true,"sources_unchanged":4}
    and .frames == ["A05-return","A15","A18","A18-opened","A04","A04-create","A04-return"]
  ' "$run/replay.json"
)

check_movement() (
  set -e
  local run="$output/workspace-movement"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-movement "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Movement.zip" and (.steps | length == 3 and all(.ok == true))
    and .steps[0].detail == {"moved":"Notes.txt","folder":"Illustrations","undone":1}
    and .steps[1].detail == {"option_copy":true,"cut_paste":true,"undone":2}
    and .steps[2].detail == {"selected":["Alpine lake.png","Blue hour.png"],"occupied":"Photos/Alpine lake.png","parent_unchanged":true}
    and .steps[2].keys == ["Click Alpine lake.png","Shift-Down","Drag Blue hour.png to Photos","Return (OK)"]
    and .frames == ["G23","G23-moved","G23-copy","H19","H19-return"]
  ' "$run/replay.json"
)

check_inside() (
  set -e
  local run="$output/workspace-inside"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-inside "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Delivery.zip" and (.steps | length == 2 and all(.ok == true))
    and .steps[0].detail == {"entry":"Field notes.zip","read_only":true,"opt_in":false,"commands":12}
    and .steps[1].detail == {"back":"Field notes.zip","forward":"README.txt","link":"Back to Delivery.zip","parent_unchanged":true}
    and .frames == ["G22","G22-back"]
  ' "$run/replay.json"
)

check_additions() (
  set -e
  local run="$output/workspace-additions"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-additions "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Field notes.zip" and (.steps | length == 2 and all(.ok == true))
    and .steps[0].detail == {"inputs":["Print guide.txt","Trail log.txt"],"selection":"README.txt","canceled":true}
    and .steps[1].detail == {"added":["Print guide.txt","Trail log.txt"],"undone":1,"original":true}
    and .frames == ["G01","G01-staged"]
  ' "$run/replay.json"
)

check_comment() (
  set -e
  local run="$output/workspace-comment"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-comment "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .backup_unchanged == true
    and .fixture == "Field notes.zip" and (.steps | length == 4 and all(.ok == true))
    and .steps[0].detail == {"draft":"Alpine field notes, September 2026.","text_undo":true}
    and .steps[1].detail == {"staged":"Alpine field notes, September 2026.","cancel":true,"undone":1}
    and .steps[2].detail == {"bytes":[2,65535,65536],"limit":65535,"save_enabled":[true,true,false],"canceled":true}
    and .steps[3].detail == {"comment":"Café – sunrise","bytes":17,"members":89}
    and .frames == ["G17","G17-staged","G17-at-limit","G17-limit","G17-draft"]
  ' "$run/replay.json"
)

check_members() (
  set -e
  local run="$output/workspace-members"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-members "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Field notes.zip" and (.steps | length == 3 and all(.ok == true))
    and .steps[0].detail == {"copies":["Alpine lake copy.png","Alpine lake copy 2.png"],"undone":2,"original":true}
    and .steps[1].detail == {"escape":"untitled folder","collision":"Alpine lake.png","named":"Prints","undone":2}
    and .steps[2].detail == {"deleted":"Blue hour.png","next":"First light.png","restored":"Blue hour.png","preview":true}
    and .frames == ["G18","G18-second","G20","G20-collision","G20-named","G19-before","G19","G19-restored"]
  ' "$run/replay.json"
  "$work/preview-pixels" "$run" --members
)

check_close() (
  set -e
  local run="$output/workspace-close"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-close "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Field notes.zip" and (.steps | length == 5 and all(.ok == true))
    and .steps[0].detail == {"red_button":true,"command_w":true,"selected":"Braies.png","undo":true,"unchanged":true}
    and .steps[1].detail == {"notice":"The changes were not saved. ArcForge kept the window open.",
      "reason":"Permission denied","selected":"Braies.png","undo":true,"unchanged":true}
    and .steps[2].detail == {"unchanged":true,"reopened":"Alpine lake.png","same_process":true}
    and .steps[3].detail == {"members":89,"name":"Braies.png","closed":1,"other_window":true,"same_process":true}
    and .steps[4].detail == {"questions":3,"saved":1,"canceled":true,"discarded":1,"ended":true}
    and .frames == ["G06","G06-failed"]
  ' "$run/replay.json"
)

check_direct() (
  set -e
  local run="$output/workspace-direct"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-direct "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Field notes.zip" and (.steps | length == 4 and all(.ok == true))
    and .steps[0].detail == {"direct":false,"staged":"Braies.png","unchanged":true}
    and .steps[1].detail == {"canceled":true,"reverted":true,"unchanged":true}
    and .steps[2].detail == {"canceled":true,"direct":true,"unchanged":true}
    and .steps[3].detail == {"direct_on_reopen":false,"same_process":true,"reopened_name":"Braies.png",
      "images":["Blue hour.png","Braies.png","First light.png"],
      "members":89,"name":"Braies.png","redo":false,"undo":false}
    and .frames == ["G08-pending","G16","G08","G21","G21-reopened"]
    and ((.direct_labels + [.direct_subtitle]) | index("Direct Mode: each change is saved at once") != null)
  ' "$run/replay.json"
)

check_creation() (
  set -e
  local run="$output/workspace-creation"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-creation "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == [] and .untouched == true
    and .fixture == "Field notes.zip" and (.steps | length == 14 and all(.ok == true))
    and .steps[0].detail.inputs == ["Alpine lake.tiff","Blue hour.tiff","First light.tiff","Pine valley.tiff"]
    and .steps[1].detail.compact == true
    and .steps[2].detail == {"blocked":true,"corrected":true}
    and [.steps[3:9][].detail.page] == ["What goes into the archive?","What is the archive for?",
      "Fast or small?","Does it need a password?","One file, or several parts?","Where does it go?"]
    and .steps[9].detail == {"draft_retained":true,"saved":true}
    and .steps[10].detail == {"protected":true,"part_mib":25,"show":"Parts"}
    and .steps[11].detail == {"blocked":true,"restored":"ZIP","protected":true}
    and .steps[12].detail == {"recovery_percent":5,"spares_percent":30,"part_mib":25}
    and .steps[13].detail == {"omitted":"Fog.tiff","written":.steps[0].detail.inputs,"kept":true}
    and .frames == ["F14","F15","F01-ready","F02","F02-matched","F03","F04","F05","F06",
                    "F07-review","F08","F08-summary","F09","F10","F18","F19","F19-save","F16","F16-result"]
  ' "$run/replay.json"
  jq -e '
    (.presets | length == 1) and .presets[0].name == "Print Delivery"
    and (.presets[0].value | .kind == "create" and .format == "zip" and .volume_size == 26214400
      and .volume_kind == "native" and .password == {"use":"ask"} and (has("destination") | not))
    and (.presets | tostring | test("lake|hill|[.]tiff|Projects"; "i") | not)
  ' "$run/settings/settings.json"
)

check_batch() (
  set -e
  local run="$output/workspace-batch"
  isolate_recovery
  mkdir "$run"
  prepare_private_fixture
  REPLAY_SOURCE="$PACKAGE_COMMIT" "$work/keyboard" "$program" --workspace-batch "$run"
  jq -e --arg sha "$PACKAGE_COMMIT" '
    .source_commit == $sha and .status == "passed" and .failures == []
    and .steps[0].detail.inputs == ["Rain.txt", "Route.csv", "Lake.tsv", "Wind.log"]
    and .steps[1].detail.cancel_unchanged and .steps[1].detail.kept == ["Rain.txt.zip", "Route.csv.zip"]
    and .finder_selected == ["Lake.tsv.zip", "Rain.txt (1).zip", "Route.csv (1).zip", "Wind.log.zip"]
    and .steps[-1].detail.reported == .finder_selected
    and .steps[-1].detail.selection_retained
    and (["F01", "F20", "F21", "F21-cancel", "F24", "F24-finder", "F24-return"] - .frames == [])
  ' "$run/replay.json"
  python3 -B scripts/macos_workspace.py batch "$REPLAY_FIXTURES"
)

# Preserve each failing status and still gather independent evidence.
failed=0
check_result() {
  if [[ $1 != 0 ]]; then
    printf '%s failed in %s with exit code %s\n' "$2" "${3:-$appearance}" "$1" >&2
    failed=1
  fi
}
for appearance in light dark; do
  reduced=false
  if [[ "$appearance" == dark ]]; then reduced=true; fi
  "$work/motion" "$reduced"
  test "$("$work/motion" read)" = "$reduced"
  set +e
  check_workspace "$appearance" "$reduced"
  check_result "$?" "Keyboard replay"
  check_pointer "$appearance" "$reduced"
  check_result "$?" "Outside release" "light (Reduce Motion=$reduced)"
  check_dividers "$appearance" "$reduced"
  check_result "$?" "Divider drag" "light (Reduce Motion=$reduced)"
  set -e
done
restore_motion
trap - EXIT
appearance=light
set +e
bash scripts/check_macos_workspace_operation.sh "$work/keyboard" "$program" cancel light
check_result "$?" "Cancel at the late conflict"
bash scripts/check_macos_workspace_operation.sh "$work/keyboard" "$program" extract light
check_result "$?" "Extract the reviewed files"
check_metadata
check_result "$?" "Review the download mark, permission changes and three choices for Mac metadata"
check_flat
check_result "$?" "Review flattened paths and compare all three outputs with the original ZIP"
check_empty_folder
check_result "$?" "Confirm the empty folder selection before writing"
check_extraction_presets
check_result "$?" "Verify the default preset, changed scope and missing destination"
check_protection
check_result "$?" "Protect the source and its alias when resolving conflicts"
bash scripts/check_macos_workspace_operation.sh "$work/keyboard" "$program" save light
check_result "$?" "Save As after revalidating the staged rename"
check_updates
check_result "$?" "Compare Update and Freshen for files and folders"
check_forks
check_result "$?" "Inspect a MacBinary resource fork and compare both extraction policies with the fixture"
check_trash
check_result "$?" "Restore a trashed archive through Finder and reopen the same ZIP"
check_relocation
check_result "$?" "Rename and move an archive to a second volume and reveal the retained source"
check_preferences
check_result "$?" "Review Mac imports, edit and cancel presets, verify copied filters and check the next extraction"
check_policies
check_result "$?" "Inspect ZIP limits and metadata, confirm password changes and cancel direct writes"
check_collection
check_result "$?" "Cancel Open, keep literal paths and collect files copied in Finder"
check_movement
check_result "$?" "Move or copy archive members and reject a conflicting move as a unit"
check_inside
check_result "$?" "Inspect a protected child, go back and reopen it in the same window"
check_additions
check_result "$?" "Review two files, cancel, then stage both with one Undo"
check_comment
check_result "$?" "Undo comment text and staged edits, check the ZIP limit and save a draft"
check_members
check_result "$?" "Copy, name, delete and undo members in the outline"
check_close
check_result "$?" "Close edited documents with Cancel, a failed save, Don't Save, Save and Quit"
check_direct
check_result "$?" "Confirm Direct Mode, revert a staged rename and verify the saved ZIP after reopening"
check_recovery
check_result "$?" "Recover or discard an interrupted verified replacement"
check_creation
check_result "$?" "Save protected archive choices without creating an archive"
check_batch
check_result "$?" "New Archive batch and Finder selection"
check_split_zip
check_result "$?" "Recheck split ZIP names and inspect both published parts"
check_documents
check_result "$?" "Matching archive names and a moved recent"
check_search
check_result "$?" "Collapse a branch, clear an empty search and review a single result"
check_context
check_result "$?" "Control-click a file, a range, an unselected file and blank space"
check_files
check_result "$?" "Refresh and unpin a folder, reveal the original ZIP and cancel both whole-file actions"
check_navigation
check_result "$?" "Restore the archive lead and scroll position across visits and sort by a hidden column"
check_filter_selection
check_result "$?" "Preview and apply filter matches, undo deletions and correct an invalid saved filter draft"
check_records
check_result "$?" "Hide a private record and inspect one duplicate by index"
check_checksum
check_result "$?" "Compare recorded properties and both clipboard values with the selected ZIP member"
check_reading
check_result "$?" "Check PDF, Markdown, binary and image previews against the original bytes"
check_budgets
check_result "$?" "Stop and retry full and prepared reads and compare both copies of a byte page"
check_transfer
check_result "$?" "Cut between documents and undo the source removal"
check_nested
check_result "$?" "Save a separate child copy and publish its parent"
check_names
check_result "$?" "Resolve header conflicts and convert one filename and comment"
check_help
check_result "$?" "Inspect Help, diagnostics, Desktop Setup, About and command search"
check_settings
check_result "$?" "Reveal a setting by synonym without changing it"
check_columns
check_result "$?" "Resize and reorder columns with the pointer and keyboard across a relaunch"
check_repair
check_result "$?" "Repair a RAR and rebuild its missing volume"
check_tools
check_result "$?" "Approve separate conversion losses and clean verified metadata"
check_listing
check_result "$?" "Export a renamed folder, the visible rows and the entire archive"
check_mail
check_result "$?" "Export Outlook messages with an unreadable picture"
check_opening
check_result "$?" "Canceling a protected open and scanning an incomplete ZIP"
# Run last because the system can keep indexing after the importer is gone.
check_installers
check_result "$?" "Install, move, repair and remove the private command link and verify Spotlight"
set -e
exit "$failed"
