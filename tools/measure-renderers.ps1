# Run with PowerShell 7 on a logged-in Windows desktop.
param(
    [string] $Gallery = "$PSScriptRoot/../target/release/ui-gallery.exe",
    [ValidateRange(3, 60)] [int] $Samples = 8
)
$ErrorActionPreference = 'Stop'
$galleryPath = (Resolve-Path -LiteralPath $Gallery).Path
$repoRoot = (Resolve-Path -LiteralPath "$PSScriptRoot/..").Path
$cores = [Environment]::ProcessorCount

foreach ($renderer in 'winit-software', 'winit-femtovg') {
    $start = [Diagnostics.ProcessStartInfo]::new($galleryPath)
    $start.UseShellExecute = $false
    $start.CreateNoWindow = $true
    $start.RedirectStandardOutput = $true
    $start.WorkingDirectory = $repoRoot
    $start.Environment['SLINT_BACKEND'] = $renderer
    foreach ($argument in '--screen','songs','--layout','desktop','--size','1200x760','--scale','1','--theme','light','--measure-idle') {
        $start.ArgumentList.Add($argument)
    }
    $elapsed = [Diagnostics.Stopwatch]::StartNew()
    $launcher = [Diagnostics.Process]::Start($start)
    $app = $null
    try {
        do {
            $line = $launcher.StandardOutput.ReadLineAsync().WaitAsync([TimeSpan]::FromSeconds(45)).GetAwaiter().GetResult()
            if ($null -eq $line) { throw "$renderer exited before its private test window was ready" }
        } until ($line -match '^measure_ready_pid=(\d+)$')
        $app = [Diagnostics.Process]::GetProcessById([int] $Matches[1])
        $readyMs = $elapsed.ElapsedMilliseconds
        Start-Sleep -Seconds 3
        $app.Refresh()
        $cpuStart = $app.TotalProcessorTime
        $interval = [Diagnostics.Stopwatch]::StartNew()
        $rows = for ($sample = 0; $sample -lt $Samples; $sample++) {
            Start-Sleep -Seconds 1
            $app.Refresh()
            if ($app.HasExited) { throw "$renderer exited during sampling" }
            $engines = @(Get-CimInstance Win32_PerfFormattedData_GPUPerformanceCounters_GPUEngine -Filter "Name LIKE 'pid[_]$($app.Id)[_]%'" -ErrorAction Stop)
            $gpu = ($engines | Measure-Object -Property UtilizationPercentage -Maximum).Maximum
            [pscustomobject]@{ WorkingSet = $app.WorkingSet64; Private = $app.PrivateMemorySize64; Gpu = $gpu }
        }
        $app.Refresh()
        $cpuMs = ($app.TotalProcessorTime - $cpuStart).TotalMilliseconds
        $gpuValues = @($rows | Where-Object { $null -ne $_.Gpu } | ForEach-Object Gpu)
        [pscustomobject]@{
            Renderer = $renderer
            IsolatedWindowReadyMs = $readyMs
            IntervalSeconds = [math]::Round($interval.Elapsed.TotalSeconds, 2)
            CpuMachinePct = [math]::Round(100 * $cpuMs / $interval.Elapsed.TotalMilliseconds / $cores, 3)
            AvgWorkingSetMiB = [math]::Round(($rows.WorkingSet | Measure-Object -Average).Average / 1MB, 1)
            AvgPrivateMiB = [math]::Round(($rows.Private | Measure-Object -Average).Average / 1MB, 1)
            AvgBusiestGpuEnginePct = ($gpuValues | Measure-Object -Average).Average
            GpuSamples = $gpuValues.Count
        }
    } finally {
        if (-not $launcher.HasExited) {
            $launcher.Kill($true)
            $launcher.WaitForExit()
        }
        if ($app) { $app.Dispose() }
        $launcher.Dispose()
    }
}
