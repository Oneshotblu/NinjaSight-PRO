# Builds the release and the distribution packages into .\dist
# The program's version (from Cargo.toml) follows each file name:
#   NinjaSightPro-Setup-<version>.exe     installer (per user, no admin rights; the program
#                                         opens its install wizard when its file name contains "setup")
#   NinjaSightPro-<version>-Portable.zip  NinjaSightPro-<version>.exe + portable.txt + documentation
#   README.md, SHORTCUTS.md, CHANGELOG.md, LICENSE
#                                         documentation and licence
# The installed copy keeps the fixed name NinjaSightPro.exe, so file associations and
# right-click menus stay valid from one version to the next.
$ErrorActionPreference = 'Stop'
Set-Location $PSScriptRoot

$version = (Select-String -Path 'Cargo.toml' -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not $version) { throw 'version not found in Cargo.toml' }

# The Explorer thumbnail provider (thumbs\) is built first: build.rs embeds its DLL in the program.
cargo build --release --manifest-path thumbs\Cargo.toml
if ($LASTEXITCODE -ne 0) { throw 'thumbs build failed' }

cargo build --release
if ($LASTEXITCODE -ne 0) { throw 'cargo build failed' }
$exe = Join-Path $PSScriptRoot 'target\release\ninjasight-pro.exe'

# End-to-end self-test of the release program before packaging.
$test = Join-Path $env:TEMP 'ninjasight-release-selftest'
$out = & $exe --selftest $test | Out-String
Remove-Item $test -Recurse -Force -ErrorAction SilentlyContinue
if ($out -notmatch ' 0 failed') { Write-Output $out; throw 'self-test failed' }
($out -split "`n" | Select-String 'passed').Line
# Interface test with simulated mouse input (draw, undo/redo, Done prompt, rotation undo).
$ui = & $exe --uitest (Join-Path $env:TEMP 'ninjasight-release-uitest') | Out-String
if ($ui -notmatch ' 0 failed') { Write-Output $ui; throw 'interface test failed' }
($ui -split "`n" | Select-String 'passed').Line

$dist = Join-Path $PSScriptRoot 'dist'
Remove-Item $dist -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $dist | Out-Null
Copy-Item $exe (Join-Path $dist "NinjaSightPro-Setup-$version.exe")
Copy-Item 'README.md', 'SHORTCUTS.md', 'CHANGELOG.md', 'LICENSE' $dist

$portable = Join-Path $env:TEMP 'ninjasight-portable'
Remove-Item $portable -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory -Force $portable | Out-Null
Copy-Item $exe (Join-Path $portable "NinjaSightPro-$version.exe")
Copy-Item 'README.md', 'SHORTCUTS.md', 'CHANGELOG.md', 'LICENSE' $portable
Set-Content -Path (Join-Path $portable 'portable.txt') -Value 'Settings are stored next to the program in NinjaSight-data.' -Encoding ascii
Compress-Archive -Path (Join-Path $portable '*') -DestinationPath (Join-Path $dist "NinjaSightPro-$version-Portable.zip")
Remove-Item $portable -Recurse -Force

Get-ChildItem $dist | Select-Object Name, Length
