#Requires -Version 7.0
[CmdletBinding()]
param()
$ErrorActionPreference = 'Stop'
$root = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
Push-Location $root
try {
    cargo build --locked --release -p weiwan-windows-app --bin Weiwan
    if ($LASTEXITCODE) { throw 'Windows Release 构建失败' }
    $metadata = (cargo metadata --locked --format-version 1 --filter-platform x86_64-pc-windows-msvc | Out-String) | ConvertFrom-Json -Depth 100
    if ($LASTEXITCODE) { throw '无法读取依赖清单' }
    $output = Join-Path $metadata.target_directory 'm1-portable'
    $licenses = Join-Path $output 'licenses'
    $parts = [Collections.Generic.HashSet[string]]::new([StringComparer]::OrdinalIgnoreCase)
    foreach ($part in @('Weiwan.exe','vcruntime140.dll','weiwan.portable','README.txt','LICENSE','licenses/Lucide.txt','licenses/index.txt')) {
        $null = $parts.Add($part)
    }
    [IO.Directory]::CreateDirectory($licenses) | Out-Null
    Copy-Item -LiteralPath (Join-Path $metadata.target_directory 'release/Weiwan.exe') -Destination $output
    $vswhere = Join-Path ([Environment]::GetFolderPath('ProgramFilesX86')) 'Microsoft Visual Studio/Installer/vswhere.exe'
    $redist = & $vswhere -latest -products '*' -find 'VC/Redist/MSVC/**/x64/Microsoft.VC*.CRT/vcruntime140.dll' |
        Where-Object { $_ -match '\\MSVC\\[^\\]+\\x64\\Microsoft\.VC[^\\]*\.CRT\\vcruntime140\.dll$' } |
        Sort-Object { (Get-Item -LiteralPath $_).VersionInfo.FileVersionRaw } -Descending | Select-Object -First 1
    if (!$redist) { throw '未找到 Visual C++ 的 x64 可分发运行库文件。' }
    Copy-Item -LiteralPath $redist -Destination $output
    Copy-Item -LiteralPath 'LICENSE' -Destination $output
    Copy-Item -LiteralPath 'apps/windows/PORTABLE.txt' -Destination (Join-Path $output 'README.txt')
    Copy-Item -LiteralPath 'ui/shared/icons/LICENSE' -Destination (Join-Path $licenses 'Lucide.txt')
    [IO.File]::WriteAllText((Join-Path $output 'weiwan.portable'), '')
    $nodes = @{}
    foreach ($node in $metadata.resolve.nodes) { $nodes[$node.id] = $node }
    $pending = [Collections.Generic.Stack[string]]::new()
    $app = $metadata.packages | Where-Object name -eq 'weiwan-windows-app'
    $pending.Push($app.id)
    $used = [Collections.Generic.HashSet[string]]::new()
    while ($pending.Count) {
        $id = $pending.Pop()
        if (!$used.Add($id)) { continue }
        foreach ($dep in $nodes[$id].deps) {
            if ($dep.dep_kinds.Where({ !$_.kind }).Count) { $pending.Push($dep.pkg) }
        }
    }
    $notices = [Collections.Generic.List[string]]::new()
    $notices.Add('未完 · Windows 第三方许可')
    $notices.Add("Microsoft Visual C++ x64 Runtime $((Get-Item -LiteralPath $redist).VersionInfo.FileVersionRaw) · Microsoft Corporation · https://learn.microsoft.com/cpp/windows/redistributing-visual-cpp-files")
    $notices.Add('Slint 采用 Slint Royalty-Free License 2.0。SQLite 属于公有领域。Lucide 的许可见 Lucide.txt。')
    foreach ($pkg in ($metadata.packages | Where-Object { $_.source -and $used.Contains($_.id) } | Sort-Object name, version)) {
        $label = "$($pkg.name)-$($pkg.version)"
        $notices.Add("$label  $($pkg.license)  https://crates.io/crates/$($pkg.name)/$($pkg.version)")
        $dir = Split-Path -Parent $pkg.manifest_path
        $files = @(Get-ChildItem -LiteralPath $dir | Where-Object Name -Match '^(licen[cs]e|copying|notice|copyright)([-.s_]|$)')
        if ($pkg.license_file) {
            $extra = Get-Item -LiteralPath (Join-Path $dir $pkg.license_file)
            if ($extra.FullName -notin $files.FullName) { $files += $extra }
        }
        if ($files.Count) {
            $dest = Join-Path $licenses $label
            [IO.Directory]::CreateDirectory($dest) | Out-Null
            foreach ($file in $files) {
                $leaves = if ($file.PSIsContainer) { Get-ChildItem -LiteralPath $file.FullName -Recurse -File } else { $file }
                foreach ($leaf in $leaves) {
                    $relative = if ($file.PSIsContainer) { Join-Path $file.Name ([IO.Path]::GetRelativePath($file.FullName, $leaf.FullName)) } else { $file.Name }
                    $copied = Join-Path $dest $relative
                    [IO.Directory]::CreateDirectory([IO.Path]::GetDirectoryName($copied)) | Out-Null
                    Copy-Item -LiteralPath $leaf.FullName -Destination $copied
                    $null = $parts.Add([IO.Path]::GetRelativePath($output, $copied).Replace('\','/'))
                }
            }
        }
    }
    $notices | Set-Content -LiteralPath (Join-Path $licenses 'index.txt') -Encoding utf8
    # Package only distribution files. Portable user data may already exist beside the EXE.
    $zip = Join-Path $metadata.target_directory 'Weiwan-M1-windows-x64.zip'
    $archive = Join-Path $metadata.target_directory ("Weiwan-package-" + [Guid]::NewGuid().ToString('N') + '.zip')
    try {
        $bundle = [IO.Compression.ZipFile]::Open($archive, [IO.Compression.ZipArchiveMode]::Create)
        try {
            $compression = [IO.Compression.CompressionLevel]::Optimal
            if ([Enum]::IsDefined([IO.Compression.CompressionLevel], 'SmallestSize')) {
                $compression = [IO.Compression.CompressionLevel]::SmallestSize
            }
            foreach ($name in ($parts | Sort-Object)) {
                $entry = $bundle.CreateEntry($name, $compression)
                $stream = $entry.Open()
                try {
                    $src = [IO.File]::OpenRead((Join-Path $output $name))
                    try { $src.CopyTo($stream) } finally { $src.Dispose() }
                } finally { $stream.Dispose() }
            }
        } finally { $bundle.Dispose() }
        [IO.File]::Move($archive, $zip, $true)
    } finally { if (Test-Path -LiteralPath $archive) { Remove-Item -LiteralPath $archive } }
    Get-Item -LiteralPath (Join-Path $output 'Weiwan.exe'), $zip | Select-Object FullName,Length
} finally { Pop-Location }
