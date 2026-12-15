# Registration checks examine both hives before and after each MSI operation.
# Open the key for this read only. A missing key has no values.
function Open-RegistrationKey([string]$Key) {
    if ($Key.StartsWith('HKCU:\')) { return [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey($Key.Substring(6)) }
    if ($Key.StartsWith('HKLM:\')) { return [Microsoft.Win32.Registry]::LocalMachine.OpenSubKey($Key.Substring(6)) }
    throw "Unknown registration root: $Key"
}
function Get-DirectValue([string]$Key, [string]$Name) {
    $item = Open-RegistrationKey $Key
    if ($null -eq $item) { return $null }
    try { $item.GetValue($Name, $null, 'DoNotExpandEnvironmentNames') }
    finally { $item.Dispose() }
}
function Get-DirectValueNames([string]$Key) {
    $item = Open-RegistrationKey $Key
    if ($null -eq $item) { return @() }
    try { @($item.GetValueNames() | Sort-Object) }
    finally { $item.Dispose() }
}

$script:ProbeCalls=0
$script:ProviderTime=[Diagnostics.Stopwatch]::new()
$script:DirectTime=[Diagnostics.Stopwatch]::new()
function Get-Value([string]$Key, [string]$Name) {
    $script:ProviderTime.Start()
    $viaProvider = Get-ProviderValue $Key $Name
    $script:ProviderTime.Stop()
    $script:DirectTime.Start()
    $viaKey = Get-DirectValue $Key $Name
    $script:DirectTime.Stop()
    if ((ConvertTo-Json -Compress -InputObject $viaKey) -cne (ConvertTo-Json -Compress -InputObject $viaProvider)) { throw "Registry value observations differ" }
    $script:ProbeCalls++
    $viaKey
}
function Get-ValueNames([string]$Key) {
    $script:ProviderTime.Start()
    $viaProvider = @(Get-ProviderValueNames $Key)
    $script:ProviderTime.Stop()
    $script:DirectTime.Start()
    $viaKey = @(Get-DirectValueNames $Key)
    $script:DirectTime.Stop()
    if ((ConvertTo-Json -Compress -InputObject $viaKey) -cne (ConvertTo-Json -Compress -InputObject $viaProvider)) { throw "Registry name observations differ" }
    $script:ProbeCalls++
    $viaKey
}
function Write-ReadTiming {
    Write-Host "Matching reads $($script:ProbeCalls), provider ms $($script:ProviderTime.ElapsedMilliseconds), key ms $($script:DirectTime.ElapsedMilliseconds)"
}
