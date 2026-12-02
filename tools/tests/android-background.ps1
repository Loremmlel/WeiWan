#Requires -Version 7.0
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Serial,
    [Parameter(Mandatory)][string]$OutCsv,
    [ValidateRange(1,3)][int]$Minutes = 1
)
$ErrorActionPreference = 'Stop'
$watch = [Diagnostics.Stopwatch]::StartNew()
$limitMs = 180000
# Reserve time for waking the device, pausing, and reading the final position.
$observationMs = [Math]::Min($Minutes * 60000, $limitMs - 10000)

function Get-RemainingMilliseconds {
    $left = $limitMs - $watch.ElapsedMilliseconds
    if ($left -le 0) { throw '本项测试已达到 180 秒上限' }
    [int]$left
}
function Wait-TestInterval([int]$Milliseconds) {
    Start-Sleep -Milliseconds ([Math]::Min($Milliseconds, (Get-RemainingMilliseconds)))
}
function Invoke-DeviceCommand([string]$Command) {
    $start = [Diagnostics.ProcessStartInfo]::new('adb')
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.StandardOutputEncoding = [Text.Encoding]::UTF8
    foreach ($part in '-s', $Serial, 'shell', $Command) { $start.ArgumentList.Add($part) }
    $process = [Diagnostics.Process]::Start($start)
    try {
        $output = $process.StandardOutput.ReadToEndAsync()
        if (!$process.WaitForExit((Get-RemainingMilliseconds))) { throw 'ADB 等待达到单项测试的 180 秒上限' }
        if ($process.ExitCode -ne 0) { throw "ADB 命令失败：$Command" }
        if (!$output.Wait((Get-RemainingMilliseconds))) { throw '读取 ADB 输出达到单项测试的 180 秒上限' }
        $output.GetAwaiter().GetResult().Trim()
    } finally {
        if (!$process.HasExited) { $process.Kill() }
        $process.Dispose()
    }
}
function Read-Session {
    $dump = Invoke-DeviceCommand 'dumpsys media_session'
    if ($dump -notmatch '(?s)\n\s+package=app\.weiwan\.player\s.*?state=PlaybackState \{state=([^,]+), position=(\d+), buffered position=[^,]+, speed=([\d.]+), updated=(\d+).*?metadata:\s*size=\d+, description=([^\r\n]+)') {
        throw '未找到未完的系统媒体会话'
    }
    $state, $position, $speed, $updated, $title = $Matches[1], [long]$Matches[2], [double]$Matches[3], [long]$Matches[4], $Matches[5].Trim()
    $uptime = [double]::Parse(((Invoke-DeviceCommand 'cat /proc/uptime') -split ' ')[0],[Globalization.CultureInfo]::InvariantCulture)
    $at = $position + [long]([Math]::Max(0, $uptime * 1000 - $updated) * $speed)
    [pscustomobject]@{ State=$state; Position=$position; At=$at; Title=$title }
}
$first = Read-Session
if ($first.State -notmatch 'PLAYING|^3$') {throw '请先在指定设备播放时长足够的单曲并锁屏'}
$sampleUntil = $watch.ElapsedMilliseconds + $observationMs
$processId = Invoke-DeviceCommand 'pidof app.weiwan.player'
$rows = [Collections.Generic.List[object]]::new()
while ($true) {
    $s = Read-Session
    if ($s.State -notmatch 'PLAYING|^3$' -or $s.Title -ne $first.Title -or (Invoke-DeviceCommand 'pidof app.weiwan.player') -ne $processId) {
        throw "播放中断：$($s.State)，$($s.Title)"
    }
    $power = Invoke-DeviceCommand 'dumpsys power'
    if ($power -notmatch 'mWakefulness=(Asleep|Dozing)') {throw '屏幕离开锁屏低功耗状态'}
    $wake = $Matches[1]
    $mem = Invoke-DeviceCommand "dumpsys meminfo $processId"
    if ($mem -notmatch 'TOTAL PSS:\s*(\d+)' -and $mem -notmatch '(?m)^\s*TOTAL\s+(\d+)') {throw '无法读取播放进程内存'}
    $sample = [pscustomobject]@{
        time=[DateTimeOffset]::Now.ToString('o'); elapsed_s=[int]$watch.Elapsed.TotalSeconds
        pid=$processId; wakefulness=$wake; session_position_ms=$s.At; pss_kib=[int]$Matches[1]
    }
    $rows.Add($sample)
    $sample | Export-Csv -LiteralPath $OutCsv -NoTypeInformation -Append:($rows.Count -gt 1)
    $toNext = $sampleUntil - $watch.ElapsedMilliseconds
    if ($toNext -le 0) { break }
    Wait-TestInterval ([int][Math]::Min(60000L, $toNext))
}
# The lock-screen interval is complete. Inject an ordinary media key once the input device is awake.
Invoke-DeviceCommand 'input keyevent KEYCODE_WAKEUP' | Out-Null
Wait-TestInterval 400
Invoke-DeviceCommand 'input keyevent KEYCODE_MEDIA_PAUSE' | Out-Null
$settle = [Diagnostics.Stopwatch]::StartNew()
do {
    Wait-TestInterval 250
    $last = Read-Session
} until ($last.State -match 'PAUSED|^2$' -or $settle.Elapsed.TotalSeconds -ge 5)
if ($last.State -notmatch 'PAUSED|^2$' -or $last.Position - $first.At -lt $observationMs - 3000) {
    throw "实际回读未达标，状态 $($last.State)，开始 $($first.At) ms，结束 $($last.Position) ms"
}
"elapsed_s=$([int]$watch.Elapsed.TotalSeconds) samples=$($rows.Count) actual_position_ms=$($last.Position) start_position_ms=$($first.At) pss_kib=$((($rows | Measure-Object pss_kib -Minimum).Minimum))..$((($rows | Measure-Object pss_kib -Maximum).Maximum))"
