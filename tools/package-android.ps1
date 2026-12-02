#Requires -Version 7.0
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $root
try {
    $wrapper = if ($IsWindows) { './apps/android/gradlew.bat' } else { './apps/android/gradlew' }
    & $wrapper -p apps/android assembleRelease '-Pabis=arm64-v8a,x86_64' --console=plain
    if ($LASTEXITCODE) { throw 'Android Release 构建失败' }
    $apk = (Get-ChildItem -LiteralPath 'apps/android/build/outputs/apk/release' -Filter '*.apk' -File).FullName
    if (@($apk).Count -ne 1) { throw '未找到唯一的 Release APK' }
    $toolsDir = Join-Path $env:ANDROID_HOME 'build-tools/36.0.0'
    $signer = if ($IsWindows) { 'apksigner.bat' } else { 'apksigner' }
    & (Join-Path $toolsDir $signer) verify --verbose $apk
    if ($LASTEXITCODE) { throw 'APK 签名验证失败' }
    $archive = [IO.Compression.ZipFile]::OpenRead($apk)
    try {
        foreach ($entry in @('lib/arm64-v8a/libweiwan_android.so','lib/x86_64/libweiwan_android.so','assets/licenses/index.txt')) {
            if (!$archive.GetEntry($entry)) { throw "APK 缺少 $entry" }
        }
    } finally { $archive.Dispose() }
    $out = Join-Path $root 'target/Weiwan-M2-android.apk'
    [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($out)) | Out-Null
    Copy-Item -LiteralPath $apk -Destination $out
    Get-Item -LiteralPath $out | Select-Object FullName,Length
} finally { Pop-Location }
