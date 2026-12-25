# Installs Reference with its update button. Paste this into PowerShell:
#
#   irm https://raw.githubusercontent.com/highresno/reference/experimental/tools/setup.ps1 | iex
#
# Everything goes to %LOCALAPPDATA%\ReferenceApp, without administrator rights: the code, what is built,
# and the app. Needs git and Rust. Can be run again at any time; settings and boards stay as they are.
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'
$Root = if ($env:REFERENCE_HOME) { $env:REFERENCE_HOME } else { Join-Path $env:LOCALAPPDATA 'ReferenceApp' }
$Repo = if ($env:REFERENCE_REPO) { $env:REFERENCE_REPO } else { 'https://github.com/highresno/reference' }
$Src = Join-Path $Root 'src'
$StateFile = Join-Path $Root 'state.json'
$Utf8 = New-Object System.Text.UTF8Encoding $false

function Must($what) { if ($LASTEXITCODE -ne 0) { throw "$what failed" } }

$missing = @('git', 'cargo') | Where-Object { -not (Get-Command $_ -ErrorAction SilentlyContinue) }
if ($missing) { throw "Missing on this computer: $($missing -join ', ')" }
if (Get-Process reference -ErrorAction SilentlyContinue | Where-Object { $_.Path -like "$Root*" }) { throw 'Close Reference first' }
New-Item -ItemType Directory -Force -Path $Root | Out-Null

$channel = 'experimental'
$state = $null
if (Test-Path $StateFile) {
  $state = Get-Content $StateFile -Raw | ConvertFrom-Json
  if ($state.installed.channel) { $channel = $state.installed.channel }
}
$branch = if ($channel -eq 'stable') { 'main' } else { 'experimental' }

Write-Host "Getting the code ($branch)"
if (-not (Test-Path (Join-Path $Src '.git'))) { git clone --quiet $Repo $Src; Must 'git clone' }
git -C $Src fetch --quiet origin $branch; Must 'git fetch'
git -C $Src checkout --quiet --force --detach FETCH_HEAD; Must 'git checkout'
$commit = (git -C $Src rev-parse HEAD).Trim()

$needs = [version]((Select-String -Path (Join-Path $Src 'Cargo.toml') -Pattern '^rust-version = "(.+)"').Matches[0].Groups[1].Value)
$has = [version]((rustc --version) -replace '^rustc (\d+\.\d+).*$', '$1')
if ($has -lt $needs) {
  Write-Host "Rust $has is too old, updating it"
  rustup update stable; Must 'rustup update'
}

Write-Host 'Building. The first time takes 5 to 15 minutes'
$env:CARGO_TARGET_DIR = Join-Path $Root 'target'
$env:REFERENCE_COMMIT = $commit
Push-Location $Src
try { cargo build --profile local --locked -p reference -p reference-launcher; Must 'The build' }
finally { Pop-Location; Remove-Item Env:CARGO_TARGET_DIR, Env:REFERENCE_COMMIT }

$tools = Join-Path $Root 'tools'
if (-not (Test-Path (Join-Path $tools 'ffmpeg.exe'))) {
  Write-Host 'Getting ffmpeg, for video'
  $zip = Join-Path $Root 'ffmpeg.zip'; $unpacked = Join-Path $Root 'ffmpeg'
  Invoke-WebRequest -UseBasicParsing 'https://github.com/BtbN/FFmpeg-Builds/releases/download/latest/ffmpeg-master-latest-win64-lgpl.zip' -OutFile $zip
  Expand-Archive $zip $unpacked -Force
  New-Item -ItemType Directory -Force -Path $tools | Out-Null
  Get-ChildItem $unpacked -Recurse -Filter LICENSE.txt | Select-Object -First 1 | Copy-Item -Destination (Join-Path $tools 'ffmpeg-LICENSE.txt')
  Get-ChildItem $unpacked -Recurse -Filter ffmpeg.exe | Select-Object -First 1 | Copy-Item -Destination $tools
  Remove-Item -Recurse -Force $zip, $unpacked
}

Write-Host 'Installing'
$built = Join-Path $Root 'target\local'
$current = Join-Path $Root 'app\current'
New-Item -ItemType Directory -Force -Path $current | Out-Null
Copy-Item (Join-Path $built 'reference.exe'), (Join-Path $built 'reference-launcher.exe') $current -Force
Copy-Item (Join-Path $built 'reference-launcher.exe') $Root -Force
[IO.File]::WriteAllText((Join-Path $current 'stage.json'), (@{ channel = $channel; commit = $commit; message = '' } | ConvertTo-Json), $Utf8)
$installed = [pscustomobject]@{ channel = $channel; commit = $commit }
if ($state) { $state.installed = $installed } else { $state = [pscustomobject]@{ installed = $installed; selected = $channel } }
[IO.File]::WriteAllText($StateFile, ($state | ConvertTo-Json -Depth 8), $Utf8)

if (-not $env:REFERENCE_HOME) {
  # boards open in the app when they are double-clicked
  Start-Process (Join-Path $current 'reference.exe') '--associate' -Wait
  $shell = New-Object -ComObject WScript.Shell
  foreach ($place in 'Programs', 'Desktop') {
    $link = $shell.CreateShortcut((Join-Path ([Environment]::GetFolderPath($place)) 'Reference.lnk'))
    $link.TargetPath = Join-Path $Root 'reference-launcher.exe'
    $link.WorkingDirectory = $Root
    $link.IconLocation = (Join-Path $current 'reference.exe') + ',0'
    $link.Description = 'Reference board'
    $link.Save()
  }
  Start-Process (Join-Path $Root 'reference-launcher.exe')
}
Write-Host 'Done. Start Reference from the Start menu or the desktop' -ForegroundColor Green
