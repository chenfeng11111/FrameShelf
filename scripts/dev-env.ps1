#requires -Version 5.1
<#
.SYNOPSIS
    Enable project-local development tools in the current PowerShell session.

.DESCRIPTION
    Dot-source this script (affects only the current session; does not modify system PATH):
        . .\scripts\dev-env.ps1

    After activation:
      - Prepends target\tools\ffmpeg\bin (ffmpeg.exe / ffprobe.exe / ffplay.exe) to PATH
      - Prepends target\tools\mediainfo (MediaInfo.exe) to PATH
      - Sets FRAMESHELF_MEDIAINFO_DLL=target\mediainfo\libmediainfo.dll
#>

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$ffmpegBin = Join-Path $repoRoot 'target\tools\ffmpeg\bin'
$mediainfoCli = Join-Path $repoRoot 'target\tools\mediainfo'
$mediainfoDll = Join-Path $repoRoot 'target\mediainfo\libmediainfo.dll'

foreach ($dir in @($ffmpegBin, $mediainfoCli)) {
    if (-not (Test-Path -LiteralPath $dir)) {
        Write-Host "[dev-env][WARN] directory not found: $dir" -ForegroundColor Yellow
    }
}

$parts = @($ffmpegBin, $mediainfoCli)
if (-not [string]::IsNullOrWhiteSpace($env:PATH)) { $parts += $env:PATH }
$env:PATH = ($parts -join ';')

if (Test-Path -LiteralPath $mediainfoDll) {
    $env:FRAMESHELF_MEDIAINFO_DLL = $mediainfoDll
} else {
    Write-Host "[dev-env][WARN] MediaInfo native library not found: $mediainfoDll" -ForegroundColor Yellow
}

Write-Host "[dev-env] project-local tools enabled:"
Write-Host "[dev-env]   ffmpeg       = $ffmpegBin\ffmpeg.exe"
Write-Host "[dev-env]   ffprobe      = $ffmpegBin\ffprobe.exe"
Write-Host "[dev-env]   MediaInfo    = $mediainfoCli\MediaInfo.exe"
Write-Host "[dev-env]   MediaInfo DLL = $env:FRAMESHELF_MEDIAINFO_DLL"
