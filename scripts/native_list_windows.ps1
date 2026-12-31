<#
A native Win32 list that `cargo xtask type-capture` measures ArcForge's list
text against. It shows three folder names in a ListView (SysListView32) in
report view with Explorer's theme and the Windows body size (14 logical
pixels). It copies the client area from the interactive desktop and reports where
the first name is drawn, in the image's pixels. When another process's window
covers the list (a hosted runner can show a system surface on top), it asks
DWM for the window's own content with PrintWindow(PW_RENDERFULLCONTENT) and
records which window covered it, as capture_windows_menu.ps1 does.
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
    Add-Type -Namespace ArcForge.TypeCapture -Name Native -UsingNamespace System.Text -MemberDefinition @'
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
// POINT is passed by value in one 64-bit register on x64 and ARM64: x in
// the low half, y in the high half.
[DllImport("user32.dll")]
public static extern IntPtr WindowFromPoint(long point);
[DllImport("user32.dll", CharSet = CharSet.Unicode)]
public static extern int GetClassName(IntPtr window, StringBuilder name, int capacity);
[DllImport("user32.dll")]
public static extern bool PrintWindow(IntPtr window, IntPtr deviceContext, uint flags);

[StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
struct LogFont {
    public int Height, Width, Escapement, Orientation, Weight;
    public byte Italic, Underline, StrikeOut, Script, OutPrecision, ClipPrecision, Quality, PitchAndFamily;
    [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 32)] public string FaceName;
}
[StructLayout(LayoutKind.Sequential)]
struct Extent { public int Width, Height; }
[DllImport("user32.dll")]
static extern IntPtr GetDC(IntPtr window);
[DllImport("user32.dll")]
static extern int ReleaseDC(IntPtr window, IntPtr deviceContext);
[DllImport("gdi32.dll", CharSet = CharSet.Unicode)]
static extern int GetObjectW(IntPtr font, int size, out LogFont value);
[DllImport("gdi32.dll", CharSet = CharSet.Unicode)]
static extern IntPtr CreateFontIndirectW(ref LogFont font);
[DllImport("gdi32.dll")]
static extern IntPtr SelectObject(IntPtr deviceContext, IntPtr value);
[DllImport("gdi32.dll")]
static extern bool DeleteObject(IntPtr value);
[DllImport("gdi32.dll", CharSet = CharSet.Unicode)]
static extern bool GetTextExtentPoint32W(IntPtr deviceContext, string text, int length, out Extent size);

