# A native EDIT reference for the hosted IME replay. Input comes from the driver.
$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The reference edit requires a disposable, interactive hosted Windows desktop.'
}

Add-Type -AssemblyName System.Windows.Forms
$form = [System.Windows.Forms.Form]::new()
try {
    $form.Text = 'Windows IME reference edit'
    $form.StartPosition = 'CenterScreen'
    $form.Width = 560
    $form.Height = 300
    $edit = [System.Windows.Forms.TextBox]::new()
    $edit.AccessibleName = 'Windows IME edit'
    $edit.ImeMode = [System.Windows.Forms.ImeMode]::NoControl
    $edit.Left = 24
    $edit.Top = 30
    $edit.Width = 460
    $form.Controls.Add($edit)
    $form.ActiveControl = $edit
    [System.Windows.Forms.Application]::Run($form)
} finally {
    $form.Dispose()
}
