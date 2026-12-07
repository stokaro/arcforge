param([Parameter(Mandatory)][string]$Output)
$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted') {
    throw 'The caption geometry probe requires the isolated hosted desktop.'
}
New-Item -ItemType Directory -Force $Output | Out-Null
Add-Type -AssemblyName System.Windows.Forms, System.Windows.Forms.Primitives, System.Drawing.Common
$dependencies = @(
    [Windows.Forms.Form].Assembly.Location,
    [Windows.Forms.Message].Assembly.Location,
    [Drawing.Bitmap].Assembly.Location
) + @(
    Get-ChildItem -LiteralPath ([IO.Path]::GetDirectoryName([Drawing.Bitmap].Assembly.Location)) `
        -Filter 'System.Private.Windows.*.dll' | ForEach-Object { $_.FullName }
)
$replacementNames = $dependencies | ForEach-Object { [IO.Path]::GetFileName($_) }
$references = @(Get-ChildItem -LiteralPath (Join-Path $PSHOME 'ref') -Filter '*.dll' |
    Where-Object { $replacementNames -notcontains $_.Name } | ForEach-Object { $_.FullName }) + $dependencies
Add-Type -ReferencedAssemblies ($references | Sort-Object -Unique) -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Drawing;
using System.Drawing.Imaging;
using System.IO;
using System.Runtime.InteropServices;
using System.Threading;
using System.Windows.Forms;

public sealed class CaptionMenuGeometry : Form
{
    const int OverlappedCaption = 0x00C00000;
    const int NcCalcSize = 0x0083, NcHitTest = 0x0084;
    private readonly string mode;

    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)]
    struct Margins { public int Left, Right, Top, Bottom; }
    [DllImport("user32.dll")] static extern IntPtr CreateMenu();
    [DllImport("user32.dll")] static extern IntPtr CreatePopupMenu();
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern bool AppendMenuW(IntPtr menu, uint flags, UIntPtr item, string title);
    [DllImport("user32.dll")] static extern bool SetMenu(IntPtr window, IntPtr menu);
    [DllImport("user32.dll")] static extern bool DestroyMenu(IntPtr menu);
    [DllImport("user32.dll")] static extern IntPtr GetMenu(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect bounds);
    [DllImport("user32.dll")] static extern bool GetMenuItemRect(IntPtr window, IntPtr menu, uint item, out Rect bounds);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] static extern int GetSystemMetricsForDpi(int item, uint dpi);
    [DllImport("user32.dll")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr window, uint message, IntPtr wparam, IntPtr lparam);
    [DllImport("dwmapi.dll")] static extern bool DwmDefWindowProc(IntPtr window, uint message, IntPtr wparam, IntPtr lparam, out IntPtr result);
    [DllImport("dwmapi.dll")] static extern int DwmExtendFrameIntoClientArea(IntPtr window, ref Margins margins);
    [DllImport("dwmapi.dll")] static extern int DwmGetWindowAttribute(IntPtr window, uint property, out Rect bounds, int length);
    [DllImport("dwmapi.dll")] static extern int DwmFlush();

    public sealed class Report
    {
        public string Mode;
        public bool NativeMenuAttached, CaptionSameRow, CaptionButtonsHit, SystemMenuHit, Foreground;
        public int[] WindowBounds, MenuBounds, CaptionBounds, CaptionHitTargets;
    }

    CaptionMenuGeometry(string mode)
    {
        this.mode = mode;
        Text = "System menu and caption geometry - " + mode;
        StartPosition = FormStartPosition.Manual;
        Location = new Point(90, 90);
        Size = new Size(700, 360);
        BackColor = Color.White;
    }

    protected override CreateParams CreateParams
    {
        get
        {
            var style = base.CreateParams;
            if (mode == "no-caption") style.Style &= ~OverlappedCaption;
            return style;
        }
    }

    protected override void WndProc(ref Message message)
    {
        if (message.Msg == NcHitTest &&
            DwmDefWindowProc(message.HWnd, (uint)message.Msg, message.WParam, message.LParam, out IntPtr hit))
        {
            message.Result = hit;
            return;
        }
        base.WndProc(ref message);
        if (mode == "shortened-frame" && message.Msg == NcCalcSize && message.WParam != IntPtr.Zero &&
            message.LParam != IntPtr.Zero && GetMenu(message.HWnd) != IntPtr.Zero)
        {
            // NCCALCSIZE_PARAMS starts with the proposed client RECT. Keep
            // USER32's menu allocation while reclaiming the ordinary caption.
            Rect first = Marshal.PtrToStructure<Rect>(message.LParam);
            first.Top -= GetSystemMetricsForDpi(4, GetDpiForWindow(message.HWnd));
            Marshal.StructureToPtr(first, message.LParam, false);
            message.Result = IntPtr.Zero;
        }
    }

    static int[] RectArray(Rect bounds) { return new [] { bounds.Left, bounds.Top, bounds.Right, bounds.Bottom }; }

    static int Hit(IntPtr window, int x, int y)
    {
        return SendMessageW(window, NcHitTest, IntPtr.Zero, new IntPtr((y << 16) | (x & 0xFFFF))).ToInt32();
    }

    public static Report Observe(string mode, string output)
    {
        using (var form = new CaptionMenuGeometry(mode))
        {
            IntPtr window = form.Handle;
            IntPtr menu = CreateMenu();
            if (menu == IntPtr.Zero) throw new InvalidOperationException("Could not create the scoped native menu.");
            try
            {
                foreach (string title in new [] { "&File", "&Edit", "&View", "&Go", "&Help" })
                {
                    IntPtr popup = CreatePopupMenu();
                    if (popup == IntPtr.Zero || !AppendMenuW(popup, 0, new UIntPtr(1), "Example command") ||
                        !AppendMenuW(menu, 0x10, new UIntPtr(unchecked((ulong)popup.ToInt64())), title))
                        throw new InvalidOperationException("Could not populate the scoped native menu.");
                }
                if (!SetMenu(window, menu)) throw new InvalidOperationException("Could not attach the scoped native menu.");
                if (mode != "standard")
                {
                    var margins = new Margins { Top = 32 };
                    if (DwmExtendFrameIntoClientArea(window, ref margins) != 0)
                        throw new InvalidOperationException("DWM rejected the caption extension.");
                }
                form.Show();
                form.Activate();
                var deadline = DateTime.UtcNow.AddSeconds(3);
                do {
                    Application.DoEvents();
                    if (GetForegroundWindow() == window) break;
                    Thread.Sleep(20);
                } while (DateTime.UtcNow < deadline);
                if (GetForegroundWindow() != window || !GetWindowRect(window, out Rect frame) || DwmFlush() != 0)
                    throw new InvalidOperationException("The probe window never owned the visible foreground.");
                var report = new Report { Mode = mode, NativeMenuAttached = GetMenu(window) == menu,
                    Foreground = true, WindowBounds = RectArray(frame) };
                if (GetMenuItemRect(window, menu, 2, out Rect item) && item.Right > item.Left && item.Bottom > item.Top)
                {
                    report.MenuBounds = RectArray(item);
                    report.SystemMenuHit = Hit(window, (item.Left + item.Right) / 2, (item.Top + item.Bottom) / 2) == 5;
                }
                if (DwmGetWindowAttribute(window, 5, out Rect caption, Marshal.SizeOf<Rect>()) == 0 &&
                    caption.Right > caption.Left && caption.Bottom > caption.Top)
                {
                    int left = frame.Left + caption.Left;
                    int width = caption.Right - caption.Left;
                    int center = frame.Top + (caption.Top + caption.Bottom) / 2;
                    report.CaptionBounds = new [] { left, frame.Top + caption.Top, left + width, frame.Top + caption.Bottom };
                    // DWM may include a drag area inside the reported band.
                    // Sample the real hit codes across it instead of assuming thirds.
                    var targets = new SortedSet<int>();
                    for (int x = left; x < left + width; x += 3)
                        targets.Add(Hit(window, x, center));
                    report.CaptionHitTargets = new List<int>(targets).ToArray();
                    report.CaptionButtonsHit = targets.Contains(8) && targets.Contains(9) && targets.Contains(20);
                    report.CaptionSameRow = report.MenuBounds != null && item.Top <= center && center < item.Bottom;
                }
                if (DwmGetWindowAttribute(window, 9, out Rect visibleFrame, Marshal.SizeOf<Rect>()) != 0)
                    throw new InvalidOperationException("DWM did not report the actual visible frame.");
                // Exclude the invisible resize margins where another window is visible.
                using (var image = new Bitmap(visibleFrame.Right - visibleFrame.Left,
                    visibleFrame.Bottom - visibleFrame.Top, PixelFormat.Format24bppRgb))
                {
                    using (var graphics = Graphics.FromImage(image))
                        graphics.CopyFromScreen(visibleFrame.Left, visibleFrame.Top, 0, 0, image.Size);
                    if (GetForegroundWindow() != window)
                        throw new InvalidOperationException("The probe lost the foreground during capture.");
                    using (var png = new FileStream(output, FileMode.CreateNew, FileAccess.Write, FileShare.None))
                        image.Save(png, ImageFormat.Png);
                }
                return report;
            }
            finally { if (SetMenu(window, IntPtr.Zero)) DestroyMenu(menu); }
        }
    }
}
'@

$reports = foreach ($mode in @('standard', 'no-caption', 'shortened-frame')) {
    [CaptionMenuGeometry]::Observe($mode, (Join-Path $Output "$mode.png"))
}
$reports | ConvertTo-Json -Depth 5 | Set-Content (Join-Path $Output 'geometry.json')
$standard = $reports | Where-Object Mode -eq 'standard'
if (-not ($standard.NativeMenuAttached -and $standard.SystemMenuHit -and $standard.CaptionButtonsHit)) {
    throw 'The standard native window did not establish the control measurement.'
}
