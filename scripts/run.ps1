#requires -Version 5.1
<#
.SYNOPSIS
    Run the assembled application from dist/FrameShelf/frameshelf.exe.

.PARAMETER AppArgs
    Arguments passed through to frameshelf.exe.
#>
[CmdletBinding()]
param(
    [Parameter(ValueFromRemainingArguments = $true)]
    [string[]]$AppArgs
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$appDir = Join-Path $RepoRoot 'dist\FrameShelf'
$exePath = Join-Path $appDir 'frameshelf.exe'

if (-not (Test-Path -LiteralPath $exePath)) {
    Write-Host "[run][ERROR] $exePath not found. Run scripts\build.ps1 first." -ForegroundColor Red
    exit 1
}

if (-not (Test-Path -LiteralPath (Join-Path $appDir 'libmpv-2.dll'))) {
    Write-Host "[run][WARN] libmpv-2.dll is missing from dist\FrameShelf\; video playback will fail until scripts\build-libmpv.ps1 produces it." -ForegroundColor Yellow
}

$previousLocation = Get-Location
try {
    Set-Location -LiteralPath $appDir
    $argsToPass = @()
    if ($null -ne $AppArgs) { $argsToPass = @($AppArgs) }
    & $exePath @argsToPass
    $exitCode = $LASTEXITCODE
    if ($null -eq $exitCode) { $exitCode = 0 }
    exit $exitCode
} finally {
    Set-Location -LiteralPath $previousLocation
}
