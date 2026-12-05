param([string]$Incoming)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing.Common
[Windows.Forms.Application]::EnableVisualStyles()
$pick = [Windows.Forms.Form]::new()
$pick.Text = 'Disk File'
$pick.TopMost = $true
$pick.StartPosition = [Windows.Forms.FormStartPosition]::Manual
$pick.Location = [Drawing.Point]::new(380, 3)
$pick.ClientSize = [Drawing.Size]::new(168, 50)
$tile = [Windows.Forms.Button]::new()
$tile.Dock = [Windows.Forms.DockStyle]::Fill
$tile.Text = [IO.Path]::GetFileName($Incoming)
$files = [string[]]@([IO.Path]::GetFullPath($Incoming))
$tile.add_MouseDown({
    param($sender, $eventArgs)
    if ($eventArgs.Button -eq [Windows.Forms.MouseButtons]::Left) {
        $drag = [Windows.Forms.DataObject]::new()
        $drag.SetData([Windows.Forms.DataFormats]::FileDrop, $files)
        $null = $sender.DoDragDrop($drag, [Windows.Forms.DragDropEffects]::Copy)
    }
}.GetNewClosure())
$pick.Controls.Add($tile)
[Windows.Forms.Application]::Run($pick)
