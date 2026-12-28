# Builds the Android app: target\mobile\nightrust-<version>.apk
# Needs the Android SDK (platform 35, build tools 35, NDK), a JDK, and the Rust Android targets.
# -Inspect makes nightrust-<version>-inspect.apk, whose web pages can be examined over USB. Not for release.
param([string]$Sdk = $(if ($env:ANDROID_HOME) { $env:ANDROID_HOME } else { "D:\android-sdk" }), [switch]$Inspect)
$root = Split-Path $PSScriptRoot
$out = "$root\target\mobile\apk"
function Check($what) { if ($LASTEXITCODE -ne 0) { throw "$what failed" } }

$ndk = (Get-ChildItem "$Sdk\ndk" -Directory | Sort-Object { [version]$_.Name } | Select-Object -Last 1).FullName
$llvm = "$ndk\toolchains\llvm\prebuilt\windows-x86_64\bin"
$tools = "$Sdk\build-tools\35.0.0"
$platform = "$Sdk\platforms\android-35\android.jar"
if (Test-Path $out) { Remove-Item $out -Recurse -Force }
New-Item -ItemType Directory -Force "$out\pack", "$out\classes" | Out-Null

# (Rust target, NDK compiler, folder in the app)
$phones = @(
    @("aarch64-linux-android", "aarch64-linux-android26", "arm64-v8a"),
    @("armv7-linux-androideabi", "armv7a-linux-androideabi26", "armeabi-v7a"),
    @("x86_64-linux-android", "x86_64-linux-android26", "x86_64")
)
# The app must not carry the name of the user folder it was built from.
$env:CARGO_ENCODED_RUSTFLAGS = @("-Clink-arg=-Wl,-z,max-page-size=16384", "--remap-path-prefix=$env:USERPROFILE=~", "--remap-path-prefix=$root=nightrust") -join [char]0x1f
foreach ($p in $phones) {
    $name = $p[0].Replace("-", "_")
    Set-Item "env:CC_$name" "$llvm\$($p[1])-clang.cmd"
    Set-Item "env:AR_$name" "$llvm\llvm-ar.exe"
    Set-Item "env:CARGO_TARGET_$($name.ToUpper())_LINKER" "$llvm\$($p[1])-clang.cmd"
}
cargo build --release --lib --manifest-path "$PSScriptRoot\Cargo.toml" --target-dir "$root\target\mobile" --target $phones[0][0] --target $phones[1][0] --target $phones[2][0]
Check "Building the Rust library"
foreach ($p in $phones) {
    New-Item -ItemType Directory -Force "$out\pack\lib\$($p[2])" | Out-Null
    Copy-Item "$root\target\mobile\$($p[0])\release\libnightrust.so" "$out\pack\lib\$($p[2])\"
}

javac -nowarn --release 11 -classpath $platform -d "$out\classes" (Get-ChildItem "$PSScriptRoot\android\java" -Recurse -Filter *.java).FullName
Check "Compiling Java"
& "$tools\d8.bat" --release --min-api 26 --lib $platform --output "$out\pack" (Get-ChildItem "$out\classes" -Recurse -Filter *.class).FullName
Check "Converting Java"

$version = (Select-String '^version = "(.+)"' "$PSScriptRoot\Cargo.toml" | Select-Object -First 1).Matches[0].Groups[1].Value
$v = [version]$version
$code = $v.Major * 10000 + $v.Minor * 100 + $v.Build
& "$tools\aapt2.exe" compile --dir "$PSScriptRoot\android\res" -o "$out\res.zip"; Check "Compiling resources"
& "$tools\aapt2.exe" link -o "$out\bare.apk" -I $platform --manifest "$PSScriptRoot\android\AndroidManifest.xml" --min-sdk-version 26 --target-sdk-version 35 --version-code $code --version-name $version $(if ($Inspect) { "--debug-mode" }) "$out\res.zip"
Check "Packing resources"
# Stored, not compressed: Android loads the library straight from the app file.
jar --update --file "$out\bare.apk" --no-compress --no-manifest -C "$out\pack" .; Check "Packing the app"
& "$tools\zipalign.exe" -f -P 16 4 "$out\bare.apk" "$out\aligned.apk"; Check "Aligning"

# Phones accept updates only when they are signed with the same key, so keep this file.
$key = "$env:USERPROFILE\.android\debug.keystore"
if (-not (Test-Path $key)) {
    New-Item -ItemType Directory -Force (Split-Path $key) | Out-Null
    keytool -genkeypair -keystore $key -storepass android -keypass android -alias androiddebugkey -keyalg RSA -keysize 2048 -validity 10000 -dname "CN=Android Debug,O=Android,C=US"
    Check "Making the signing key"
}
$apk = "$root\target\mobile\nightrust-$version$(if ($Inspect) { "-inspect" }).apk"
& "$tools\apksigner.bat" sign --ks $key --ks-pass pass:android --ks-key-alias androiddebugkey --out $apk "$out\aligned.apk"; Check "Signing"
"Made $apk"
