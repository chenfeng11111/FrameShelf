#requires -Version 5.1
<#
.SYNOPSIS
    Verify release materials, pinned libmpv hashes and assembled package contents.

.DESCRIPTION
    Checks performed:
      1. Root LICENSE contains the GPLv2 text; README/docs mention "or later".
      2. THIRD_PARTY_NOTICES.md exists and mentions mpv / FFmpeg / source provision.
      3. licenses/ contains the required mpv / FFmpeg / Rune license texts.
      4. If target/libmpv/libmpv-2.dll exists, its SHA-256 matches third_party/versions.lock.
      5. If dist/FrameShelf/ exists, checks frameshelf.exe, libmpv-2.dll (hash),
         MediaInfo native DLL and copied license / notice files.

    Missing MediaInfo DLL / partial package is reported as a warning when
    -AllowIncomplete is passed (CI smoke), otherwise it is an error.

.PARAMETER DistDir
    Package directory to verify. Defaults to <repo>\dist\FrameShelf.

.PARAMETER AllowIncomplete
    Allow a package without MediaInfo native DLL (CI smoke builds).

.PARAMETER SourceOnly
    Only verify repository license materials and pinned libmpv staging; skip dist checks.
#>
[CmdletBinding()]
param(
    [string]$DistDir = '',
    [switch]$AllowIncomplete,
    [switch]$SourceOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if ([string]::IsNullOrWhiteSpace($DistDir)) {
    $DistDir = Join-Path $RepoRoot 'dist\FrameShelf'
}

$errors = New-Object System.Collections.Generic.List[string]
$warnings = New-Object System.Collections.Generic.List[string]

function Write-Info([string]$Message) {
    Write-Host "[verify] $Message"
}

function Write-WarnLine([string]$Message) {
    Write-Host "[verify][WARN] $Message" -ForegroundColor Yellow
    $script:warnings.Add($Message)
}

function Add-Error([string]$Message) {
    Write-Host "[verify][ERROR] $Message" -ForegroundColor Red
    $script:errors.Add($Message)
}

function Get-Sha256Lower([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Require-File([string]$Path, [string]$Label) {
    if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
        Add-Error "$Label is missing: $Path"
        return $false
    }
    return $true
}

Push-Location $RepoRoot
try {
    # -----------------------------------------------------------------------
    # 1. Repository license materials
    # -----------------------------------------------------------------------
    Write-Info "Checking repository license materials"

    $licensePath = Join-Path $RepoRoot 'LICENSE'
    if (Require-File $licensePath 'Root LICENSE') {
        $licenseText = Get-Content -LiteralPath $licensePath -Raw
        if ($licenseText -notmatch 'GNU GENERAL PUBLIC LICENSE' -or $licenseText -notmatch 'Version 2') {
            Add-Error 'Root LICENSE does not look like the GPLv2 text.'
        }
    }

    $readmePath = Join-Path $RepoRoot 'README.md'
    if (Require-File $readmePath 'README.md') {
        $readmeText = Get-Content -LiteralPath $readmePath -Raw
        if ($readmeText -notmatch 'GPL-2\.0-or-later|or later') {
            Write-WarnLine 'README.md does not mention "GPL-2.0-or-later" / "or later".'
        }
    }

    $noticesPath = Join-Path $RepoRoot 'THIRD_PARTY_NOTICES.md'
    if (Require-File $noticesPath 'THIRD_PARTY_NOTICES.md') {
        $noticesText = Get-Content -LiteralPath $noticesPath -Raw
        foreach ($needle in @('mpv', 'FFmpeg', 'GPL', 'libmpv')) {
            if ($noticesText -notmatch [regex]::Escape($needle)) {
                Add-Error "THIRD_PARTY_NOTICES.md does not mention '$needle'."
            }
        }
    }

    $requiredLicenseFiles = @(
        'licenses/README.md',
        'licenses/mpv/LICENSE.GPL',
        'licenses/mpv/LICENSE.LGPL',
        'licenses/mpv/Copyright',
        'licenses/ffmpeg/COPYING.GPLv2',
        'licenses/ffmpeg/COPYING.GPLv3',
        'licenses/ffmpeg/COPYING.LGPLv2.1',
        'licenses/ffmpeg/COPYING.LGPLv3',
        'licenses/ffmpeg/LICENSE.md',
        'licenses/rune/LICENSE',
        'licenses/skia/LICENSE',
        'licenses/mediainfo/LICENSE',
        'licenses/rusqlite/LICENSE',
        'licenses/rusqlite/LICENSE-libsqlite3-sys',
        'licenses/windows-rs/license-mit',
        'licenses/windows-rs/license-apache-2.0',
        'licenses/image/LICENSE-MIT',
        'licenses/image/LICENSE-APACHE',
        'licenses/serde/LICENSE-MIT',
        'licenses/serde/LICENSE-APACHE',
        'licenses/serde_json/LICENSE-MIT',
        'licenses/serde_json/LICENSE-APACHE',
        'licenses/thiserror/LICENSE-MIT',
        'licenses/thiserror/LICENSE-APACHE',
        'licenses/libloading/LICENSE'
    )
    foreach ($rel in $requiredLicenseFiles) {
        Require-File (Join-Path $RepoRoot $rel) "License file $rel" | Out-Null
    }

    # -----------------------------------------------------------------------
    # 2. Pinned libmpv hash
    # -----------------------------------------------------------------------
    $lockPath = Join-Path $RepoRoot 'third_party\versions.lock'
    $pinnedLibmpvSha = $null
    if (Require-File $lockPath 'third_party/versions.lock') {
        $lock = Get-Content -LiteralPath $lockPath -Raw -Encoding UTF8 | ConvertFrom-Json
        $entry = @($lock.artifact.files | Where-Object { $_.path -eq 'libmpv-2.dll' }) | Select-Object -First 1
        if ($null -eq $entry) {
            Add-Error 'third_party/versions.lock has no libmpv-2.dll entry.'
        } else {
            $pinnedLibmpvSha = ([string]$entry.sha256).ToLowerInvariant()
            Write-Info "Pinned libmpv-2.dll sha256: $pinnedLibmpvSha ($($lock.provider.releaseTag))"
        }
    }

    $stagedDll = Join-Path $RepoRoot 'target\libmpv\libmpv-2.dll'
    if (Test-Path -LiteralPath $stagedDll -PathType Leaf) {
        if ($null -ne $pinnedLibmpvSha) {
            $actual = Get-Sha256Lower $stagedDll
            if ($actual -ne $pinnedLibmpvSha) {
                Add-Error "Staged target/libmpv/libmpv-2.dll hash mismatch: $actual"
            } else {
                Write-Info "Staged target/libmpv/libmpv-2.dll matches versions.lock"
            }
        }
    } else {
        Write-Info 'target/libmpv/libmpv-2.dll not staged; skipping staged hash check'
    }

    # -----------------------------------------------------------------------
    # 3. Assembled package
    # -----------------------------------------------------------------------
    if ($SourceOnly) {
        Write-Info 'SourceOnly specified; skipping dist/FrameShelf checks'
    } elseif (-not (Test-Path -LiteralPath $DistDir -PathType Container)) {
        if ($AllowIncomplete) {
            Write-WarnLine "Package directory not found (skipped): $DistDir"
        } else {
            Add-Error "Package directory not found: $DistDir (run scripts/build.ps1 first)"
        }
    } else {
        Write-Info "Checking package: $DistDir"

        $exePath = Join-Path $DistDir 'frameshelf.exe'
        if (Require-File $exePath 'frameshelf.exe') {
            $versionInfo = (Get-Item -LiteralPath $exePath).VersionInfo
            if ([string]::IsNullOrWhiteSpace($versionInfo.ProductName) -or [string]::IsNullOrWhiteSpace($versionInfo.FileVersion)) {
                Add-Error 'Package frameshelf.exe has no embedded version information.'
            } else {
                Write-Info "Package frameshelf.exe version: $($versionInfo.ProductName) $($versionInfo.FileVersion)"
            }
        }

        $packagedDll = Join-Path $DistDir 'libmpv-2.dll'
        if (Require-File $packagedDll 'libmpv-2.dll') {
            if ($null -ne $pinnedLibmpvSha) {
                $actual = Get-Sha256Lower $packagedDll
                if ($actual -ne $pinnedLibmpvSha) {
                    Add-Error "Package libmpv-2.dll hash mismatch: $actual"
                } else {
                    Write-Info 'Package libmpv-2.dll matches versions.lock'
                }
            }
        }

        Require-File (Join-Path $DistDir 'LICENSE') 'Package LICENSE' | Out-Null
        Require-File (Join-Path $DistDir 'THIRD_PARTY_NOTICES.md') 'Package THIRD_PARTY_NOTICES.md' | Out-Null
        foreach ($rel in $requiredLicenseFiles) {
            $packageRel = $rel
            Require-File (Join-Path $DistDir $packageRel) "Package license file $packageRel" | Out-Null
        }

        $mediaInfoDlls = @(Get-ChildItem -LiteralPath $DistDir -Filter '*mediainfo*.dll' -File -ErrorAction SilentlyContinue)
        if ($mediaInfoDlls.Count -eq 0) {
            if ($AllowIncomplete) {
                Write-WarnLine 'Package has no MediaInfo native DLL (allowed by -AllowIncomplete).'
            } else {
                Add-Error 'Package has no MediaInfo native DLL.'
            }
        } else {
            Write-Info "Package MediaInfo native DLL present: $($mediaInfoDlls[0].Name)"
            $cryptoDll = Join-Path $DistDir 'libcrypto-4-x64.dll'
            if (-not (Test-Path -LiteralPath $cryptoDll -PathType Leaf)) {
                Add-Error 'Package libmediainfo.dll dependency libcrypto-4-x64.dll is missing.'
            } else {
                Write-Info 'Package MediaInfo dependency libcrypto-4-x64.dll present'
            }
        }

        $sourcesDir = Join-Path $RepoRoot 'dist\sources'
        if (-not (Test-Path -LiteralPath $sourcesDir -PathType Container)) {
            if ($AllowIncomplete) {
                Write-WarnLine 'dist/sources/ source bundle not present (allowed by -AllowIncomplete).'
            } else {
                Add-Error 'dist/sources/ source bundle is missing (run scripts/package-sources.ps1).'
            }
        }
    }

    Write-Host ''
    if ($warnings.Count -gt 0) {
        Write-Info "Completed with $($warnings.Count) warning(s)"
    }
    if ($errors.Count -gt 0) {
        Write-Host "[verify][FAILED] $($errors.Count) error(s):" -ForegroundColor Red
        foreach ($item in $errors) { Write-Host "  - $item" -ForegroundColor Red }
        exit 1
    }
    Write-Info 'Release verification passed'
    exit 0
} finally {
    Pop-Location
}