static int TextWidth(IntPtr deviceContext, IntPtr font, string text) {
    IntPtr previous = SelectObject(deviceContext, font);
    try {
        if (!GetTextExtentPoint32W(deviceContext, text, text.Length, out Extent size))
            throw new InvalidOperationException("GetTextExtentPoint32W failed");
        return size.Width;
    } finally { SelectObject(deviceContext, previous); }
}
// The width of the text in the window's font: as GDI lays it out, each
// advance rounded to a whole pixel, and at the font's own advances, which a
// font of one pixel per design unit gives exactly (2048 to the em in Segoe
// UI).
public static double[] TextWidths(IntPtr window, string text) {
    IntPtr font = SendMessage(window, 0x31, IntPtr.Zero, IntPtr.Zero); // WM_GETFONT
    if (GetObjectW(font, Marshal.SizeOf<LogFont>(), out LogFont description) == 0 || description.Height >= 0)
        throw new InvalidOperationException("The list has no font with an em height.");
    int em = -description.Height;
    description.Height = -2048;
    IntPtr design = CreateFontIndirectW(ref description);
    IntPtr deviceContext = GetDC(window);
    try {
        return new[] { TextWidth(deviceContext, font, text), TextWidth(deviceContext, design, text) * em / 2048.0, em };
    } finally {
        ReleaseDC(window, deviceContext);
        DeleteObject(design);
    }
}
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
    # Win32 stores the em height as an integer. A 10.5 pt Font converted
    # to 17 pixels on Server 2025 and 18 on Windows 11 at the same 120 DPI.
    # Round the Windows Body size independently of ArcForge, on this monitor.
    $Dpi = [ArcForge.TypeCapture.Native]::GetDpiForWindow($List.Handle)
    $Em = [Math]::Round(14.0 * $Dpi / 96.0, [MidpointRounding]::AwayFromZero)
    $Body = [Drawing.Font]::new([Drawing.SystemFonts]::MessageBoxFont.FontFamily, [single]$Em,
        [Drawing.FontStyle]::Regular, [Drawing.GraphicsUnit]::Pixel)
    $List.Font = $Body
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
    $Center = $List.PointToScreen([Drawing.Point]::new([int]($Size.Width / 2), [int]($Size.Height / 2)))
    $Packed = ([long]$Center.Y -shl 32) -bor ([long]$Center.X -band 0xFFFFFFFFL)
    $OnTop = [ArcForge.TypeCapture.Native]::WindowFromPoint($Packed)
    $CoveredBy = $null
    if ($OnTop -ne $List.Handle) {
        $Class = [Text.StringBuilder]::new(256)
        [void][ArcForge.TypeCapture.Native]::GetClassName($OnTop, $Class, $Class.Capacity)
        $CoveredBy = $Class.ToString()
    }
    $Graphics = [Drawing.Graphics]::FromImage($Bitmap)
    try {
        if ($null -eq $CoveredBy) {
            $Graphics.CopyFromScreen($Origin.X, $Origin.Y, 0, 0, $Size, [Drawing.CopyPixelOperation]::SourceCopy)
        } else {
            # The list fills the form's client area. PW_CLIENTONLY | PW_RENDERFULLCONTENT.
            $DeviceContext = $Graphics.GetHdc()
            try {
                if (-not [ArcForge.TypeCapture.Native]::PrintWindow($Form.Handle, $DeviceContext, 3)) {
                    throw "PrintWindow failed while $CoveredBy covered the list."
                }
            } finally {
                $Graphics.ReleaseHdc($DeviceContext)
            }
        }
    } finally {
        $Graphics.Dispose()
    }
    $Bitmap.Save($CapturePath, [Drawing.Imaging.ImageFormat]::Png)
    $Bitmap.Dispose()
    $Font = $List.Font
    $Widths = [ArcForge.TypeCapture.Native]::TextWidths($List.Handle, 'Documents')
    if ($Widths[2] -ne $Em) { throw "Expected a $Em px em, got $($Widths[2]) px." }
    $Evidence = [ordered]@{
        status = 'captured'
        toolkit = 'Win32 ListView (SysListView32), report view'
        appearance = $Appearance
        theme = $Theme
        label = 'Documents'
        label_rect = @($Label.X, $Label.Y, $Label.Width, $Label.Height)
        label_advances = [ordered]@{ drawn_px = $Widths[0]; exact_px = $Widths[1]; em_px = $Widths[2] }
        scale = $Dpi / 96.0
        dpi = $Dpi
        font = [ordered]@{
            name = $Font.Name
            points = $Em * 72.0 / $Dpi
            source = 'SystemFonts.MessageBoxFont family, Windows Body size'
            logical_pixels = 14
        }
        font_smoothing = [ordered]@{
            enabled = [Windows.Forms.SystemInformation]::IsFontSmoothingEnabled
            type = [int][Windows.Forms.SystemInformation]::FontSmoothingType
            contrast = [Windows.Forms.SystemInformation]::FontSmoothingContrast
        }
        capture_api = $(if ($null -eq $CoveredBy) {
            'System.Drawing.Graphics.CopyFromScreen (SRCCOPY) of the list client area'
        } else {
            'PrintWindow (PW_CLIENTONLY | PW_RENDERFULLCONTENT) of the form'
        })
        covered_by = $CoveredBy
        process_id = $PID
    }
    $Form.Close()
    $Body.Dispose()
    $Evidence | ConvertTo-Json -Depth 4
    exit 0
} catch {
    [ordered]@{ status = 'unavailable'; reason = $_.Exception.Message } | ConvertTo-Json
    exit 1
}
