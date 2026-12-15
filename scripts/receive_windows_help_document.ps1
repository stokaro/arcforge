param([Parameter(Mandatory)][string]$Path)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
[Windows.Forms.Application]::EnableVisualStyles()
$form = [Windows.Forms.Form]::new()
$form.Text = "ArcForge Help receiver - $([IO.Path]::GetFileName($Path))"
$form.ClientSize = [Drawing.Size]::new(700, 500)
$text = [Windows.Forms.TextBox]::new()
$text.Multiline = $true
$text.ReadOnly = $true
$text.Dock = [Windows.Forms.DockStyle]::Fill
$text.ScrollBars = [Windows.Forms.ScrollBars]::Vertical
$text.Text = [IO.File]::ReadAllText($Path)
$form.Controls.Add($text)
try { [Windows.Forms.Application]::Run($form) } finally { $form.Dispose() }
