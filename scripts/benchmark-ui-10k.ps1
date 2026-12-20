#requires -Version 5.1
<#
.SYNOPSIS
    Run the 10k media library headless UI (Rune) benchmark and record timings.

.DESCRIPTION
    Runs frameshelf-app's benchmark_ui_10k example (headless CPU layout/paint)
    and records load, initial frame, rating-filter reload and wheel scrolling
    frame timings plus peak working set memory. Median of N runs is written to
    target/benchmark/PERFORMANCE_BASELINE_UI_RUST.json by default.
#>
[CmdletBinding()]
param(
    [int]$Count = 10000,
    [int]$Runs = 3,
    [string]$OutputJson = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if ([string]::IsNullOrWhiteSpace($OutputJson)) {
    $OutputJson = Join-Path $RepoRoot 'target\benchmark\PERFORMANCE_BASELINE_UI_RUST.json'
}

Push-Location $RepoRoot
try {
    Write-Host '[bench-ui] cargo build --release -p frameshelf-app --example benchmark_ui_10k'
    & cargo build --release -p frameshelf-app --example benchmark_ui_10k
    if ($LASTEXITCODE -ne 0) {
        Write-Host "[bench-ui][ERROR] cargo build failed with exit code $LASTEXITCODE" -ForegroundColor Red
        exit $LASTEXITCODE
    }
    $exe = Join-Path $RepoRoot 'target\release\examples\benchmark_ui_10k.exe'
    if (-not (Test-Path -LiteralPath $exe)) {
        Write-Host "[bench-ui][ERROR] benchmark executable not found: $exe" -ForegroundColor Red
        exit 1
    }

    $allRuns = New-Object System.Collections.Generic.List[object]
    for ($run = 1; $run -le $Runs; $run++) {
        $psi = New-Object System.Diagnostics.ProcessStartInfo
        $psi.FileName = $exe
        $psi.Arguments = "$Count"
        $psi.UseShellExecute = $false
        $psi.CreateNoWindow = $true
        $psi.RedirectStandardOutput = $true
        $psi.RedirectStandardError = $true
        $proc = [System.Diagnostics.Process]::Start($psi)
        $peakBytes = 0L
        while (-not $proc.HasExited) {
            try {
                $proc.Refresh()
                if ($proc.WorkingSet64 -gt $peakBytes) { $peakBytes = $proc.WorkingSet64 }
            } catch { }
            Start-Sleep -Milliseconds 5
        }
        $text = $proc.StandardOutput.ReadToEnd()
        $errText = $proc.StandardError.ReadToEnd()
        $proc.WaitForExit()
        $exitCode = $proc.ExitCode
        $proc.Dispose()
        if ($exitCode -ne 0) {
            Write-Host "[bench-ui][ERROR] run $run failed (exit $exitCode): $errText" -ForegroundColor Red
            exit $exitCode
        }
        $metrics = $text | ConvertFrom-Json
        $metrics | Add-Member -NotePropertyName peak_working_set_mb -NotePropertyValue ([Math]::Round($peakBytes / 1MB, 2))
        $allRuns.Add($metrics)
        Write-Host ("[bench-ui] run {0}/{1}: load={2}ms frame0={3}ms filter={4}ms scroll_avg={5}ms scroll_max={6}ms peak_mem={7}MB" -f `
            $run, $Runs, $metrics.install_load_ms, $metrics.initial_frame_ms, `
            $metrics.filter_reload_ms, $metrics.scroll_avg_frame_ms, `
            $metrics.scroll_max_frame_ms, $metrics.peak_working_set_mb)
    }

    $numericKeys = @(
        'media_count', 'video_count', 'install_load_ms', 'initial_frame_ms',
        'filter_reload_ms', 'filter_result_count', 'scroll_frames',
        'scroll_avg_frame_ms', 'scroll_max_frame_ms', 'scroll_total_ms',
        'peak_working_set_mb'
    )
    $summary = [ordered]@{}
    foreach ($key in $numericKeys) {
        $values = @($allRuns | ForEach-Object { [double]$_.$key } | Sort-Object)
        $mid = [int][Math]::Floor($values.Count / 2)
        $summary[$key] = $values[$mid]
    }
    $json = $summary | ConvertTo-Json -Depth 3
    Write-Output $json
    $outDir = Split-Path -Parent $OutputJson
    if (-not [string]::IsNullOrWhiteSpace($outDir) -and -not (Test-Path -LiteralPath $outDir)) {
        New-Item -ItemType Directory -Force -Path $outDir | Out-Null
    }
    $utf8 = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($OutputJson, ($json + "`n"), $utf8)
    exit 0
} finally {
    Pop-Location
}
