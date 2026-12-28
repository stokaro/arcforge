# Exercise the packaged WinUI window on a disposable hosted desktop.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output
)
. "$PSScriptRoot/windows_desktop_input.ps1"
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The workspace test needs a disposable Windows desktop.'
}
$null = New-Item -ItemType Directory -Path $Output
$env:ARCFORGE_PORTABLE_HOME = (New-Item -ItemType Directory -Path "$Output/settings").FullName
$zip = Join-Path $Output 'Field notes.zip'
New-FixtureZip $zip ([ordered]@{
    'Agenda.txt' = "Review the meeting notes and field observations."
    'Itinerary.txt' = "Travel plans."
    'Survey.csv' = "Date,Distance,Time`n2026-07-14,142,93`n"
    'Photos/Notes.txt' = "Summer field trip."
})
$original = (Get-FileHash $zip).Hash
$app = Start-Process -FilePath $Application -ArgumentList ('"' + $zip + '"') -PassThru `
    -RedirectStandardError "$Output/application.log"
$window = [IntPtr]::Zero
function Save-Window([IntPtr]$Handle, [string]$Name) {
    Start-Sleep -Milliseconds 500
    $null = [ArcForgeDesktop]::Capture($Handle, $app.Id, "$Output/$Name.png")
}
function Click-Control([IntPtr]$Handle, [string]$Name) {
    $button = Wait-For $Name { Find-Named $Handle $Name }
    $box = $button.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($Handle, [int]($box.X + $box.Width / 2), [int]($box.Y + $box.Height / 2), $true)
}
try {
    $window = Wait-For 'a WinUI window with the fixture name' {
        if ($app.HasExited) { throw "ArcForge exited during startup with code $($app.ExitCode)." }
        $handle = [ArcForgeDesktop]::Find($app.Id, 'Field notes.zip - ArcForge', $true)
        if ($handle -ne [IntPtr]::Zero) { $handle }
    } 40
    [ArcForgeDesktop]::MoveIntoView($window)
    [void][ArcForgeDesktop]::SetForegroundWindow($window)
    $null = Wait-For 'the real archive rows' {
        (Find-NamesContaining $window 'Agenda.txt') -and (Find-NamesContaining $window 'Survey.csv')
    }
    $root = Get-Root $window
    $details = [ordered]@{
        source = $env:GITHUB_SHA
        os = [Environment]::OSVersion.Version.ToString()
        target = $env:TARGET
        dpi = [ArcForgeDesktop]::GetDpiForWindow($window)
        size = [ArcForgeDesktop]::FrameSize($window)
        class = [ArcForgeDesktop]::ClassOf($window)
        names = @(Find-NamesContaining $window '')
    }
    $details | ConvertTo-Json -Depth 4 | Set-Content "$Output/workspace.json"
    if (-not (Find-Named $window 'More commands') -or (Find-Named $window 'File')) {
        throw 'Expected an overflow button and no title menu headings.'
    }
    Save-Window $window '01-archive'
    Click-Control $window 'More commands'
    $null = Wait-For 'the File submenu in More commands' { Find-Named $window 'File' }
    Save-Window $window '02-more'
    Send-Chord $app.Id 'Escape'
    $null = Wait-For 'the closed command menu' { -not (Find-Named $window 'File') }
    Click-Control $window 'Size'
    $null = Wait-For 'the archive after sorting' { Find-NamesContaining $window 'Itinerary.txt' }
    Send-Chord $app.Id 'Ctrl+N'
    $form = Wait-For 'the short New Archive form' {
        $handle = [ArcForgeDesktop]::GetForegroundWindow()
        if ($handle -ne $window -and [ArcForgeDesktop]::ProcessOf($handle) -eq $app.Id -and
            (Find-Named $handle 'More options')) { $handle }
    }
    Save-Window $form '03-new-archive'
    Click-Control $form 'More options'
    $null = Wait-For 'the Files step' { Find-NamesContaining $form 'What goes into the archive?' }
    Save-Window $form '04-files'
    Send-Chord $app.Id 'Escape'
    if ((Get-FileHash $zip).Hash -ne $original) { throw 'Opening a dialog changed the original ZIP.' }
} finally {
    if (-not $app.HasExited) {
        try {
            [ArcForgeDesktop]::Describe($app.Id) | Set-Content "$Output/windows.log"
            $active = [ArcForgeDesktop]::GetForegroundWindow()
            if ([ArcForgeDesktop]::ProcessOf($active) -eq $app.Id) { Save-Window $active 'last-window' }
        } finally {
            $null = $app.CloseMainWindow()
            if (-not $app.WaitForExit(5000)) { $app.Kill() }
        }
    }
    if (Test-Path "$Output/application.log") { Get-Content "$Output/application.log" -Tail 30 }
}
