# Builds the animated setup: target\installer\nightline-setup-<version>.exe
# A release also needs a copy of it named nightrust-setup-<version>.exe: NightRust 3.3.1 and older
# only update from a file with that name.
# -SkipApp packs the app already built. -Target builds in another folder than target, for when the
# app in target\release is running.
param([switch]$SkipApp, [string]$Target)
# cargo reports progress as errors, so exit codes are checked instead.
$root = Split-Path $PSScriptRoot
if (-not $Target) { $Target = "$root\target" }
$Target = [IO.Path]::GetFullPath($Target)
# Neither program must carry the name of the user folder it was built from.
$env:CARGO_ENCODED_RUSTFLAGS = @("--remap-path-prefix=$env:USERPROFILE=~", "--remap-path-prefix=$root=nightrust") -join [char]0x1f
function Check($what) { if ($LASTEXITCODE -ne 0) { throw "$what failed" } }

if (-not $SkipApp) {
    cargo build --release --manifest-path "$root\Cargo.toml" --target-dir $Target; Check "Building NightRust"
    # The version written in Blood is installed beside it, and the settings switch between them.
    $blood = "$root\target\blood-app\release"
    & "$root\blood\package.ps1" -Out $blood
    Copy-Item "$blood\nightrust.exe" "$Target\release\nightrust-blood.exe" -Force
}
$version = (Select-String '^version = "(.+)"' "$root\Cargo.toml" | Select-Object -First 1).Matches[0].Groups[1].Value
if (-not (Select-String -SimpleMatch "version: `"$version`"" "$root\blood\package.blood")) { throw "blood\package.blood does not say version $version" }

$iscc = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $iscc) { throw "Inno Setup 6 is needed: winget install JRSoftware.InnoSetup" }
$log = & $iscc "/DBin=$Target\release" "$PSScriptRoot\nightrust.iss"; Check "Inno Setup"
# The progress ring counts files as they are installed.
$env:SETUP_FILES = @($log | Select-String '^\s*Compressing:').Count
"Packed $env:SETUP_FILES files"

cargo build --release --manifest-path "$PSScriptRoot\setup\Cargo.toml" --target-dir "$root\target\setup"; Check "Building the setup"
$out = "$root\target\installer\nightline-setup-$version.exe"
Copy-Item "$root\target\setup\release\nightrust-setup.exe" $out -Force
"Made $out"
