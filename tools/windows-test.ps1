# Uses the app from the outside on real Windows: clipboard, drag in, drag out, always on top, opacity.
param([string]$App, [string]$Media, [string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms, System.Drawing @'
using System; using System.Collections.Generic; using System.Drawing; using System.IO; using System.Runtime.InteropServices; using System.Threading; using System.Windows.Forms;
public static class W {
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);
  [DllImport("user32.dll")] public static extern int GetWindowLong(IntPtr h, int i);
  [DllImport("user32.dll")] public static extern bool GetLayeredWindowAttributes(IntPtr h, out uint key, out byte alpha, out uint flags);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  public static void Down() { mouse_event(2, 0, 0, 0, UIntPtr.Zero); }
  public static void Up() { mouse_event(4, 0, 0, 0, UIntPtr.Zero); }
  public static void Move(int x, int y) { mouse_event(0x8001, x * 65536 / Screen.PrimaryScreen.Bounds.Width + 1, y * 65536 / Screen.PrimaryScreen.Bounds.Height + 1, 0, UIntPtr.Zero); }
  public static void Drag(int x0, int y0, int x1, int y1) {
    Move(x0, y0); Thread.Sleep(400); Down(); Thread.Sleep(200);
    for (int i = 1; i <= 25; i++) { Move(x0 + (x1 - x0) * i / 25, y0 + (y1 - y0) * i / 25); Thread.Sleep(40); }
    // a hand waits for the other program to show that it will take it
    for (int i = 0; i < 40; i++) { Move(x1 + i % 2, y1); Thread.Sleep(50); } Up(); Thread.Sleep(1500);
  }
}
public class Other : Form {
  public string Seen = "";
  public List<string> Got = new List<string>(); public List<string> Kinds = new List<string>(); string[] give;
  public Other(string[] files) {
    give = files; Text = "Other program"; StartPosition = FormStartPosition.Manual; Location = new Point(10, 10); Size = new Size(240, 240); TopMost = true; AllowDrop = true;
    MouseDown += (s, e) => { var d = new DataObject(); d.SetData(DataFormats.FileDrop, give); DoDragDrop(d, DragDropEffects.Copy); };
    DragEnter += (s, e) => { Seen = string.Join(", ", e.Data.GetFormats()) + " / " + e.AllowedEffect; if (e.Data.GetDataPresent(DataFormats.FileDrop)) e.Effect = DragDropEffects.Copy; };
    DragDrop += (s, e) => { Got.AddRange((string[])e.Data.GetData(DataFormats.FileDrop)); Kinds.AddRange(e.Data.GetFormats()); };
  }
  public void Run(ThreadStart work) {
    Shown += (s, e) => { var t = new Thread(() => { try { work(); } finally { BeginInvoke((Action)Close); } }); t.Start(); };
    Application.Run(this);
  }
}
public static class Go {
  public static void Drags(Other f, IntPtr app, string shots) {
    f.Run(() => {
      Thread.Sleep(800); Shot(shots + "/drag-0.png");
      W.Drag(130, 150, 700, 400); Thread.Sleep(1500); Shot(shots + "/drag-1-in.png");
      W.Drag(700, 400, 130, 150); Shot(shots + "/drag-2-out.png");
    });
  }
  public static void Shot(string to) {
    var b = Screen.PrimaryScreen.Bounds;
    using (var i = new Bitmap(b.Width, b.Height)) { using (var g = Graphics.FromImage(i)) g.CopyFromScreen(0, 0, 0, 0, b.Size); i.Save(to); }
  }
}
'@
[W]::SetProcessDPIAware() | Out-Null
New-Item -ItemType Directory -Force $Out | Out-Null
$script:bad = 0
function Expect($ok, $what) { if ($ok) { "ok      $what" } else { $script:bad++; "FAILED  $what" } }

# 1. the app drives itself
$env:REFERENCE_DATA = "$Out\data1"
$files = Get-ChildItem $Media -File | ForEach-Object { '"' + $_.FullName + '"' }
$p = Start-Process $App -ArgumentList (@('--check', "`"$Out\check`"") + $files) -PassThru
if (-not $p.WaitForExit(280000)) { $p.Kill(); Expect $false 'the check finished' }
Get-Content "$Out\check\report.txt" -ErrorAction SilentlyContinue
Get-Content "$Out\data1\log.txt" -ErrorAction SilentlyContinue | Select-String 'graphics|ERROR|panick' | Select-Object -First 20
Expect ($p.ExitCode -eq 0) "the app's own check (exit $($p.ExitCode))"

# 2. what another program sees on the clipboard after the app is closed: an SVG was the last thing copied
$d = [Windows.Forms.Clipboard]::GetDataObject()
$kinds = $d.GetFormats(); "clipboard: $($kinds -join ', ')"
Expect ($kinds -contains 'image/svg+xml') 'SVG for Illustrator and Figma'
Expect ($kinds -contains 'Portable Document Format') 'PDF for Illustrator and Photoshop'
Expect ($kinds -contains 'FileDrop') 'the file itself'
$text = $d.GetData('UnicodeText'); Expect ($text -like '*<svg*') 'SVG code as text'
Expect (-not ($kinds -contains 'Bitmap' -or $kinds -contains 'PNG')) 'no pixels that a program could pick instead'
$pdf = $d.GetData('Portable Document Format'); if ($pdf) { $b = New-Object byte[] 4; $pdf.Read($b, 0, 4) | Out-Null; Expect ([Text.Encoding]::ASCII.GetString($b) -eq '%PDF') 'the PDF is a PDF' }

# 3. dragging in and out, on top, see-through
$env:REFERENCE_DATA = "$Out\data2"; New-Item -ItemType Directory -Force $env:REFERENCE_DATA | Out-Null
'{"opacity":0.6,"on_top":true}' | Set-Content -Encoding ascii "$env:REFERENCE_DATA\settings.json"
$p = Start-Process $App -PassThru
Start-Sleep 6; $p.Refresh(); $h = $p.MainWindowHandle
[W]::SetWindowPos($h, [IntPtr]::Zero, 300, 60, 700, 600, 0x14) | Out-Null
$ex = [W]::GetWindowLong($h, -20); $key = [uint32]0; $alpha = [byte]0; $flags = [uint32]0
[W]::GetLayeredWindowAttributes($h, [ref]$key, [ref]$alpha, [ref]$flags) | Out-Null
Expect (($ex -band 8) -ne 0) 'always on top'
Expect ($alpha -eq 153) "see-through (alpha $alpha of 255)"
$svg = (Get-ChildItem $Media -Filter *.svg)[0].FullName
$form = New-Object Other(, [string[]]@($svg))
[Go]::Drags($form, $h, $Out)
$log = Get-Content "$env:REFERENCE_DATA\log.txt" -Raw
Expect ($log -match 'added 1 items') 'a file dragged in from another program'
$log -split "`n" | Select-Object -Last 12
"last thing dragged over the other program: $($form.Seen)"
"dragged out: $($form.Got -join ', ') as $($form.Kinds -join ', ')"
Expect ($form.Got.Count -eq 1 -and (Test-Path $form.Got[0]) -and $form.Got[0].EndsWith('.svg') -and ((Get-FileHash $form.Got[0]).Hash -eq (Get-FileHash $svg).Hash)) 'the same SVG file dragged out to another program'
$p.CloseMainWindow() | Out-Null
Expect ($p.WaitForExit(8000)) 'closes when asked'
if (-not $p.HasExited) { $p.Kill() }
if ($script:bad) { "$($script:bad) failed"; exit 1 }
'All good'
