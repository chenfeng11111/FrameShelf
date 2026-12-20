#requires -Version 5.1
<#
.SYNOPSIS
    Run the 10k media library benchmark and record timing plus peak memory.

.PARAMETER Count
    Number of media records to generate. Defaults to 10000.

.PARAMETER OutputJson
    Optional path to write the combined metrics JSON.

.PARAMETER Runs
    Number of benchmark runs; the median of each metric is reported. Defaults to 1.
#>
[CmdletBinding()]
param(
    [int]$Count = 10000,
    [string]$OutputJson = '',
    [int]$Runs = 1
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

Push-Location $RepoRoot
try {
    Write-Host "[bench] cargo build --release -p frameshelf-core --example benchmark_10k"
    & cargo build --release -p frameshelf-core --example benchmark_10k
    if ($LASTEXITCODE -ne 0) {
        Write-Host "[bench][ERROR] cargo build failed with exit code $LASTEXITCODE" -ForegroundColor Red
        exit $LASTEXITCODE
    }

    $exe = Join-Path $RepoRoot 'target\release\examples\benchmark_10k.exe'
    if (-not (Test-Path -LiteralPath $exe)) {
        Write-Host "[bench][ERROR] benchmark executable not found: $exe" -ForegroundColor Red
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
            Write-Host "[bench][ERROR] run $run failed (exit $exitCode): $errText" -ForegroundColor Red
            exit $exitCode
        }
        $metrics = $text | ConvertFrom-Json
        $metrics | Add-Member -NotePropertyName peak_working_set_mb -NotePropertyValue ([Math]::Round($peakBytes / 1MB, 2))
        $allRuns.Add($metrics)
        Write-Host ("[bench] run {0}/{1}: reopen={2}ms query_all={3}ms query_folder={4}ms search={5}ms sort_duration={6}ms video_durations={7}ms duplicate_regroup={8}ms peak_mem={9}MB" -f `
            $run, $Runs, $metrics.reopen_ms, $metrics.query_all_ms, $metrics.query_folder_ms, `
            $metrics.search_ms, $metrics.sort_duration_desc_ms, $metrics.video_durations_ms, `
            $metrics.duplicate_regroup_ms, $metrics.peak_working_set_mb)
    }

    $numericKeys = @(
        'media_count', 'video_count', 'create_ms', 'seed_ms', 'reopen_ms',
        'query_all_ms', 'query_folder_ms', 'search_ms', 'sort_duration_desc_ms',
        'folders_ms', 'video_durations_ms', 'duplicate_regroup_ms',
        'duplicate_groups', 'peak_working_set_mb'
    )
    $summary = [ordered]@{}
    foreach ($key in $numericKeys) {
        $values = @($allRuns | ForEach-Object { [double]$_.$key } | Sort-Object)
        $mid = [int][Math]::Floor($values.Count / 2)
        $summary[$key] = $values[$mid]
    }
    $json = $summary | ConvertTo-Json -Depth 3
    Write-Output $json
    if (-not [string]::IsNullOrWhiteSpace($OutputJson)) {
        $Directory = Split-Path -Parent $OutputJson
        if (-not [string]::IsNullOrWhiteSpace($Directory) -and -not (Test-Path -LiteralPath $Directory)) {
            New-Item -ItemType Directory -Force -Path $Directory | Out-Null
        }
        Set-Content -LiteralPath $OutputJson -Value $json -Encoding UTF8
    }
    exit 0
} finally {
    Pop-Location
}
