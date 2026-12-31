# Desktop probes must restore the incoming contrast setting in a finally block.
Add-Type -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Runtime.InteropServices;
public static class WorkspaceDisplay {
    [DllImport("user32.dll")]
    public static extern bool IsZoomed(IntPtr window);
    [StructLayout(LayoutKind.Sequential)]
    struct Contrast { public uint Size, Flags; public IntPtr Scheme; }
    [DllImport("user32.dll", SetLastError=true)]
    static extern bool SystemParametersInfo(uint action, uint size, ref Contrast state, uint update);
    [DllImport("user32.dll", SetLastError=true)]
    static extern bool SetWindowPos(IntPtr window, IntPtr order, int x, int y, int width, int height, uint flags);
    public static void Narrow(IntPtr hwnd) {
        if (!SetWindowPos(hwnd, IntPtr.Zero, 36, 36, 720, 570, 0x0014))
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }
    static Contrast Read() {
        var state = new Contrast { Size = (uint)Marshal.SizeOf<Contrast>() };
        if (!SystemParametersInfo(0x0042, state.Size, ref state, 0))
            throw new Win32Exception(Marshal.GetLastWin32Error());
        return state;
    }
    public static bool Enabled() { return (Read().Flags & 1u) != 0; }
    public static void Enable(bool on) {
        var state = Read();
        state.Flags = on ? state.Flags | 1u : state.Flags & ~1u;
        state.Scheme = IntPtr.Zero;
        if (!SystemParametersInfo(0x0043, state.Size, ref state, 3))
            throw new Win32Exception(Marshal.GetLastWin32Error());
    }
}
'@
