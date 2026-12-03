#Requires -Version 7.0
[CmdletBinding()]
param([switch]$Acceptance)
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$staging = $null
Push-Location $root
try {
    $wrapper = if ($IsWindows) { './apps/android/gradlew.bat' } else { './apps/android/gradlew' }
    $abis = @('arm64-v8a')
    if ($Acceptance) { $abis += 'x86_64' }
    & $wrapper -p apps/android assembleRelease "-Pabis=$($abis -join ',')" --console=plain
    if ($LASTEXITCODE) { throw 'Android Release 构建失败' }
    $apk = (Get-ChildItem -LiteralPath 'apps/android/build/outputs/apk/release' -Filter '*.apk' -File).FullName
    if (@($apk).Count -ne 1) { throw '未找到唯一的 Release APK' }
    $dist = [IO.Directory]::CreateDirectory((Join-Path $root 'target')).FullName
    $staging = Join-Path $dist ('Weiwan-package-' + [guid]::NewGuid().ToString('N') + '.apk')
    Copy-Item -LiteralPath $apk -Destination $staging
    $toolsDir = Join-Path $env:ANDROID_HOME 'build-tools/36.0.0'
    $signer = if ($IsWindows) { 'apksigner.bat' } else { 'apksigner' }
    & (Join-Path $toolsDir $signer) verify --verbose $staging
    if ($LASTEXITCODE) { throw 'APK 签名验证失败' }
    $archive = [IO.Compression.ZipFile]::OpenRead($staging)
    try {
        foreach ($abi in $abis) {
            if (!$archive.GetEntry("lib/$abi/libweiwan_android.so")) { throw "APK 缺少 $abi 原生库" }
        }
        foreach ($entry in $archive.Entries) {
            if ($entry.FullName -cmatch '^lib/([^/]+)/' -and $Matches[1] -cnotin $abis) {
                throw "APK 包含额外架构 $($Matches[1])"
            }
        }
        if (!$archive.GetEntry('assets/licenses/index.txt')) { throw 'APK 缺少许可清单' }
    } finally { $archive.Dispose() }
    $filename = if ($Acceptance) { 'Weiwan-M2-android-acceptance.apk' } else { 'Weiwan-M2-android.apk' }
    $out = Join-Path $dist $filename
    [IO.File]::Move($staging, $out, $true)
    Get-Item -LiteralPath $out | Select-Object FullName,Length
} finally {
    if ($staging -and (Test-Path -LiteralPath $staging)) { Remove-Item -LiteralPath $staging }
    Pop-Location
}
