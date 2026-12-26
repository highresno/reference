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
  [DllImport("user32.dll")] static extern IntPtr WindowFromPoint(Point p);
  [DllImport("user32.dll")] static extern IntPtr GetAncestor(IntPtr h, uint f);
  [StructLayout(LayoutKind.Sequential)] struct CursorInfo { public int size, flags; public IntPtr handle; public Point at; }
  [DllImport("user32.dll")] static extern bool GetCursorInfo(ref CursorInfo i);
  [DllImport("user32.dll")] static extern IntPtr LoadCursor(IntPtr module, IntPtr id);
  // the pointer on the screen now: the number of the system's own, 0 for one a program drew, -1 for none
  public static int Cursor() {
    var i = new CursorInfo(); i.size = Marshal.SizeOf(typeof(CursorInfo)); if (!GetCursorInfo(ref i) || i.handle == IntPtr.Zero) return -1;
    for (int id = 32512; id <= 32651; id++) if (LoadCursor(IntPtr.Zero, (IntPtr)id) == i.handle) return id; return 0;
  }
  public static IntPtr At(int x, int y) { return GetAncestor(WindowFromPoint(new Point(x, y)), 2); }
  public static Color Pixel(int x, int y) {
    using (var i = new Bitmap(1, 1)) { using (var g = Graphics.FromImage(i)) g.CopyFromScreen(x, y, 0, 0, i.Size); return i.GetPixel(0, 0); }
  }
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

# 3. dragging in and out, on top
$env:REFERENCE_DATA = "$Out\data2"; New-Item -ItemType Directory -Force $env:REFERENCE_DATA | Out-Null
'{"opacity":0.6,"on_top":true}' | Set-Content -Encoding ascii "$env:REFERENCE_DATA\settings.json"
$p = Start-Process $App -PassThru
Start-Sleep 6; $p.Refresh(); $h = $p.MainWindowHandle
[W]::SetWindowPos($h, [IntPtr]::Zero, 300, 60, 700, 600, 0x14) | Out-Null
$ex = [W]::GetWindowLong($h, -20)
Expect (($ex -band 8) -ne 0) 'always on top'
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

# 4. see-through, over a window of one colour: the whole window, only the background, and nothing left but the bar
$back = New-Object Windows.Forms.Form -Property @{ FormBorderStyle = 'None'; StartPosition = 'Manual'; Location = '200,40'; Size = '800,680'; BackColor = 'Lime'; TopMost = $true }
$back.Show(); [Windows.Forms.Application]::DoEvents()
$red = "$Out\red.png"; $i = New-Object Drawing.Bitmap 800, 400; $g = [Drawing.Graphics]::FromImage($i); $g.Clear([Drawing.Color]::Red); $g.Dispose(); $i.Save($red); $i.Dispose()
# a window that does not answer for 5 seconds is replaced by a pale picture of itself: the backdrop has to go on
function Wait($s) { $t = [DateTime]::Now.AddSeconds($s); while ([DateTime]::Now -lt $t) { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 50 } }
function Look($name, $opacity, $only) {
  $env:REFERENCE_DATA = "$Out\$name"; New-Item -ItemType Directory -Force $env:REFERENCE_DATA | Out-Null
  "{`"opacity`":$opacity,`"background_only`":$only,`"on_top`":true}" | Set-Content -Encoding ascii "$env:REFERENCE_DATA\settings.json"
  [W]::Move(100, 700)
  Wait 1; $b = [W]::Pixel(600, 360); $u = [W]::At(600, 360)
  if ($u -ne $back.Handle -or $b.G -lt 250 -or $b.R -gt 4) { "in front of the backdrop: $b, window $u of $((Get-Process | Where-Object { $_.MainWindowHandle -eq $u }).ProcessName), the backdrop is $($back.Handle)"; $back.TopMost = $false; $back.TopMost = $true; $back.Refresh(); Wait 1; "now $([W]::Pixel(600, 360))" }
  $script:p = Start-Process $App -ArgumentList "`"$red`"" -PassThru
  Wait 7; $script:p.Refresh(); $script:h = $script:p.MainWindowHandle
  [W]::SetWindowPos($script:h, [IntPtr]::Zero, 300, 60, 600, 600, 0x14) | Out-Null
  Wait 2; [Go]::Shot("$Out\see-$name.png")
  $script:picture = [W]::Pixel(600, 360); $script:ground = [W]::Pixel(600, 600); $script:bar = [W]::Pixel(500, 75)
  "$name  picture $picture  background $ground  bar $bar"
}
function Done {
  # what was behind the app: if this is not the backdrop, the test is wrong and not the app
  $script:p.Kill(); $script:p.WaitForExit(); Wait 1; $u = [W]::At(600, 360)
  "  behind it $([W]::Pixel(600, 360)) $([W]::Pixel(600, 600)) $([W]::Pixel(500, 75)), window $u of $((Get-Process | Where-Object { $_.MainWindowHandle -eq $u }).ProcessName), the backdrop is $($back.Handle)"
}
function Near($a, $b) { [Math]::Abs($a - $b) -le 12 }
Look 'solid' 1 'false'
Expect ((Near $picture.R 255) -and $picture.G -lt 12 -and $ground.G -lt 60) 'solid at 100 %'
# the pointer just outside a corner of the picture, and on its side
[W]::Move(600, 360); Wait 1; [W]::Down(); Wait 0.2; [W]::Up(); Wait 1; $plain = [W]::Cursor()
$x = 600; while ($x -gt 310 -and [W]::Pixel($x, 330).R -gt 200) { $x-- }
$y = 360; while ($y -gt 90 -and [W]::Pixel(560, $y).R -gt 200) { $y-- }
[W]::Move($x - 9, $y - 9); Wait 1; $turn = [W]::Cursor(); [Go]::Shot("$Out\see-turn.png")
[W]::Move($x, 330); Wait 1; $side = [W]::Cursor()
"corner at $x, ${y}: pointer on the picture $plain, outside the corner $turn, on the side $side"
Expect ($plain -gt 0 -and $turn -eq 0 -and $side -eq 0) 'pointers of our own for turning and scaling'
Done
Look 'whole' 0.5 'false'
Expect ((Near $picture.R 128) -and (Near $picture.G 128) -and $ground.G -gt 120) 'the whole window at 50 %'
Done
Look 'background' 0.5 'true'
Expect ((Near $picture.R 255) -and $picture.G -lt 12 -and $ground.G -gt 120 -and $ground.G -lt 180) 'only the background at 50 %'
Done
Look 'background-gone' 0 'true'
Expect ((Near $picture.R 255) -and $picture.G -lt 12 -and $ground.G -gt 243) 'only the pictures at 0 %'
Done
Look 'gone' 0 'false'
Expect ($picture.R -lt 12 -and $picture.G -gt 243 -and $ground.G -gt 243 -and $bar.G -gt 243) 'nothing at 0 %'
Expect ([W]::At(600, 360) -eq $h -and [W]::At(500, 75) -eq $h) 'the pointer still meets the window at 0 %'
[W]::Move(500, 90); [W]::Move(500, 75); Start-Sleep 1; [Go]::Shot("$Out\see-gone-bar.png"); $bar = [W]::Pixel(420, 75); "bar $bar"
Expect ($bar.G -gt 200 -and $bar.G -lt 235) 'the bar comes back at 0 % when the pointer is there'
Done; $back.Close()

if ($script:bad) { "$($script:bad) failed"; exit 1 }
'All good'
