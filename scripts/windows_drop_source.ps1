# Shared by the isolated archive and WinUI desktop replays.
function Wait-DragLabel([type]$Desktop, $Source, [string]$Status, [int]$SourceX, [int]$SourceY) {
    # Shown can arrive before the child handles movement. Keep moving one
    # pixel around its center until MouseMove confirms the hit. No button
    # is down here. The caller starts the OLE drag exactly once.
    $point = @{ offset = 1 }
    $null = Wait-For 'mouse movement on the file label' {
        if ($Source.HasExited) { throw 'The drag fixture exited before the mouse reached its label.' }
        if ('over-label' -cin (Get-Content -LiteralPath $Status)) { return $true }
        $Desktop::MoveOverProcess($Source.Id, $SourceX + $point.offset, $SourceY)
        $point.offset = -$point.offset
    }
}

function Drop-ExternalFile([type]$Desktop, [string]$Output, [string]$Path, [string]$Name, [IntPtr]$Target, [int]$TargetProcess) {
    $status = Join-Path $Output "$Name-drag-source.log"
    # Windows PowerShell supplies the WinForms STA source as a separate
    # process on the inherited capture desktop. The shell clipboard is unused.
    $powershell = Join-Path $env:WINDIR 'System32/WindowsPowerShell/v1.0/powershell.exe'
    $start = [Diagnostics.ProcessStartInfo]::new($powershell)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardError = $true
    foreach ($argument in @('-NoProfile', '-NonInteractive', '-STA', '-File',
            (Join-Path $PSScriptRoot 'windows_file_drag_fixture.ps1'),
            '-Source', $Path, '-StatusFile', $status)) {
        $start.ArgumentList.Add($argument)
    }
    $source = [Diagnostics.Process]::Start($start)
    try {
        $form = Wait-For 'the external WinForms drag fixture' {
            if ($source.HasExited) { throw "The drag fixture exited before showing its window. $($source.StandardError.ReadToEnd())" }
            $handle = $Desktop::Find($source.Id, 'ArcForge file drag fixture')
            if ($handle -ne [IntPtr]::Zero -and (Test-Path -LiteralPath $status) -and
                'shown' -cin (Get-Content -LiteralPath $status)) { $handle }
        } 40
        $from = $Desktop::Frame($form)
        $to = $Desktop::Frame($Target)
        $sourceX = $from.Left + [int]($from.Width / 2)
        $sourceY = $from.Top + [int]($from.Height * 0.7)
        Wait-DragLabel $Desktop $source $status $sourceX $sourceY
        $Desktop::MoveOverProcess($source.Id, $sourceX, $sourceY)
        $Desktop::Button(0x0002)
        try {
            $null = Wait-For 'the Windows file drag to begin' {
                (Test-Path -LiteralPath $status) -and ('began' -in (Get-Content -LiteralPath $status))
            }
            $x = $to.Left + [int]($to.Width * 0.65)
            $y = $to.Top + [int]($to.Height * 0.55)
            $Desktop::MoveOverProcess($TargetProcess, $x, $y)
            $null = Wait-For 'ArcForge to accept the file with Copy' {
                'accepted-copy' -in (Get-Content -LiteralPath $status)
            }
            $Desktop::MoveOverProcess($TargetProcess, $x, $y)
        } finally {
            $Desktop::Button(0x0004)
        }
        if (-not $source.WaitForExit(5000) -or $source.ExitCode -ne 0 -or
            'ended-copy' -cnotin (Get-Content -LiteralPath $status)) {
            throw 'The Windows drag source did not finish with Copy.'
        }
    } finally {
        if (-not $source.HasExited) {
            $source.Kill()
            if (-not $source.WaitForExit(5000)) { throw 'The verification drag source did not exit.' }
        }
        $source.Dispose()
    }
}
