param ([string]$UiRoot = (Join-Path $PSScriptRoot '../ui'))
$ErrorActionPreference = 'Stop'
$ui = (Resolve-Path -LiteralPath $UiRoot).Path
$errorsFound = @()
foreach ($file in Get-ChildItem $ui -Recurse -Filter '*.slint') {
    $relative = [IO.Path]::GetRelativePath($ui, $file.FullName).Replace('\', '/')
    $source = Get-Content -LiteralPath $file.FullName -Raw -Encoding utf8
    # Skip comments without mistaking a slash inside a string for the start of one.
    $lexical = '"(?:\\.|[^"\\])*"|//[^\r\n]*|/\*[\s\S]*?\*/'
    $source = [regex]::Replace($source, $lexical, {
        param($m)
        if ($m.Value.StartsWith('"')) { return $m.Value }
        return [regex]::Replace($m.Value, '[^\r\n]', ' ')
    })
    $calls = [Collections.Generic.Stack[bool]]::new()
    foreach ($token in [regex]::Matches($source, '@tr\s*\(|\(|\)|"(?:\\.|[^"\\])*"')) {
        $translated = $calls.Count -gt 0 -and $calls.Peek()
        if ($token.Value.StartsWith('@tr')) { $calls.Push($true) }
        elseif ($token.Value -eq '(') { $calls.Push($translated) }
        elseif ($token.Value -eq ')') { if ($calls.Count) { $null = $calls.Pop() } }
        elseif (!$translated -and $token.Value -match '[\p{IsCJKUnifiedIdeographs}\p{IsHiragana}\p{IsKatakana}]') {
            $line = 1 + ([regex]::Matches($source.Substring(0, $token.Index), "\n")).Count
            $errorsFound += "${relative}:${line} 未翻译的文案"
        }
    }
    $rules = [ordered]@{
        '裸数字字号' = '(?<![\w-])font-size\s*:\s*(?:\d|[^;]*?\b\d+(?:\.\d+)?p(?:h)?x\b)'
        '无条件运行的 Timer' = 'running\s*:\s*true'
    }
    if ($relative -ne 'shared/theme.slint') { $rules['颜色字面量'] = '#[\da-fA-F]{3,8}\b' }
    if ($relative -notmatch '^shared/components/(menu|dialog|toast|tooltip|drawer|sheet|drag-ghost)\.slint$') { $rules['阴影位置'] = 'drop-shadow-' }
    foreach ($rule in $rules.GetEnumerator()) {
        foreach ($match in [regex]::Matches($source, $rule.Value)) {
            $line = 1 + ([regex]::Matches($source.Substring(0, $match.Index), "\n")).Count
            $errorsFound += "${relative}:${line} $($rule.Key)"
        }
    }
    foreach ($match in [regex]::Matches($source, 'import\s*\{([^}]*)\}\s*from\s*"std-widgets.slint"')) {
        foreach ($widget in $match.Groups[1].Value.Split(',')) {
            $name = $widget.Trim()
            if ($name -in 'ListView','ScrollView' -or ($name -eq 'Palette' -and $relative -eq 'shared/theme.slint') -or ($name -eq 'AboutSlint' -and $relative -match 'about\.slint$')) { continue }
            $errorsFound += "$relative 禁用的 std-widget $name"
        }
    }
}
if ($errorsFound) { $errorsFound; exit 1 }
Write-Output 'UI Lint 通过'
