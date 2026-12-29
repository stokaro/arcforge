# Keep the operation contract identical with and without VoiceOver.
def extracted:
    .source_commit == $sha and .untouched and .canceled == ($mode == "cancel")
    and .status == "passed" and .failures == []
    and (["D02", "D03", "D06", "D07", "D08", "D09"] - .frames == [])
    and (if ($mode == "cancel") then (.frames | index("D09-canceled") != null)
         else (["D11", "D15", "D19", "D20", "D09-resolved", "extraction-complete", "E08-finder", "E11-report", "E11", "E11-cleared"] - .frames == [])
            and .steps[-1].detail.reported == ["Alpine lake 2.png", "Blue hour.png", "First light 2.png"]
            and .steps[-1].detail.finder_selected == .steps[-1].detail.reported
            and .steps[-1].detail.cancel_preserved_report == true
            and .steps[-1].detail.cleared_portable_history == true end);
def saved:
    .source_commit == $sha and .refused_overwrite and .tested_entries == 89
    and .status == "passed" and .failures == []
    and .steps[0].detail.canceled and (.steps[0].detail.help | contains("Blue hour.png") and contains("already in use"))
    and .steps[5].detail.member == "Illustrations/First light.png" and .steps[5].detail.other_intact == 88
    and .steps[5].detail.escape_kept_alert and .steps[5].detail.return_kept_selection
    and .fixture == ["Field notes.zip", "Field damage.zip"]
    and .steps[5].detail.previous == "README.txt" and .steps[5].detail.verdict == "Intact"
    and .steps[6].detail.selected == "First light.png" and .steps[6].detail.untouched
    and .steps[6].detail.verdict == "Damaged: Invalid checksum"
    and (["G25", "G03", "G04", "G05", "G07", "G07-revert", "G15", "H01", "H02", "H02-intact", "H22"] - .frames == []);
def dark_window:
    .selected_appearance == "Dark" and .points == [900, 580];
(if $mode == "save" then saved
 elif $mode == "moved" or $mode == "denied" then
    $profile == "assisted" and .source_commit == $sha and .untouched
    and .status == "passed" and .failures == []
    and .steps[-1].detail == {access:$mode,restored_selection:true}
    and (["D02","D03","D06","D07","D08","D09-access","D09-draft"] - .frames == [])
 elif $mode == "cancel" or $mode == "extract" then extracted
 else false end)
and (if $profile == "assisted" then
       .appearance == "dark" and .window_points == [900, 580] and .voiceover_active == true
       and (.notes_window | dark_window)
       and ($mode != "save" or (.damage_window | dark_window))
     else $profile == "light" and .appearance == "light" end)
