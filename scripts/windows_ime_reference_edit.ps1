# A standard Windows edit for check_windows_ime.ps1, which sends the keys. UI
# Automation shows only confirmed text of such an edit, so a second field
# repeats the composition in progress. The script also records whether Windows
# gives an edit with ES_PASSWORD an input context.
param([Parameter(Mandatory)][string]$Report)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows -or $env:GITHUB_ACTIONS -ne 'true' -or
    $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or -not [Environment]::UserInteractive) {
    throw 'The reference edit requires a disposable interactive GitHub-hosted Windows desktop.'
}

Add-Type -AssemblyName System.Windows.Forms
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
using System.Text;

public static class ArcForgeInputContext
{
    const uint CompositionText = 0x0008;
    [DllImport("imm32.dll")] static extern int ImmGetCompositionStringW(IntPtr context, uint part, byte[] text, int size);

    public static string Composition(IntPtr hwnd)
    {
        IntPtr context = ImmGetContext(hwnd);
        if (context == IntPtr.Zero) return "";
        try
        {
            int size = ImmGetCompositionStringW(context, CompositionText, null, 0);
            if (size <= 0) return "";
            var text = new byte[size];
            size = ImmGetCompositionStringW(context, CompositionText, text, size);
            return size <= 0 ? "" : Encoding.Unicode.GetString(text, 0, size);
        }
        finally { ImmReleaseContext(hwnd, context); }
    }

    [DllImport("imm32.dll")] static extern IntPtr ImmGetContext(IntPtr hwnd);
    [DllImport("imm32.dll")] static extern bool ImmReleaseContext(IntPtr hwnd, IntPtr context);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    static extern IntPtr CreateWindowExW(uint extended, string name, string text, uint style, int x, int y, int width,
        int height, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr data);

    // A child edit made by Win32 alone, without what Windows Forms adds.
    public static IntPtr Edit(IntPtr parent, uint style, int y)
    {
        return CreateWindowExW(0, "EDIT", "", 0x50810080 | style, 24, y, 460, 26, parent, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
    }

    [DllImport("user32.dll")] static extern IntPtr SendMessageW(IntPtr hwnd, uint message, IntPtr wparam, IntPtr lparam);

    // EM_SETPASSWORDCHAR: 0 shows the text, as a "Show password" box does.
    public static void Mask(IntPtr hwnd, int character) { SendMessageW(hwnd, 0x00CC, new IntPtr(character), IntPtr.Zero); }

    public static bool Has(IntPtr hwnd)
    {
        IntPtr context = ImmGetContext(hwnd);
        if (context == IntPtr.Zero) return false;
        ImmReleaseContext(hwnd, context);
        return true;
    }
}
'@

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
    $shown = [System.Windows.Forms.TextBox]::new()
    $shown.AccessibleName = 'Composition'
    $shown.ReadOnly = $true
    $shown.TabStop = $false
    $shown.Left = 24
    $shown.Top = 170
    $shown.Width = 460
    $form.Controls.Add($shown)
    $timer = [System.Windows.Forms.Timer]::new()
    $timer.Interval = 50
    $timer.add_Tick({
        $composition = [ArcForgeInputContext]::Composition($edit.Handle)
        if ($shown.Text -cne $composition) { $shown.Text = $composition }
    })
    $timer.Start()
    $form.ActiveControl = $edit
    $form.add_Shown({
        $plain = [ArcForgeInputContext]::Edit($form.Handle, 0, 80)
        $password = [ArcForgeInputContext]::Edit($form.Handle, 0x20, 120)
        $contexts = [ordered]@{
            plain_edit_created = $plain -ne [IntPtr]::Zero
            plain_edit_has_input_context = [ArcForgeInputContext]::Has($plain)
            password_edit_created = $password -ne [IntPtr]::Zero
            password_edit_has_input_context = [ArcForgeInputContext]::Has($password)
        }
        [ArcForgeInputContext]::Mask($password, 0)
        $contexts.password_shown_has_input_context = [ArcForgeInputContext]::Has($password)
        [ArcForgeInputContext]::Mask($password, 0x25CF)
        $contexts.password_hidden_again_has_input_context = [ArcForgeInputContext]::Has($password)
        $contexts | ConvertTo-Json | Set-Content -LiteralPath $Report -Encoding utf8
    })
    [System.Windows.Forms.Application]::Run($form)
} finally {
    $form.Dispose()
}
