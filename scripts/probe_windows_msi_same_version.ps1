# Does a major upgrade replace a versioned arcforge.exe and afc.exe whose
# file version equals the installed one? Builds two small packages with the
# pinned WiX, with the scheduling of release/windows/ArcForge.wxs
# (RemoveExistingProducts after InstallInitialize, equal versions allowed):
# an older one (0.0.1) whose programs carry a marker after the image, as
# the lifecycle check's older package does, and a newer one (0.2.0) with the
# programs as built. Each is tried without REINSTALLMODE in the package and
# with REINSTALLMODE=emus. Installs per user, then upgrades, then removes.
param(
    [Parameter(Mandatory)][string]$Folder,
    [Parameter(Mandatory)][ValidateSet('x64', 'arm64')][string]$Architecture,
    [Parameter(Mandatory)][string]$Output
)

$null = New-Item -ItemType Directory -Force -Path $Output
$work = Join-Path $env:RUNNER_TEMP 'msi-same-version'
$null = New-Item -ItemType Directory -Force -Path $work
$report = [ordered]@{ architecture = $Architecture; cases = [Collections.Generic.List[object]]::new() }

dotnet tool restore | Out-Host
if ($LASTEXITCODE) { throw 'dotnet tool restore failed.' }

$newer = @{ 'arcforge.exe' = (Join-Path $Folder 'arcforge.exe'); 'afc.exe' = (Join-Path $Folder 'afc.exe') }
$older = @{}
foreach ($name in $newer.Keys) {
    $marked = Join-Path $work "older-$name"
    Copy-Item -LiteralPath $newer[$name] -Destination $marked
    $tail = [Text.Encoding]::ASCII.GetBytes("`0ArcForge lifecycle check: older build`0")
    $stream = [IO.File]::Open($marked, [IO.FileMode]::Append)
    $stream.Write($tail, 0, $tail.Length)
    $stream.Close()
    $older[$name] = $marked
}
function Hash([string]$Path) { if (Test-Path -LiteralPath $Path) { (Get-FileHash -LiteralPath $Path).Hash.ToLowerInvariant() } else { 'missing' } }
function Version([string]$Path) { if (Test-Path -LiteralPath $Path) { (Get-Item -LiteralPath $Path).VersionInfo.FileVersionRaw.ToString() } else { '' } }

$source = Join-Path $work 'probe.wxs'
Set-Content -LiteralPath $source -Encoding utf8 -Value @'
<Wix xmlns="http://wixtoolset.org/schemas/v4/wxs">
  <Package Name="ArcForge version probe" Manufacturer="Stokaro" Version="$(ProductVersion)"
           UpgradeCode="$(UpgradeCode)" Scope="perUserOrMachine" Language="1033" Compressed="yes">
    <MajorUpgrade Schedule="afterInstallInitialize" AllowSameVersionUpgrades="yes"
                  DowngradeErrorMessage="A newer version is installed." />
    <MediaTemplate EmbedCab="yes" />
    <?ifdef ReinstallMode ?>
    <Property Id="REINSTALLMODE" Value="$(ReinstallMode)" />
    <?endif?>
    <StandardDirectory Id="ProgramFiles6432Folder">
      <Directory Id="INSTALLFOLDER" Name="ArcForgeVersionProbe">
        <Component Id="Application">
          <File Id="ArcForgeExe" Source="$(ApplicationExe)" Name="arcforge.exe" KeyPath="yes" />
        </Component>
        <Component Id="CommandLine">
          <File Id="AfcExe" Source="$(CliExe)" Name="afc.exe" KeyPath="yes" />
        </Component>
      </Directory>
    </StandardDirectory>
  </Package>
</Wix>
'@

