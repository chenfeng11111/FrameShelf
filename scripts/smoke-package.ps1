#requires -Version 5.1
<#
.SYNOPSIS
    Smoke test the assembled portable package through scripts/run.ps1 (P5-13).

.DESCRIPTION
    Launches scripts/run.ps1 against an isolated copy of the legacy fixture
    library, waits for the FrameShelf main window, closes it gracefully and
    checks that the launcher exits with code 0. Real user data under
    %LOCALAPPDATA%\FrameShelf is never touched (LOCALAPPDATA is redirected).
#>
[CmdletBinding()]
param(
    [int]$WaitSeconds = 15
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Root = Join-Path $RepoRoot 'target\package-smoke'
$LocalAppData = Join-Path $Root 'localappdata'
$Library = Join-Path $Root 'Library'
$RunScript = Join-Path $PSScriptRoot 'run.ps1'
$Exe = Join-Path $RepoRoot 'dist\FrameShelf\frameshelf.exe'

function Write-Info([string]$Message) { Write-Host "[package-smoke] $Message" }

if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) {
    throw "Missing executable: $Exe (run scripts\build.ps1 first)."
}
if (-not (Test-Path -LiteralPath $RunScript -PathType Leaf)) {
    throw "Missing launcher script: $RunScript"
}

if (Test-Path -LiteralPath $Root) { Remove-Item -LiteralPath $Root -Recurse -Force }
New-Item -ItemType Directory -Force -Path $LocalAppData | Out-Null
$fixture = Join-Path $RepoRoot 'tests\fixtures\legacy-library'
Copy-Item -LiteralPath $fixture -Destination $Library -Recurse -Force

$windowsPowerShell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
if (-not (Test-Path -LiteralPath $windowsPowerShell -PathType Leaf)) {
    $windowsPowerShell = 'powershell.exe'
}

$oldLocal = $env:LOCALAPPDATA
$env:LOCALAPPDATA = $LocalAppData
$runner = $null
$app = $null
$started = Get-Date
try {
    $argsList = @(
        '-NoProfile',
        '-ExecutionPolicy', 'Bypass',
        '-File', ('"' + $RunScript + '"'),
        '--library', ('"' + $Library + '"')
    )
    $runner = Start-Process -FilePath $windowsPowerShell -ArgumentList $argsList -WorkingDirectory $RepoRoot -PassThru -WindowStyle Hidden

    $deadline = (Get-Date).AddSeconds($WaitSeconds)
    $title = ''
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 250
        $runner.Refresh()
        if ($runner.HasExited) {
            throw "scripts/run.ps1 exited before the main window appeared (exit code $($runner.ExitCode))."
        }
        if ($null -eq $app) {
            $app = Get-Process -Name 'frameshelf' -ErrorAction SilentlyContinue |
                Where-Object { $_.StartTime -ge $started.AddSeconds(-2) } |
                Select-Object -First 1
        }
        if ($null -ne $app) {
            $app.Refresh()
            if ($app.HasExited) { throw 'frameshelf.exe exited before the main window appeared.' }
            if ($app.MainWindowHandle -ne 0 -and -not [string]::IsNullOrWhiteSpace($app.MainWindowTitle)) {
                $title = $app.MainWindowTitle
                break
            }
        }
    }
    if ([string]::IsNullOrWhiteSpace($title)) {
        throw "Main window was not shown within $WaitSeconds seconds."
    }
    if ($title -notmatch 'FrameShelf') {
        throw "Unexpected main window title: $title"
    }

    # Let initial async load/render finish before sending WM_CLOSE; retry if the
    # first WM_CLOSE arrives while the window is still settling.
    for ($attempt = 0; $attempt -lt 5; $attempt++) {
        if ($attempt -eq 0) { Start-Sleep -Milliseconds 2500 } else { Start-Sleep -Milliseconds 1000 }
        $app.Refresh()
        if ($app.HasExited) { break }
        $null = $app.CloseMainWindow()
        if ($app.WaitForExit(5000)) { break }
    }
    if (-not $app.HasExited) {
        $app.Kill(); $app.WaitForExit()
        throw 'Process did not exit after WM_CLOSE retries.'
    }
    if (-not $runner.WaitForExit(10000)) {
        throw 'scripts/run.ps1 did not exit after frameshelf.exe closed.'
    }
    if ($runner.ExitCode -ne 0) { throw "scripts/run.ps1 exited with code $($runner.ExitCode)." }

    Write-Info "Window title: $title; run.ps1 exit code: 0"
    Write-Info 'Package smoke test passed'
    exit 0
} finally {
    if ($null -ne $app) {
        try {
            $app.Refresh()
            if (-not $app.HasExited) { $app.Kill(); $app.WaitForExit() }
        } catch { }
    }
    if ($null -ne $runner) {
        try {
            $runner.Refresh()
            if (-not $runner.HasExited) { $runner.Kill(); $runner.WaitForExit() }
        } catch { }
    }
    $env:LOCALAPPDATA = $oldLocal
}
