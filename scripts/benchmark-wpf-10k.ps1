#requires -Version 5.1
<#
.SYNOPSIS
    Run the WPF 10k media library benchmark and record timing plus peak memory.

.DESCRIPTION
    Creates a temporary .NET console harness under target/wpf-bench that references
    the archived WPF project (legacy/wpf/src/FrameShelf.App) and executes the same
    10k dataset workload as crates/frameshelf-core/examples/benchmark_10k.rs:
    create, seed, reopen, query all, folder filter, search, duration sort,
    folder aggregation, video duration query and duplicate regroup.

.PARAMETER Count
    Number of media records to generate. Defaults to 10000.

.PARAMETER Runs
    Number of benchmark runs; the median of each metric is reported. Defaults to 3.

.PARAMETER OutputJson
    Optional path to write the combined metrics JSON
    (defaults to docs/PERFORMANCE_BASELINE_WPF.json).

.PARAMETER RustJson
    Rust baseline JSON used for comparison (defaults to
    docs/PERFORMANCE_BASELINE_RUST.json).

.PARAMETER ComparisonJson
    Optional path for the comparison JSON (defaults to
    docs/PERFORMANCE_COMPARISON.json).
#>
[CmdletBinding()]
param(
    [int]$Count = 10000,
    [int]$Runs = 3,
    [string]$OutputJson = '',
    [string]$RustJson = '',
    [string]$ComparisonJson = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if ([string]::IsNullOrWhiteSpace($OutputJson)) {
    $OutputJson = Join-Path $RepoRoot 'docs\PERFORMANCE_BASELINE_WPF.json'
}
if ([string]::IsNullOrWhiteSpace($RustJson)) {
    $RustJson = Join-Path $RepoRoot 'docs\PERFORMANCE_BASELINE_RUST.json'
}
if ([string]::IsNullOrWhiteSpace($ComparisonJson)) {
    $ComparisonJson = Join-Path $RepoRoot 'docs\PERFORMANCE_COMPARISON.json'
}

$HarnessDir = Join-Path $RepoRoot 'target\wpf-bench'
$HarnessSource = Join-Path $PSScriptRoot 'benchmark-wpf-10k\Program.cs'
$LegacyProject = Join-Path $RepoRoot 'legacy\wpf\src\FrameShelf.App\FrameShelf.App.csproj'

if (-not (Test-Path -LiteralPath $HarnessSource -PathType Leaf)) {
    Write-Host "[wpf-bench][ERROR] Missing harness source: $HarnessSource" -ForegroundColor Red
    exit 1
}
if (-not (Test-Path -LiteralPath $LegacyProject -PathType Leaf)) {
    Write-Host "[wpf-bench][ERROR] Missing archived WPF project: $LegacyProject" -ForegroundColor Red
    exit 1
}

if (Test-Path -LiteralPath $HarnessDir) { Remove-Item -LiteralPath $HarnessDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $HarnessDir | Out-Null
Copy-Item -LiteralPath $HarnessSource -Destination (Join-Path $HarnessDir 'Program.cs') -Force

$projectXml = @"
<Project Sdk="Microsoft.NET.Sdk">
  <PropertyGroup>
    <OutputType>Exe</OutputType>
    <TargetFramework>net10.0-windows10.0.19041.0</TargetFramework>
    <UseWPF>true</UseWPF>
    <Nullable>enable</Nullable>
    <ImplicitUsings>enable</ImplicitUsings>
    <AssemblyName>WpfBench</AssemblyName>
    <RootNamespace>WpfBench</RootNamespace>
  </PropertyGroup>
  <ItemGroup>
    <ProjectReference Include="$LegacyProject" />
  </ItemGroup>
</Project>
"@
$utf8 = New-Object System.Text.UTF8Encoding($false)
[System.IO.File]::WriteAllText((Join-Path $HarnessDir 'WpfBench.csproj'), $projectXml, $utf8)

$harnessProject = Join-Path $HarnessDir 'WpfBench.csproj'
Write-Host '[wpf-bench] dotnet build target\wpf-bench\WpfBench.csproj -c Release'
& dotnet build $harnessProject -c Release --nologo --verbosity quiet
if ($LASTEXITCODE -ne 0) {
    Write-Host "[wpf-bench][ERROR] dotnet build failed with exit code $LASTEXITCODE" -ForegroundColor Red
    exit $LASTEXITCODE
}
$exe = Join-Path $HarnessDir 'bin\Release\net10.0-windows10.0.19041.0\WpfBench.exe'
if (-not (Test-Path -LiteralPath $exe)) {
    Write-Host "[wpf-bench][ERROR] benchmark executable not found: $exe" -ForegroundColor Red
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
        Write-Host "[wpf-bench][ERROR] run $run failed (exit $exitCode): $errText" -ForegroundColor Red
        exit $exitCode
    }
    $metrics = $text | ConvertFrom-Json
    $metrics | Add-Member -NotePropertyName peak_working_set_mb -NotePropertyValue ([Math]::Round($peakBytes / 1MB, 2))
    $allRuns.Add($metrics)
    Write-Host ("[wpf-bench] run {0}/{1}: reopen={2}ms query_all={3}ms query_folder={4}ms search={5}ms sort_duration={6}ms video_durations={7}ms duplicate_regroup={8}ms peak_mem={9}MB" -f `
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
$outDir = Split-Path -Parent $OutputJson
if (-not [string]::IsNullOrWhiteSpace($outDir) -and -not (Test-Path -LiteralPath $outDir)) {
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null
}
[System.IO.File]::WriteAllText($OutputJson, ($json + "`n"), $utf8)

if (-not (Test-Path -LiteralPath $RustJson -PathType Leaf)) {
    Write-Host "[wpf-bench][WARN] Rust baseline JSON not found, skipping comparison: $RustJson" -ForegroundColor Yellow
    exit 0
}
$compareScript = Join-Path $PSScriptRoot 'compare-performance.ps1'
& $compareScript -RustJson $RustJson -WpfJson $OutputJson -OutputJson $ComparisonJson
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
exit 0
