$ErrorActionPreference = 'Stop'
$root = [IO.Directory]::CreateTempSubdirectory('weiwan-ui-lint-')
try {
    $fixture = Join-Path $root.FullName 'probe.slint'
    @'
export component Probe inherits Text {
    // text: "注释不显示"; font-size: 99px;
    text: ok ? @tr("歌曲（{}）", count) : "未翻译";
    font-size: mobile ? 16px : Theme.fs-body;
    accessible-label: ok ? @tr("开") : @tr("关");
    /* @tr("注释") */ property <string> problem: fn(@tr("错误"), "かな");
}
'@ | Set-Content -LiteralPath $fixture -Encoding utf8
    $shell = (Get-Process -Id $PID).Path
    $messages = @(& $shell -NoProfile -File (Join-Path $PSScriptRoot '../ui-lint.ps1') -UiRoot $root.FullName)
    $expected = @('probe.slint:3 未翻译的文案', 'probe.slint:4 裸数字字号', 'probe.slint:6 未翻译的文案')
    if ($LASTEXITCODE -ne 1 -or (Compare-Object $expected $messages)) {
        throw "Lint 诊断不符：$($messages -join ', ')"
    }
    Write-Output 'UI Lint 回归通过'
} finally {
    if (Test-Path -LiteralPath $fixture) { Remove-Item -LiteralPath $fixture }
    Remove-Item -LiteralPath $root.FullName
}
