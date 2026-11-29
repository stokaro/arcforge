<#
A native Win32 list that `cargo xtask type-capture` measures ArcForge's list
text against. It shows three folder names in a ListView (SysListView32) in
report view with Explorer's theme and font (Segoe UI 9 pt, the message box
font), copies its client area from the interactive desktop and reports where
the first name is drawn, in the image's pixels.
Usage: pwsh -NoProfile -File native_list_windows.ps1 -Output 'C:\type\native-light.png' -Appearance light
Win32 contracts: learn.microsoft.com/windows/win32/controls/list-view-controls-overview
learn.microsoft.com/windows/win32/api/uxtheme/nf-uxtheme-setwindowtheme
#>
param(
    [string]$Output = '',
    [ValidateSet('light', 'dark')]
    [string]$Appearance = 'light'
)

$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
[Console]::OutputEncoding = [Text.UTF8Encoding]::new($false)

try {
    if (-not $IsWindows) {
        throw 'The Win32 reference list runs only on Windows.'
    }
    if ([string]::IsNullOrEmpty($Output) -or -not [IO.Path]::IsPathFullyQualified($Output) -or
        [IO.Path]::GetExtension($Output) -ine '.png') {
        throw 'Output must be an absolute PNG path.'
    }
    $CapturePath = [IO.Path]::GetFullPath($Output)
    if (Test-Path -LiteralPath $CapturePath) {
        throw 'Refusing to overwrite an existing capture path.'
    }
    Add-Type -AssemblyName System.Windows.Forms
    Add-Type -AssemblyName System.Drawing
    Add-Type -Namespace ArcForge.TypeCapture -Name Native -MemberDefinition @'
[DllImport("user32.dll")]
public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
[DllImport("user32.dll")]
public static extern uint GetDpiForWindow(IntPtr window);
[DllImport("uxtheme.dll", CharSet = CharSet.Unicode)]
public static extern int SetWindowTheme(IntPtr window, string application, string idList);
[DllImport("dwmapi.dll")]
public static extern int DwmSetWindowAttribute(IntPtr window, int attribute, ref int value, int size);
[DllImport("user32.dll")]
public static extern IntPtr SendMessage(IntPtr window, int message, IntPtr wParam, IntPtr lParam);
'@

    $Dark = $Appearance -eq 'dark'
    # Physical pixels on every monitor, as ArcForge's own window uses.
    [void][ArcForge.TypeCapture.Native]::SetThreadDpiAwarenessContext([IntPtr]::new(-4))
    [Windows.Forms.Application]::EnableVisualStyles()
    $Form = [Windows.Forms.Form]::new()
    $Form.Text = 'Native list reference'
    $Form.StartPosition = 'Manual'
    $Form.Location = [Drawing.Point]::new(160, 160)
    $Form.ClientSize = [Drawing.Size]::new(360, 140)
    $Form.TopMost = $true
    $Form.ShowInTaskbar = $false
    $List = [Windows.Forms.ListView]::new()
    $List.View = [Windows.Forms.View]::Details
    $List.HeaderStyle = [Windows.Forms.ColumnHeaderStyle]::None
    $List.BorderStyle = [Windows.Forms.BorderStyle]::None
    $List.FullRowSelect = $true
    $List.Dock = [Windows.Forms.DockStyle]::Fill
    $List.Font = [Drawing.SystemFonts]::MessageBoxFont
    [void]$List.Columns.Add('Name', 340)
    foreach ($Name in @('Documents', 'Photos', 'Data')) {
        [void]$List.Items.Add($Name)
    }
    if ($Dark) {
        # Explorer's dark list: the DarkMode_Explorer theme with its colors.
        $List.BackColor = [Drawing.Color]::FromArgb(25, 25, 25)
        $List.ForeColor = [Drawing.Color]::White
        $Form.BackColor = $List.BackColor
    }
    $Form.Controls.Add($List)
    $Form.add_HandleCreated({
        $Value = [int]$Dark
        # DWMWA_USE_IMMERSIVE_DARK_MODE
        [void][ArcForge.TypeCapture.Native]::DwmSetWindowAttribute($Form.Handle, 20, [ref]$Value, 4)
    })
    $Form.Show()
    $Theme = $(if ($Dark) { 'DarkMode_Explorer' } else { 'Explorer' })
    [void][ArcForge.TypeCapture.Native]::SetWindowTheme($List.Handle, $Theme, $null)
    # Explorer hides focus rectangles until the keyboard is used; without
    # this the focused first row is framed inside the measured label.
    # WM_CHANGEUISTATE with MAKEWPARAM(UIS_SET, UISF_HIDEFOCUS).
    [void][ArcForge.TypeCapture.Native]::SendMessage($List.Handle, 0x127, [IntPtr]::new(0x10001), [IntPtr]::Zero)
    $Form.Activate()
    $Settle = [Diagnostics.Stopwatch]::StartNew()
    while ($Settle.ElapsedMilliseconds -lt 1000) {
        [Windows.Forms.Application]::DoEvents()
        Start-Sleep -Milliseconds 20
    }
    $Label = $List.Items[0].GetBounds([Windows.Forms.ItemBoundsPortion]::Label)
    $Origin = $List.PointToScreen([Drawing.Point]::Empty)
    $Size = $List.ClientSize
    $Bitmap = [Drawing.Bitmap]::new($Size.Width, $Size.Height, [Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $Graphics = [Drawing.Graphics]::FromImage($Bitmap)
    try {
        $Graphics.CopyFromScreen($Origin.X, $Origin.Y, 0, 0, $Size, [Drawing.CopyPixelOperation]::SourceCopy)
    } finally {
        $Graphics.Dispose()
    }
    $Bitmap.Save($CapturePath, [Drawing.Imaging.ImageFormat]::Png)
    $Bitmap.Dispose()
    $Dpi = [ArcForge.TypeCapture.Native]::GetDpiForWindow($List.Handle)
    $Font = $List.Font
    $Evidence = [ordered]@{
        status = 'captured'
        toolkit = 'Win32 ListView (SysListView32), report view'
        appearance = $Appearance
        theme = $Theme
        label = 'Documents'
        label_rect = @($Label.X, $Label.Y, $Label.Width, $Label.Height)
        scale = $Dpi / 96.0
        dpi = $Dpi
        font = [ordered]@{
            name = $Font.Name
            points = $Font.SizeInPoints
            source = 'SystemFonts.MessageBoxFont'
        }
        font_smoothing = [ordered]@{
            enabled = [Windows.Forms.SystemInformation]::IsFontSmoothingEnabled
            type = [int][Windows.Forms.SystemInformation]::FontSmoothingType
            contrast = [Windows.Forms.SystemInformation]::FontSmoothingContrast
        }
        capture_api = 'System.Drawing.Graphics.CopyFromScreen (SRCCOPY) of the list client area'
        process_id = $PID
    }
    $Form.Close()
    $Evidence | ConvertTo-Json -Depth 4
    exit 0
} catch {
    [ordered]@{ status = 'unavailable'; reason = $_.Exception.Message } | ConvertTo-Json
    exit 1
}
