#requires -Version 5.1
<#
.SYNOPSIS
    Download and verify the pinned MediaInfo x64 native DLLs into target\mediainfo\.

.DESCRIPTION
    FrameShelf uses MediaInfo 26.10.0 native DLLs from the official NuGet package
    MediaInfo.Core.Native 26.10.0 (runtimes\win-x64\native\libmediainfo.dll and
    its sibling runtime DLLs). The nupkg is verified against a pinned SHA-256 and
    extracted into target\mediainfo\ so scripts\build.ps1 can stage them.

.PARAMETER Force
    Re-download even when the cached package already matches.
#>
[CmdletBinding()]
param(
    [switch]$Force
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

# Pinned MediaInfo.Core.Native NuGet package (must stay in sync with THIRD_PARTY_NOTICES.md).
$PackageId = 'mediainfo.core.native'
$PackageVersion = '26.10.0'
$Url = "https://api.nuget.org/v3-flatcontainer/$PackageId/$PackageVersion/$PackageId.$PackageVersion.nupkg"
$ExpectedSha256 = 'ebd5906e39bdc7ba17bf97ae4fa14e497d6430fa3c71a3b271406a49adbff00b'
$PackageName = "$PackageId.$PackageVersion.nupkg"

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$CacheDir = Join-Path $RepoRoot 'target\mediainfo-cache'
$PackagePath = Join-Path $CacheDir $PackageName
$ExtractDir = Join-Path $CacheDir 'extracted'
$OutDir = Join-Path $RepoRoot 'target\mediainfo'

function Write-Info([string]$Message) { Write-Host "[mediainfo] $Message" }

function Get-Sha256Lower([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

$curl = Get-Command curl.exe -ErrorAction SilentlyContinue
if ($null -eq $curl) {
    Write-Host '[mediainfo][ERROR] curl.exe not found in PATH.' -ForegroundColor Red
    exit 1
}

New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null

$needDownload = $Force -or -not (Test-Path -LiteralPath $PackagePath -PathType Leaf)
if (-not $needDownload) {
    if ((Get-Sha256Lower $PackagePath) -ne $ExpectedSha256) { $needDownload = $true }
}
if ($needDownload) {
    Write-Info "Downloading $Url"
    $temp = "$PackagePath.download"
    if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp -Force }
    & $curl.Source -L --fail --retry 5 --retry-all-errors --max-time 600 -o $temp $Url
    if ($LASTEXITCODE -ne 0) {
        if (Test-Path -LiteralPath $temp) { Remove-Item -LiteralPath $temp -Force }
        Write-Host "[mediainfo][ERROR] Download failed with exit code $LASTEXITCODE" -ForegroundColor Red
        exit 1
    }
    Move-Item -LiteralPath $temp -Destination $PackagePath -Force
}

$actual = Get-Sha256Lower $PackagePath
if ($actual -ne $ExpectedSha256) {
    Write-Host "[mediainfo][ERROR] SHA-256 mismatch for $PackageName" -ForegroundColor Red
    Write-Host "  expected: $ExpectedSha256" -ForegroundColor Red
    Write-Host "  actual:   $actual" -ForegroundColor Red
    exit 1
}
Write-Info "Package SHA-256 OK ($actual)"

if (Test-Path -LiteralPath $ExtractDir) { Remove-Item -LiteralPath $ExtractDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $ExtractDir | Out-Null
$zipCopy = Join-Path $CacheDir "$PackageId.$PackageVersion.zip"
Copy-Item -LiteralPath $PackagePath -Destination $zipCopy -Force
Expand-Archive -LiteralPath $zipCopy -DestinationPath $ExtractDir -Force
Remove-Item -LiteralPath $zipCopy -Force

$nativeDir = Join-Path $ExtractDir 'runtimes\win-x64\native'
if (-not (Test-Path -LiteralPath (Join-Path $nativeDir 'libmediainfo.dll') -PathType Leaf)) {
    Write-Host "[mediainfo][ERROR] libmediainfo.dll not found under $nativeDir" -ForegroundColor Red
    exit 1
}
if (Test-Path -LiteralPath $OutDir) { Remove-Item -LiteralPath $OutDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null

$copied = 0
foreach ($dll in @(Get-ChildItem -LiteralPath $nativeDir -File -Filter '*.dll' | Sort-Object Name)) {
    Copy-Item -LiteralPath $dll.FullName -Destination (Join-Path $OutDir $dll.Name) -Force
    $copied++
}
$version = (Get-Item -LiteralPath (Join-Path $OutDir 'libmediainfo.dll')).VersionInfo.FileVersion
Write-Info "Staged $copied x64 DLL(s) in target\mediainfo (libmediainfo.dll $version)"
exit 0
