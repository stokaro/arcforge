# Supply one physical file through the Windows shell drag format on the capture desktop.
param(
    [Parameter(Mandatory)][string]$Source,
    [Parameter(Mandatory)][string]$StatusFile
)

$ErrorActionPreference = 'Stop'
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    -not [Environment]::UserInteractive) {
    throw 'The file drag source requires an isolated, interactive hosted desktop.'
}
if (-not [IO.File]::Exists($Source) -or [IO.File]::Exists($StatusFile)) {
    throw 'Pass a fixture file and a new drag status path.'
}

Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @'
using System;
using System.Drawing;
using System.IO;
using System.Windows.Forms;

public static class ArcForgeDragFixture
{
    public static void Run(string file, string status)
    {
        Application.EnableVisualStyles();
        using (var form = new Form())
        using (var label = new Label())
        {
            form.Text = "ArcForge file drag fixture";
            form.StartPosition = FormStartPosition.Manual;
            form.Location = new Point(32, 180);
            form.ClientSize = new Size(220, 82);
            form.FormBorderStyle = FormBorderStyle.FixedToolWindow;
            form.ShowInTaskbar = false;
            form.TopMost = true;
            label.Text = Path.GetFileName(file);
            label.TextAlign = ContentAlignment.MiddleCenter;
            label.Dock = DockStyle.Fill;
            form.Controls.Add(label);

            // The top-level window can exist before its child accepts mouse
            // input. Signal both steps on the thread that runs DoDragDrop.
            form.Shown += (sender, args) =>
                File.AppendAllText(status, "shown" + Environment.NewLine);
            bool pointed = false;
            label.MouseMove += (sender, args) =>
            {
                if (pointed || args.Button != MouseButtons.None)
                    return;
                pointed = true;
                File.AppendAllText(status, "over-label" + Environment.NewLine);
            };
            bool copied = false;
            label.GiveFeedback += (sender, args) =>
            {
                if (!copied && args.Effect == DragDropEffects.Copy)
                {
                    copied = true;
                    File.AppendAllText(status, "accepted-copy" + Environment.NewLine);
                }
            };
            label.MouseDown += (sender, args) =>
            {
                if (args.Button != MouseButtons.Left)
                    return;
                string second = Environment.GetEnvironmentVariable("ARCFORGE_FIXTURE_SECOND_ZIP");
                string[] files = String.IsNullOrEmpty(second) ? new[] { file } : new[] { file, second };
                var data = new DataObject(DataFormats.FileDrop, files);
                File.AppendAllText(status, "began" + Environment.NewLine);
                var result = label.DoDragDrop(data, DragDropEffects.Copy);
                File.AppendAllText(status, "ended-" + result.ToString().ToLowerInvariant() + Environment.NewLine);
                form.Close();
            };
            Application.Run(form);
        }
    }
}
'@
[ArcForgeDragFixture]::Run($Source, $StatusFile)