function Build-Package([string]$Name, [string]$Version, [hashtable]$Programs, [string]$Mode, [string]$UpgradeCode) {
    $msi = Join-Path $work "$Name.msi"
    $arguments = @('tool', 'run', 'wix', '--', 'build', '-nologo', '-arch', $Architecture, '-pdbtype', 'none',
        '-d', "ProductVersion=$Version", '-d', "UpgradeCode=$UpgradeCode",
        '-d', "ApplicationExe=$($Programs['arcforge.exe'])", '-d', "CliExe=$($Programs['afc.exe'])")
    if ($Mode) { $arguments += @('-d', "ReinstallMode=$Mode") }
    $arguments += @($source, '-o', $msi)
    & dotnet @arguments | Out-Host
    if ($LASTEXITCODE) { throw "wix build $Name failed." }
    $validate = & dotnet tool run wix -- msi validate -nologo $msi 2>&1 | Out-String
    [ordered]@{ path = $msi; validate_exit = $LASTEXITCODE; validate = $validate.Trim() }
}

function Invoke-Msiexec([string]$Arguments, [string]$Log) {
    $process = Start-Process -FilePath (Join-Path $env:SystemRoot 'System32\msiexec.exe') -ArgumentList "$Arguments /qn /l*v `"$Log`"" -Wait -PassThru
    $process.ExitCode
}

$installed = Join-Path $env:LOCALAPPDATA 'Programs\ArcForgeVersionProbe'
$codes = @{ '' = '5E1D0C6B-6A3F-4C55-9B35-0F2E7B9D4A11'; 'emus' = '9C0F3A2E-1B7D-4E68-A4C2-5D3B8E6F7A22' }
foreach ($mode in '', 'emus') {
    $label = if ($mode) { "REINSTALLMODE=$mode" } else { 'default REINSTALLMODE' }
    Write-Host "== $label"
    $tag = if ($mode) { $mode } else { 'default' }
    $case = [ordered]@{ package = $label }
    $case.older_package = Build-Package "older-$tag" '0.0.1' $older $mode $codes[$mode]
    $case.newer_package = Build-Package "newer-$tag" '0.2.0' $newer $mode $codes[$mode]
    $olderLog = Join-Path $Output "install-older-$tag.log"
    $newerLog = Join-Path $Output "upgrade-$tag.log"
    $case.install_older_exit = Invoke-Msiexec "/i `"$($case.older_package.path)`"" $olderLog
    $case.after_install = [ordered]@{}
    foreach ($name in 'arcforge.exe', 'afc.exe') {
        $path = Join-Path $installed $name
        $case.after_install[$name] = [ordered]@{ version = Version $path; is_older = (Hash $path) -eq (Hash $older[$name]) }
    }
    $case.upgrade_exit = Invoke-Msiexec "/i `"$($case.newer_package.path)`"" $newerLog
    $case.after_upgrade = [ordered]@{}
    foreach ($name in 'arcforge.exe', 'afc.exe') {
        $path = Join-Path $installed $name
        $hash = Hash $path
        $state = if ($hash -eq 'missing') { 'missing' } elseif ($hash -eq (Hash $newer[$name])) { 'newer' } elseif ($hash -eq (Hash $older[$name])) { 'older kept' } else { 'other' }
        $case.after_upgrade[$name] = $state
    }
    $case.log_lines = @(Get-Content -LiteralPath $newerLog | Where-Object {
            $_ -match 'Disallowing installation of component|Won''t Overwrite|Overwrite;|REINSTALLMODE|Product: ArcForge version probe -- Installation' } |
        ForEach-Object { $_.Trim() } | Select-Object -First 30)
    $case.remove_exit = Invoke-Msiexec "/x `"$($case.newer_package.path)`"" (Join-Path $Output "remove-$tag.log")
    if (Test-Path -LiteralPath $installed) { Remove-Item -LiteralPath $installed -Recurse -Force -ErrorAction SilentlyContinue }
    $report.cases.Add($case)
    Write-Host "install $($case.install_older_exit), upgrade $($case.upgrade_exit), remove $($case.remove_exit)"
    foreach ($name in $case.after_upgrade.Keys) { Write-Host "  $name after the upgrade: $($case.after_upgrade[$name])" }
    $case.log_lines | ForEach-Object { Write-Host "  log: $_" }
    Write-Host "  validate older: exit $($case.older_package.validate_exit) $($case.older_package.validate)"
}
$report | ConvertTo-Json -Depth 4 | Set-Content -LiteralPath (Join-Path $Output 'msi-same-version.json') -Encoding utf8
