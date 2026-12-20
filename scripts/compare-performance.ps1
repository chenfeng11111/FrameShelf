#requires -Version 5.1
<#
.SYNOPSIS
    Compare the Rust baseline against the WPF baseline with the P5-12 +/-20% gate.

.DESCRIPTION
    All measured metrics are "lower is better". A metric passes when the Rust
    value is no more than (WPF value * (1 + threshold_percent/100)); being faster
    than WPF always passes. Dataset counts must match exactly.

.PARAMETER RustJson
    Path to docs/PERFORMANCE_BASELINE_RUST.json.

.PARAMETER WpfJson
    Path to docs/PERFORMANCE_BASELINE_WPF.json.

.PARAMETER OutputJson
    Path to write the machine-readable comparison result.

.PARAMETER ThresholdPercent
    Allowed regression over WPF in percent. Defaults to 20.
#>
[CmdletBinding()]
param(
    [string]$RustJson = '',
    [string]$WpfJson = '',
    [string]$OutputJson = '',
    [double]$ThresholdPercent = 20
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if ([string]::IsNullOrWhiteSpace($RustJson)) { $RustJson = Join-Path $RepoRoot 'docs\PERFORMANCE_BASELINE_RUST.json' }
if ([string]::IsNullOrWhiteSpace($WpfJson)) { $WpfJson = Join-Path $RepoRoot 'docs\PERFORMANCE_BASELINE_WPF.json' }
if ([string]::IsNullOrWhiteSpace($OutputJson)) { $OutputJson = Join-Path $RepoRoot 'docs\PERFORMANCE_COMPARISON.json' }

$rust = Get-Content -LiteralPath $RustJson -Raw -Encoding UTF8 | ConvertFrom-Json
$wpf = Get-Content -LiteralPath $WpfJson -Raw -Encoding UTF8 | ConvertFrom-Json

function Get-RepoRelativePath([string]$Path) {
    $full = (Resolve-Path -LiteralPath $Path).Path
    $prefix = $RepoRoot.TrimEnd('\') + '\'
    if ($full.StartsWith($prefix, [System.StringComparison]::OrdinalIgnoreCase)) {
        return $full.Substring($prefix.Length).Replace('\', '/')
    }
    return $full.Replace('\', '/')
}

$equalMetrics = @('media_count', 'video_count', 'duplicate_groups')
$lowerIsBetterMetrics = @(
    'create_ms', 'seed_ms', 'reopen_ms', 'query_all_ms', 'query_folder_ms',
    'search_ms', 'sort_duration_desc_ms', 'folders_ms', 'video_durations_ms',
    'duplicate_regroup_ms', 'peak_working_set_mb'
)

$errors = New-Object System.Collections.Generic.List[string]
$results = [ordered]@{}
foreach ($key in $equalMetrics) {
    $r = [double]$rust.$key
    $w = [double]$wpf.$key
    $ok = ($r -eq $w)
    $results[$key] = [ordered]@{ rust = $r; wpf = $w; passed = $ok }
    if (-not $ok) { $errors.Add("$key differs: rust=$r wpf=$w") }
}
foreach ($key in $lowerIsBetterMetrics) {
    $r = [double]$rust.$key
    $w = [double]$wpf.$key
    $limit = [Math]::Round($w * (1.0 + $ThresholdPercent / 100.0), 2)
    $ok = ($r -le $limit)
    $delta = if ($w -ne 0) { [Math]::Round((($r - $w) / $w) * 100.0, 1) } else { 0.0 }
    $results[$key] = [ordered]@{
        rust = $r
        wpf = $w
        limit = $limit
        rust_vs_wpf_percent = $delta
        passed = $ok
    }
    if (-not $ok) {
        $errors.Add("$key regressed: rust=$r wpf=$w limit=$limit (+$ThresholdPercent%)")
    }
}

$report = [ordered]@{
    generated_at = (Get-Date).ToString('o')
    threshold_percent = $ThresholdPercent
    rust_file = Get-RepoRelativePath $RustJson
    wpf_file = Get-RepoRelativePath $WpfJson
    passed = ($errors.Count -eq 0)
    metrics = $results
    errors = @($errors)
}
$json = $report | ConvertTo-Json -Depth 6
$outDir = Split-Path -Parent $OutputJson
if (-not [string]::IsNullOrWhiteSpace($outDir) -and -not (Test-Path -LiteralPath $outDir)) {
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null
}
$utf8 = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText($OutputJson, ($json + "`n"), $utf8)

Write-Host ("{0,-26} {1,12} {2,12} {3,10} {4,8}" -f 'metric', 'Rust', 'WPF', 'Rust/WPF', 'result')
foreach ($key in $lowerIsBetterMetrics) {
    $m = $results[$key]
    $sign = if ($m.rust_vs_wpf_percent -gt 0) { '+' } else { '' }
    $state = if ($m.passed) { 'PASS' } else { 'FAIL' }
    Write-Host ("{0,-26} {1,12:N2} {2,12:N2} {3,10}{4}% {5,8}" -f $key, $m.rust, $m.wpf, $sign, $m.rust_vs_wpf_percent, $state)
}
if ($errors.Count -gt 0) {
    Write-Host "[compare][FAILED] $($errors.Count) metric(s) failed:" -ForegroundColor Red
    foreach ($item in $errors) { Write-Host "  - $item" -ForegroundColor Red }
    exit 1
}
Write-Host "[compare] All metrics passed (Rust <= WPF * 1.$ThresholdPercent)."
exit 0
