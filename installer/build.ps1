# Builds the animated setup: target\installer\nightrust-setup-<version>.exe
# -SkipApp packs the app already in target\release.
param([switch]$SkipApp)
# cargo reports progress as errors, so exit codes are checked instead.
$root = Split-Path $PSScriptRoot
function Check($what) { if ($LASTEXITCODE -ne 0) { throw "$what failed" } }

if (-not $SkipApp) { cargo build --release --manifest-path "$root\Cargo.toml"; Check "Building NightRust" }

$iscc = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 is needed: winget install JRSoftware.InnoSetup" }
$log = & $iscc "$PSScriptRoot\nightrust.iss"; Check "Inno Setup"
# The progress ring counts files as they are installed.
$env:SETUP_FILES = @($log | Select-String '^\s*Compressing:').Count
"Packed $env:SETUP_FILES files"

cargo build --release --manifest-path "$PSScriptRoot\setup\Cargo.toml" --target-dir "$root\target\setup"; Check "Building the setup"
$version = (Select-String '^version = "(.+)"' "$root\Cargo.toml" | Select-Object -First 1).Matches[0].Groups[1].Value
$out = "$root\target\installer\nightrust-setup-$version.exe"
Copy-Item "$root\target\setup\release\nightrust-setup.exe" $out -Force
"Made $out"
