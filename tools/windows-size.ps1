# Makes the window small and large in every way a hand can, and right-clicks on it, on real Windows.
param([string]$App, [string]$Media, [string]$Out)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System; using System.Runtime.InteropServices; using System.Threading;
public static class S {
  [StructLayout(LayoutKind.Sequential)] public struct R { public int L, T, Right, B; }
  [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
  [DllImport("user32.dll")] static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] static extern void mouse_event(uint f, int x, int y, uint d, UIntPtr e);
  [DllImport("user32.dll")] static extern int GetSystemMetrics(int i);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr h, IntPtr a, int x, int y, int w, int t, uint f);
  [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out R r);
  [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr h, int how);
  [DllImport("user32.dll")] public static extern bool IsZoomed(IntPtr h);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr h);
  public static R Rect(IntPtr h) { R r; GetWindowRect(h, out r); return r; }
  public static string Text(IntPtr h) { var r = Rect(h); return r.L + "," + r.T + " " + (r.Right - r.L) + "x" + (r.B - r.T) + (IsZoomed(h) ? " maximized" : ""); }
  public static void Move(int x, int y) { mouse_event(0x8001, x * 65536 / GetSystemMetrics(0) + 1, y * 65536 / GetSystemMetrics(1) + 1, 0, UIntPtr.Zero); }
  public static void Button(uint f) { mouse_event(f, 0, 0, 0, UIntPtr.Zero); }
  // another program, or Windows itself, sets the size
  public static void Sizes(IntPtr h, int seconds) {
    var r = new Random(7); var end = DateTime.Now.AddSeconds(seconds);
    while (DateTime.Now < end) { SetWindowPos(h, IntPtr.Zero, 0, 0, r.Next(3) == 0 ? 1 : r.Next(1, 1000), r.Next(3) == 0 ? 1 : r.Next(1, 740), 0x16); Thread.Sleep(r.Next(1, 40)); }
  }
  // the corner is dragged in and out, as a hand does it
  public static void Corner(IntPtr h, int times) {
    for (int n = 0; n < times; n++) {
      SetWindowPos(h, IntPtr.Zero, 20, 20, 900, 640, 0x14); Thread.Sleep(300);
      var r = Rect(h); int x = r.Right - 3, y = r.B - 3; Move(x, y); Thread.Sleep(200); Button(2); Thread.Sleep(100);
      for (int i = 0; i <= 60; i++) { double k = Math.Sin(i / 60.0 * Math.PI * (n % 2 == 0 ? 0.5 : 2.5)); k = Math.Abs(k); Move((int)(x - k * 870), (int)(y - k * 625)); Thread.Sleep(12); }
      Thread.Sleep(200); Button(4); Thread.Sleep(200);
    }
  }
  // the right button, with a hand that moves `by` before it lets go
  public static void Right(int x, int y, int by) {
    // slow enough for a computer without a graphics card to see each step
    Move(x, y); Thread.Sleep(500); Button(8); Thread.Sleep(300);
    for (int i = 1; i <= 6; i++) { Move(x + by * i / 6, y); Thread.Sleep(150); }
    Thread.Sleep(300); Button(16); Thread.Sleep(700);
  }
}
'@
[S]::SetProcessDPIAware() | Out-Null
New-Item -ItemType Directory -Force $Out | Out-Null
$script:bad = 0
function Expect($ok, $what) { if ($ok) { "ok      $what" } else { $script:bad++; "FAILED  $what" } }
function Begin($name, $some) {
  $env:REFERENCE_DATA = "$Out\$name"; New-Item -ItemType Directory -Force $env:REFERENCE_DATA | Out-Null
  $files = Get-ChildItem $Media -File | Group-Object Extension | ForEach-Object { $_.Group | Select-Object -First $some } | ForEach-Object { '"' + $_.FullName + '"' }
  $script:p = Start-Process $App -ArgumentList $files -PassThru
  $null = $script:p.Handle; Start-Sleep 7; $script:p.Refresh(); $script:h = $script:p.MainWindowHandle
}
function Alive($what) {
  Start-Sleep 1
  $alive = -not $script:p.HasExited; Expect $alive $what
  if (-not $alive) { "  it stopped with $($script:p.ExitCode)" }
  Get-Content "$env:REFERENCE_DATA\log.txt" | Select-String 'ERROR|panick' -Context 0, 40 | Select-Object -First 2
}
function Shot($name) {
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $i = New-Object Drawing.Bitmap $b.Width, $b.Height; $g = [Drawing.Graphics]::FromImage($i)
  $g.CopyFromScreen(0, 0, 0, 0, $b.Size); $i.Save("$Out\$name.png"); $g.Dispose(); $i.Dispose()
}
function Finish { if (-not $script:p.HasExited) { $script:p.Kill(); $script:p.WaitForExit() } }

foreach ($some in 3, 1000) {
  Begin "sizes$some" $some; [S]::Sizes($h, 20); Alive "the window goes through hundreds of sizes, $some of each kind"; Finish
  Begin "corner$some" $some; [S]::Corner($h, 10); "at the end $([S]::Text($h))"; Alive "the corner is dragged in and out, $some of each kind"; Finish
}

Begin 'right' 1
[S]::SetWindowPos($h, [IntPtr]::Zero, 100, 60, 700, 500, 0x14) | Out-Null; [S]::SetForegroundWindow($h) | Out-Null; Start-Sleep 1
foreach ($by in 0, 6, 60) {
  $before = [S]::Rect($h); [S]::Right(780, 540, $by); $after = [S]::Rect($h)
  "right button in a window, moved by ${by}: $($before.L),$($before.T) to $([S]::Text($h))"
  $far = if ($by -gt 10) { $by } else { 0 }
  Expect ([Math]::Abs($after.L - $before.L - $far) -le 1 -and $after.T -eq $before.T) "the window moves by $far"
  Expect (($after.Right - $after.L) -eq 700 -and ($after.B - $after.T) -eq 500) 'and keeps its size'
  [S]::Move(300, 100); [S]::Button(2); [S]::Button(4); Start-Sleep 1
}
[S]::ShowWindow($h, 3) | Out-Null; Start-Sleep 2
foreach ($by in 0, 6, 200) {
  $before = [S]::Text($h); [S]::Right(500, 690, $by); $after = [S]::Text($h)
  "right button while maximized, moved by ${by}: $before to $after"
  Expect ($before -eq $after) 'a maximized window stays as it is'
  [S]::Move(300, 100); [S]::Button(2); [S]::Button(4); Start-Sleep 1
}
[S]::Right(500, 690, 0); Shot 'right'; Alive 'after the right button'; Finish

if ($script:bad) { "$($script:bad) failed"; exit 1 }
'All good'
