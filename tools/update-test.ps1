# The whole way of the update button on real Windows, in a home and a repository of its own:
# install, update, a build that fails, a crash on launch, and well again.
param([string]$Work)
$ErrorActionPreference = 'Stop'
$origin = "$Work\origin"; $root = "$Work\home"
$env:REFERENCE_HOME = $root; $env:REFERENCE_REPO = $origin; $env:REFERENCE_DATA = "$Work\data"
New-Item -ItemType Directory -Force $Work | Out-Null
git clone --quiet . $origin
git -C $origin checkout --quiet -B experimental
git -C $origin config user.name test; git -C $origin config user.email test@example.com
$script:bad = 0
function Expect($ok, $what) { if ($ok) { "ok      $what" } else { $script:bad++; "FAILED  $what" } }
function State { Get-Content "$root\state.json" -Raw | ConvertFrom-Json }
function Commit($text) { git -C $origin commit --quiet --allow-empty -am $text; (git -C $origin rev-parse HEAD).Trim() }
function Within($seconds, [scriptblock]$what) {
  $until = (Get-Date).AddSeconds($seconds)
  while ((Get-Date) -lt $until) { try { if (& $what) { return $true } } catch {}; Start-Sleep -Milliseconds 500 }
  $false
}
function App { Get-CimInstance Win32_Process -Filter "Name='reference.exe'" | Where-Object { $_.CommandLine -notlike '*--version*' } }
function Shot($name) {
  Add-Type -AssemblyName System.Windows.Forms, System.Drawing
  $b = [Windows.Forms.Screen]::PrimaryScreen.Bounds; $i = New-Object Drawing.Bitmap $b.Width, $b.Height
  [Drawing.Graphics]::FromImage($i).CopyFromScreen(0, 0, 0, 0, $b.Size); $i.Save("$Work\shots\$name.png")
}
New-Item -ItemType Directory -Force "$Work\shots" | Out-Null

Invoke-Expression (Get-Content tools\setup.ps1 -Raw)
$first = (State).installed.commit
Expect ($first -eq (git -C $origin rev-parse HEAD).Trim()) 'installed by the setup line'
Expect (Test-Path "$root\tools\ffmpeg.exe") 'ffmpeg is there'

# a board to come back to
$svg = "$Work\a b.svg"; '<svg xmlns="http://www.w3.org/2000/svg" width="80" height="80"><circle cx="40" cy="40" r="40" fill="#f60"/></svg>' | Set-Content -Encoding ascii $svg
Start-Process "$root\app\current\reference.exe" -ArgumentList '--check', "`"$Work\check it`"", "`"$svg`"" -Wait
$board = (Get-ChildItem "$Work\check it" -Recurse -Filter *.refboard | Select-Object -First 1).FullName
Expect ([bool]$board) 'a board was made'

$s = State; $s | Add-Member auto_update $true -Force
[IO.File]::WriteAllText("$root\state.json", ($s | ConvertTo-Json -Depth 8))
Start-Process "$root\reference-launcher.exe" -ArgumentList "`"$board`""
Expect (Within 40 { Test-Path "$root\health\$first" }) 'it opens and is well'
Shot '1-open'

$second = Commit 'A new version'
$began = Get-Date
Expect (Within 900 { (State).installed.commit -eq $second -and (State).history.Count -eq 1 }) 'updates by itself'
"        after $([int]((Get-Date) - $began).TotalSeconds) s"
Expect ((App).CommandLine -like "*$board*") 'the same board is open again'
Expect ((State).previous.commit -eq $first) 'the version before is kept'
Shot '2-updated'

$main = "$origin\src\main.rs"; $code = [IO.File]::ReadAllText($main)
[IO.File]::WriteAllText($main, $code + "fn broken( {")
$third = Commit 'It does not build'
Expect (Within 600 { Select-String -Path "$env:REFERENCE_DATA\Reference Experimental\log.txt" -Pattern "$third does not build" -Quiet }) 'a build that fails is noticed'
Expect ((State).installed.commit -eq $second -and (App)) 'and the app stays as it was'
Start-Sleep 2; Shot '3-build-failed'

[IO.File]::WriteAllText($main, $code.Replace('    let prefs = prefs::Prefs::load();', "    panic!(`"made to crash`");`n    #[allow(unreachable_code)]`n    let prefs = prefs::Prefs::load();"))
$fourth = Commit 'It crashes'
Expect (Within 900 { (State).flagged -contains $fourth }) 'a crash on launch is noticed'
Expect (Within 30 { (State).installed.commit -eq $second -and (App).CommandLine -like "*$board*" }) 'the version before is back with the same board'
Start-Sleep 5; Shot '4-went-back'
Start-Sleep 25
Expect ((State).installed.commit -eq $second) 'the one that crashed is not put in again'

[IO.File]::WriteAllText($main, $code)
$fifth = Commit 'It works again'
Expect (Within 900 { (State).installed.commit -eq $fifth -and (State).history.Count -eq 2 }) 'the next one goes in'
Shot '5-well'
Get-Content "$root\logs\launcher.log"
App | ForEach-Object { (Get-Process -Id $_.ProcessId).CloseMainWindow() | Out-Null }
Expect (Within 15 { -not (App) }) 'closes when asked'
if ($script:bad) { "$($script:bad) failed"; Get-Content "$env:REFERENCE_DATA\Reference Experimental\log.txt" -Tail 40; exit 1 }
'All good'
