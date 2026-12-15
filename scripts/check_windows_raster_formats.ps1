# Verify actual Inspector pixels and fallback bytes on isolated native Windows.
param(
    [Parameter(Mandatory)][string]$Application,
    [Parameter(Mandatory)][string]$Output,
    [Parameter(Mandatory)][string]$Fixtures,
    [Parameter(Mandatory)][ValidatePattern('^ArcForgeCapture-[a-f0-9]{32}$')][string]$ExpectedDesktop
)

. "$PSScriptRoot/windows_desktop_input.ps1"
[ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
Add-Type -ReferencedAssemblies @($script:DesktopReferences | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Drawing;

public static class ArcForgeRasterWitness
{
    public static double[] Observe(string path, int[] samples, int separation)
    {
        using var bitmap = new Bitmap(path);
        int[] counts = new int[2];
        int[] centers = new int[2];
        int left = bitmap.Width - 310;
        for (int y = 125; y < Math.Min(bitmap.Height, 430); y += 4)
        {
            for (int x = left; x < bitmap.Width - 8; x += 4)
            {
                Color color = bitmap.GetPixel(x, y);
                for (int index = 0; index < 2; index++)
                {
                    if (Math.Abs(color.R - samples[index * 3]) > 38 ||
                        Math.Abs(color.G - samples[index * 3 + 1]) > 38 ||
                        Math.Abs(color.B - samples[index * 3 + 2]) > 38) continue;
                    counts[index]++;
                    centers[index] += x - left;
                }
            }
        }
        if (counts[0] < 32 || counts[1] < 32) return null;
        double low = (double)centers[0] / counts[0];
        double high = (double)centers[1] / counts[1];
        return high - low < separation ? null : new[] {
            (double)counts[0], counts[1], Math.Round(low, 1), Math.Round(high, 1)
        };
    }
}
'@

$Application = [IO.Path]::GetFullPath($Application)
$Fixtures = [IO.Path]::GetFullPath($Fixtures)
$manifest = Get-Content -LiteralPath (Join-Path $Fixtures 'raster-manifest.json') -Raw | ConvertFrom-Json
$archive = Join-Path $Fixtures $manifest.archive
$checksum = (Get-FileHash -LiteralPath $archive).Hash.ToLowerInvariant()
if ($checksum -cne $manifest.sha256) { throw 'Fixture checksum mismatch.' }
$null = New-Item -ItemType Directory -Path $Output
$settings = (New-Item -ItemType Directory -Path (Join-Path $Output 'settings')).FullName
$temp = (New-Item -ItemType Directory -Path (Join-Path $Output 'temp')).FullName
@{ appearance = 'light'; window = @{ width = 930; height = 710 };
    pane_sizes = @{ favorites = 215; inspector = 320 } } | ConvertTo-Json -Depth 4 |
    Set-Content -LiteralPath (Join-Path $settings 'settings.json')
$app = $null
$workspace = [IntPtr]::Zero
$report = [ordered]@{
    status = 'failed'; product = Get-ProductIdentity $Application; desktop = Get-DesktopIdentity
    fixture_sha256 = $checksum; cases = [ordered]@{}; failures = [ordered]@{}
}

function Save-Frame([string]$Name) {
    [ArcForgeCaptureDesktop]::Verify($ExpectedDesktop)
    $path = Join-Path $Output "$Name.png"
    $null = [ArcForgeDesktop]::Capture($workspace, $app.Id, $path)
    $path
}

function Click-Element($Element) {
    if (-not (Test-Shown $Element) -or -not $Element.Current.IsEnabled) {
        throw "$($Element.Current.Name) does not accept a pointer click."
    }
    $bounds = $Element.Current.BoundingRectangle
    [ArcForgeDesktop]::ClickAt($workspace, [int]($bounds.Left + $bounds.Width / 2),
        [int]($bounds.Top + $bounds.Height / 2), $true)
}

function Select-Member([string]$Name) {
    if (-not (Test-Selected $workspace $Name)) {
        Click-Element (Wait-For "visible row $Name" { Find-Row $workspace $Name })
    }
    $null = Wait-For "selection of $Name" { Test-Selected $workspace $Name }
}

function Wait-WorkspaceText([string]$Text) {
    $null = Wait-For "visible text $Text" { @(Find-NamesContaining $workspace $Text).Count -gt 0 }
}

try {
    $start = [Diagnostics.ProcessStartInfo]::new($Application)
    $start.UseShellExecute = $false
    $start.WorkingDirectory = $Output
    $start.Environment['ARCFORGE_PORTABLE_HOME'] = $settings
    $start.Environment['TEMP'] = $temp
    $start.Environment['TMP'] = $temp
    $start.ArgumentList.Add('--')
    $start.ArgumentList.Add($archive)
    $app = [Diagnostics.Process]::Start($start)
    $workspace = Wait-For 'archive workspace with a raster row' {
        $handle = [ArcForgeDesktop]::Find($app.Id, "$($manifest.archive) - ArcForge", $true)
        if ($handle -ne [IntPtr]::Zero -and (Find-Row $handle $manifest.supported[0].name)) { $handle }
    } 25
    [ArcForgeDesktop]::MoveIntoView($workspace)
    $null = Wait-For 'archive workspace focus' {
        [void][ArcForgeDesktop]::SetForegroundWindow($workspace)
        [ArcForgeDesktop]::GetForegroundWindow() -eq $workspace
    }

    foreach ($specimen in $manifest.supported) {
        $name = $specimen.name
        $format = $specimen.format
        [int[]]$swatches = @($specimen.colors[0]) + @($specimen.colors[1])
        Select-Member $name
        $clock = [Diagnostics.Stopwatch]::StartNew()
        $observed = $null
        # This generated 48-megapixel specimen was still decoding after eight
        # seconds on the debug ARM64 runner. The smaller specimens keep that bound.
        $timeoutSeconds = if ($format -eq 'large-jpeg') { 30 } else { 8 }
        while ($clock.Elapsed.TotalSeconds -lt $timeoutSeconds) {
            if (Test-Selected $workspace $name) {
                $frame = Save-Frame $format
                $observed = [ArcForgeRasterWitness]::Observe($frame, $swatches, $specimen.minimum_separation)
                if ($observed) { break }
            }
            Start-Sleep -Milliseconds 100
        }
        if (-not $observed) {
            $report.failures[$format] = 'expected Inspector swatches did not render'
            continue
        }
        $report.cases[$format] = @{
            member = $name; samples = $observed[0..1]; horizontal_centers = $observed[2..3]
            observed_after_selection_seconds = [Math]::Round($clock.Elapsed.TotalSeconds, 3)
        }
    }

    Select-Member $manifest.unsupported.name
    Wait-WorkspaceText 'Preview unavailable for this file.'
    $fallback = Wait-For 'unsupported image Hex action' { Find-Named $workspace 'View in Hex' }
    $null = Save-Frame 'avif-fallback'
    Click-Element $fallback
    Wait-WorkspaceText $manifest.unsupported.hex_marker
    Wait-WorkspaceText 'Data verified'
    if (-not (Test-Selected $workspace $manifest.unsupported.name)) { throw 'AVIF selection changed.' }
    $null = Save-Frame 'avif-hex'
    $report.cases.avif = @{ member = $manifest.unsupported.name; fallback = $true; hex_verified = $true }
    if ((Get-FileHash -LiteralPath $archive).Hash.ToLowerInvariant() -cne $checksum) {
        throw 'The preview replay changed the source ZIP.'
    }
    $report.source_bytes_unchanged = $true
    if ($report.failures.Count -gt 0) { throw ($report.failures | ConvertTo-Json -Compress) }

    Send-Chord $app.Id 'Alt+F4'
    if (-not $app.WaitForExit(8000)) { throw 'The raster workspace did not close normally.' }
    $report.status = 'passed'
}
finally {
    if ($app -and -not $app.HasExited) {
        if ($workspace -ne [IntPtr]::Zero) {
            try { $null = Save-Frame 'failure' } catch { Write-Warning $_ }
        }
        $app.Kill()
        $app.WaitForExit()
    }
    $report | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath (Join-Path $Output 'replay.json')
}
