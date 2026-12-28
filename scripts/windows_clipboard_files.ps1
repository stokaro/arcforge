# File clipboard probes shared by both Windows desktop replays.
Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class ArcForgeClipboardFiles
{
    [DllImport("user32.dll", SetLastError = true)] static extern bool OpenClipboard(IntPtr owner);
    [DllImport("user32.dll")] static extern bool CloseClipboard();
    [DllImport("user32.dll")] static extern bool EmptyClipboard();
    [DllImport("user32.dll")] static extern bool IsClipboardFormatAvailable(uint format);
    [DllImport("user32.dll")] static extern IntPtr GetClipboardData(uint format);
    [DllImport("shell32.dll", CharSet = CharSet.Unicode)] static extern uint DragQueryFile(IntPtr drop, uint index, StringBuilder file, uint size);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern uint RegisterClipboardFormat(string name);
    [DllImport("user32.dll")] static extern uint EnumClipboardFormats(uint format);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] static extern int GetClipboardFormatName(uint format, StringBuilder name, int size);

    static bool Open()
    {
        for (int attempt = 0; attempt < 50; attempt++)
        {
            if (OpenClipboard(IntPtr.Zero)) return true;
            System.Threading.Thread.Sleep(20);
        }
        return false;
    }

    // The files of CF_HDROP, empty when there are none.
    public static string[] Files()
    {
        if (!Open()) return null;
        try
        {
            if (!IsClipboardFormatAvailable(15)) return new string[0];
            IntPtr drop = GetClipboardData(15);
            if (drop == IntPtr.Zero) return new string[0];
            uint count = DragQueryFile(drop, 0xFFFFFFFF, null, 0);
            var files = new List<string>();
            for (uint index = 0; index < count; index++)
            {
                var file = new StringBuilder(32768);
                DragQueryFile(drop, index, file, (uint)file.Capacity);
                files.Add(file.ToString());
            }
            return files.ToArray();
        }
        finally { CloseClipboard(); }
    }

    // Whether the clipboard holds the format that keeps an item out of the
    // clipboard history.
    public static bool ExcludedFromHistory()
    {
        uint format = RegisterClipboardFormat("CanIncludeInClipboardHistory");
        if (!Open()) return false;
        try { return IsClipboardFormatAvailable(format); }
        finally { CloseClipboard(); }
    }

    // The formats on the clipboard, by name where they have one.
    public static string[] Formats()
    {
        if (!Open()) return null;
        try
        {
            var names = new List<string>();
            for (uint format = EnumClipboardFormats(0); format != 0; format = EnumClipboardFormats(format))
            {
                var name = new StringBuilder(256);
                names.Add(GetClipboardFormatName(format, name, name.Capacity) > 0 ? name.ToString() : format.ToString());
            }
            return names.ToArray();
        }
        finally { CloseClipboard(); }
    }

    public static bool Clear()
    {
        if (!Open()) return false;
        try { return EmptyClipboard(); }
        finally { CloseClipboard(); }
    }
}
'@
