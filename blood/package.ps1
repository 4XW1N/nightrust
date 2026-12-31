# Builds the Windows program from Blood: nightrust.exe with its icon, version, manifest and no console window,
# with WebView2Loader.dll and the ad blocker (uBlock Origin Lite, unmodified, GPL-3.0) beside it.
# Needs blood on the PATH and Visual Studio's libraries in LIB. -Out is the folder the program goes to.
param([string]$Out)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot
if (-not $Out) { $Out = "$root\target\release" }
$Out = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Out)
if (-not (Get-Command blood -ErrorAction SilentlyContinue)) { throw "blood is not on the PATH" }

# The version is written in two places, and updates compare the second one.
$version = [regex]::Match([IO.File]::ReadAllText("$PSScriptRoot\package.blood"), 'version: "(\d+\.\d+\.\d+)"').Groups[1].Value
if (-not $version) { throw "package.blood has no version" }
if (-not [IO.File]::ReadAllText("$PSScriptRoot\update.blood").Contains("`"$version`"")) { throw "update.blood does not say version $version" }

New-Item -ItemType Directory -Force $Out | Out-Null
$exe = "$Out\nightrust.exe"

# Microsoft's small C runtime goes into the program. Otherwise it would need VCRUNTIME140.dll, which a fresh Windows
# does not have. Blood always asks for vcruntime.lib, so a folder searched first offers the built-in one by that name.
$static = $env:LIB -split ';' | Where-Object { $_ -and (Test-Path "$_\libvcruntime.lib") } | Select-Object -First 1
if (-not $static) { throw "LIB has no folder with libvcruntime.lib, from Visual Studio's C++ tools" }
$first = "$Out\link"
New-Item -ItemType Directory -Force $first | Out-Null
Copy-Item "$static\libvcruntime.lib" "$first\vcruntime.lib" -Force
$lib = $env:LIB
Push-Location $PSScriptRoot
try {
    $env:LIB = "$first;$lib"
    & blood build -o $exe --release
    if ($LASTEXITCODE -ne 0) { throw "building NightRust failed" }
} finally {
    $env:LIB = $lib
    Pop-Location
    Remove-Item -Recurse -Force $first
}
if ([Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($exe)) -match '(?i)vcruntime140\.dll') { throw "the program still needs VCRUNTIME140.dll" }

# The manifest: sharp on every screen, and Windows 10 or later. Blood cannot embed one itself.
$manifest = @'
<?xml version="1.0" encoding="UTF-8" standalone="yes"?>
<assembly xmlns="urn:schemas-microsoft-com:asm.v1" manifestVersion="1.0">
  <trustInfo xmlns="urn:schemas-microsoft-com:asm.v3"><security><requestedPrivileges>
    <requestedExecutionLevel level="asInvoker" uiAccess="false"/>
  </requestedPrivileges></security></trustInfo>
  <compatibility xmlns="urn:schemas-microsoft-com:compatibility.v1"><application>
    <supportedOS Id="{8e0f7a12-bfb3-4fe8-b9a5-48fd50a15a9a}"/>
  </application></compatibility>
  <application xmlns="urn:schemas-microsoft-com:asm.v3"><windowsSettings>
    <dpiAware xmlns="http://schemas.microsoft.com/SMI/2005/WindowsSettings">true/pm</dpiAware>
    <dpiAwareness xmlns="http://schemas.microsoft.com/SMI/2016/WindowsSettings">PerMonitorV2, PerMonitor</dpiAwareness>
  </windowsSettings></application>
</assembly>
'@
Add-Type -Namespace NightRust -Name Resources -MemberDefinition @'
[DllImport("kernel32", CharSet = CharSet.Unicode, SetLastError = true)] public static extern IntPtr BeginUpdateResource(string file, bool delete);
[DllImport("kernel32", SetLastError = true)] public static extern bool UpdateResource(IntPtr h, IntPtr type, IntPtr name, ushort language, byte[] data, uint size);
[DllImport("kernel32", SetLastError = true)] public static extern bool EndUpdateResource(IntPtr h, bool discard);
'@
$bytes = [Text.Encoding]::UTF8.GetBytes($manifest)
$h = [NightRust.Resources]::BeginUpdateResource($exe, $false)
# Kind 24 is a manifest, and number 1 the program's own.
if ($h -eq [IntPtr]::Zero -or -not [NightRust.Resources]::UpdateResource($h, [IntPtr]24, [IntPtr]1, 1033, $bytes, $bytes.Length) -or
    -not [NightRust.Resources]::EndUpdateResource($h, $false)) { throw "the manifest could not be added" }

# No console window. Set here and not in package.blood, where tests and tools would lose their text as well.
$b = [IO.File]::ReadAllBytes($exe)
$at = [BitConverter]::ToInt32($b, 0x3C) + 24 + 68
if ([BitConverter]::ToUInt16($b, $at) -ne 3) { throw "the program is not a console program as expected" }
$b[$at] = 2
[IO.File]::WriteAllBytes($exe, $b)

Copy-Item "$root\vendor\WebView2Loader.dll" $Out -Force
$blocker = "$Out\adblock"
if (Test-Path $blocker) { Remove-Item -Recurse -Force $blocker }
New-Item -ItemType Directory $blocker | Out-Null
# Windows' own tar also unpacks zip files.
& "$env:SystemRoot\System32\tar.exe" -xf "$root\vendor\uBOLite_2026.1223.54.edge.zip" -C $blocker
if ($LASTEXITCODE -ne 0) { throw "the ad blocker could not be unpacked" }
"Made $exe, version $version, $((Get-Item $exe).Length) bytes"
