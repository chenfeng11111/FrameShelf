#requires -Version 5.1
<#
.SYNOPSIS
    Build frameshelf-app in release mode and assemble dist/FrameShelf/.

.DESCRIPTION
    Steps:
      1. cargo build --release -p frameshelf-app
      2. Copy the executable into dist/FrameShelf/
      3. Copy every DLL found under target/libmpv/ (including libmpv-2.dll)
      4. Copy any MediaInfo native DLL found under target/mediainfo/ or
         target/native/ (or -MediaInfoDir)
      5. Copy LICENSE, licenses/, THIRD_PARTY_NOTICES.md

    Missing native artifacts (libmpv-2.dll, MediaInfo DLL) are reported with
    explicit [WARN] lines. By default the script exits with code 2 when the
    assembled directory is incomplete, so CI cannot mistake it for a release.
    Use -AllowIncomplete to exit 0 anyway (e.g. Phase 0 scaffolding checks).

.PARAMETER AllowIncomplete
    Exit 0 even when native DLLs are missing (warnings are still printed).

.PARAMETER MediaInfoDir
    Optional directory to search for MediaInfo*.dll before the default paths.
#>
[CmdletBinding()]
param(
    [switch]$AllowIncomplete,
    [string]$MediaInfoDir = ''
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

function Write-Info([string]$Message) {
    Write-Host "[build] $Message"
}

function Write-Warn([string]$Message) {
    Write-Host "[build][WARN] $Message" -ForegroundColor Yellow
}

function Stop-WithError([string]$Message, [int]$Code = 1) {
    Write-Host "[build][ERROR] $Message" -ForegroundColor Red
    exit $Code
}

function Get-Sha256Lower([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

Push-Location $RepoRoot
try {
    # -----------------------------------------------------------------------
    # 1. cargo build
    # -----------------------------------------------------------------------
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if ($null -eq $cargo) {
        Stop-WithError "cargo not found in PATH. Install the Rust toolchain (MSVC) and retry."
    }
    Write-Info "cargo build --release -p frameshelf-app"
    & $cargo.Source build --release -p frameshelf-app
    if ($LASTEXITCODE -ne 0) {
        Stop-WithError "cargo build failed with exit code $LASTEXITCODE" $LASTEXITCODE
    }

    $exePath = Join-Path $RepoRoot 'target\release\frameshelf.exe'
    if (-not (Test-Path -LiteralPath $exePath)) {
        Stop-WithError "Expected executable not found: $exePath"
    }

    # -----------------------------------------------------------------------
    # 2. Prepare dist/FrameShelf
    # -----------------------------------------------------------------------
    $distRoot = Join-Path $RepoRoot 'dist'
    $outDir = Join-Path $distRoot 'FrameShelf'
    if (Test-Path -LiteralPath $outDir) {
        Remove-Item -LiteralPath $outDir -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $outDir | Out-Null

    $missing = New-Object System.Collections.Generic.List[string]
    $copied = New-Object System.Collections.Generic.List[string]

    Copy-Item -LiteralPath $exePath -Destination (Join-Path $outDir 'frameshelf.exe') -Force
    $copied.Add('frameshelf.exe')
    Write-Info "Copied executable frameshelf.exe"

    # -----------------------------------------------------------------------
    # 3. Native DLLs from target/libmpv/
    # -----------------------------------------------------------------------
    $libmpvDir = Join-Path $RepoRoot 'target\libmpv'
    $copiedLibmpvDlls = 0
    if (Test-Path -LiteralPath $libmpvDir) {
        $nativeDlls = @(Get-ChildItem -LiteralPath $libmpvDir -Filter '*.dll' -File -Recurse | Sort-Object FullName)
        foreach ($dll in $nativeDlls) {
            $rel = $dll.FullName.Substring($libmpvDir.Length).TrimStart('\')
            $dest = Join-Path $outDir $rel
            $parent = Split-Path -Parent $dest
            if (-not (Test-Path -LiteralPath $parent)) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
            Copy-Item -LiteralPath $dll.FullName -Destination $dest -Force
            $copied.Add($rel.Replace('\', '/'))
            $copiedLibmpvDlls++
        }
        Write-Info "Copied $copiedLibmpvDlls native DLL(s) from target/libmpv/"
    } else {
        Write-Warn "Directory target/libmpv/ does not exist."
    }
    if (-not (Test-Path -LiteralPath (Join-Path $outDir 'libmpv-2.dll'))) {
        $msg = 'libmpv-2.dll is missing from dist/FrameShelf/. Run scripts/fetch-libmpv.ps1 to download and verify the pinned prebuilt libmpv.'
        $missing.Add('libmpv-2.dll')
        Write-Warn $msg
    }

    # -----------------------------------------------------------------------
    # 4. MediaInfo native library (if present)
    # -----------------------------------------------------------------------
    $searchDirs = New-Object System.Collections.Generic.List[string]
    if (-not [string]::IsNullOrWhiteSpace($MediaInfoDir)) { $searchDirs.Add($MediaInfoDir) }
    $searchDirs.Add((Join-Path $RepoRoot 'target\mediainfo'))
    $searchDirs.Add((Join-Path $RepoRoot 'target\native'))
    $mediaInfoDirs = New-Object System.Collections.Generic.List[string]
    $seenMediaInfoDir = @{}
    foreach ($dir in $searchDirs) {
        if ([string]::IsNullOrWhiteSpace($dir)) { continue }
        if (-not (Test-Path -LiteralPath $dir)) { continue }
        $found = @(Get-ChildItem -LiteralPath $dir -Filter '*mediainfo*.dll' -File -Recurse -ErrorAction SilentlyContinue | Sort-Object FullName)
        foreach ($file in $found) {
            $dirKey = $file.DirectoryName.ToLowerInvariant()
            if (-not $seenMediaInfoDir.ContainsKey($dirKey)) {
                $seenMediaInfoDir[$dirKey] = $true
                $mediaInfoDirs.Add($file.DirectoryName)
            }
        }
    }
    $copiedMediaInfo = $false
    $seenCopiedName = @{}
    foreach ($dir in $mediaInfoDirs) {
        # Copy libmediainfo.dll together with its sibling runtime DLLs
        # (e.g. libcrypto-4-x64.dll, brotli*.dll, libcurl/libssl/libssh2).
        $dlls = @(Get-ChildItem -LiteralPath $dir -Filter '*.dll' -File -ErrorAction SilentlyContinue | Sort-Object Name)
        foreach ($dll in $dlls) {
            $key = $dll.Name.ToLowerInvariant()
            if ($seenCopiedName.ContainsKey($key)) { continue }
            $seenCopiedName[$key] = $true
            Copy-Item -LiteralPath $dll.FullName -Destination (Join-Path $outDir $dll.Name) -Force
            $copied.Add($dll.Name)
            if ($dll.Name -match 'mediainfo') {
                $copiedMediaInfo = $true
                Write-Info "Copied MediaInfo native library $($dll.Name) from $dir"
            } else {
                Write-Info "Copied MediaInfo dependency DLL $($dll.Name) from $dir"
            }
        }
    }
    if (-not $copiedMediaInfo) {
        $searched = (@($searchDirs | Where-Object { $_ -and (Test-Path -LiteralPath $_) }) -join ', ')
        if ([string]::IsNullOrWhiteSpace($searched)) { $searched = 'target\mediainfo, target\native (none exist)' }
        $missing.Add('MediaInfo native library')
        Write-Warn "No MediaInfo native library (MediaInfo*.dll) found under: $searched. Metadata FFI will be unavailable until the library is provided (or, if MediaInfo is linked statically, update this script)."
    }

    # -----------------------------------------------------------------------
    # 5. License texts and third-party notices
    # -----------------------------------------------------------------------
    $licenseSource = Join-Path $RepoRoot 'LICENSE'
    if (Test-Path -LiteralPath $licenseSource) {
        Copy-Item -LiteralPath $licenseSource -Destination (Join-Path $outDir 'LICENSE') -Force
        $copied.Add('LICENSE')
        Write-Info "Copied LICENSE"
    } else {
        $missing.Add('LICENSE')
        Write-Warn "Root LICENSE file is missing."
    }

    $licensesDir = Join-Path $RepoRoot 'licenses'
    if (Test-Path -LiteralPath $licensesDir) {
        $destLic = Join-Path $outDir 'licenses'
        Copy-Item -LiteralPath $licensesDir -Destination $destLic -Recurse -Force
        Get-ChildItem -LiteralPath $destLic -Recurse -File -Filter '.gitkeep' -ErrorAction SilentlyContinue | Remove-Item -Force
        $licenseFiles = @(Get-ChildItem -LiteralPath $destLic -Recurse -File)
        foreach ($f in $licenseFiles) {
            $copied.Add(('licenses/' + $f.FullName.Substring($destLic.Length).TrimStart('\').Replace('\', '/')))
        }
        Write-Info "Copied licenses/ ($($licenseFiles.Count) file(s))"
    } else {
        $missing.Add('licenses/')
        Write-Warn "licenses/ directory is missing."
    }

    $notices = Join-Path $RepoRoot 'THIRD_PARTY_NOTICES.md'
    if (Test-Path -LiteralPath $notices) {
        Copy-Item -LiteralPath $notices -Destination (Join-Path $outDir 'THIRD_PARTY_NOTICES.md') -Force
        $copied.Add('THIRD_PARTY_NOTICES.md')
        Write-Info "Copied THIRD_PARTY_NOTICES.md"
    } else {
        $missing.Add('THIRD_PARTY_NOTICES.md')
        Write-Warn "THIRD_PARTY_NOTICES.md is missing."
    }

    # -----------------------------------------------------------------------
    # 6. Summary
    # -----------------------------------------------------------------------
    Write-Host ""
    Write-Info "Assembled files in ${outDir}:"
    $allFiles = @(Get-ChildItem -LiteralPath $outDir -Recurse -File | Sort-Object FullName)
    foreach ($file in $allFiles) {
        $rel = $file.FullName.Substring($outDir.Length).TrimStart('\').Replace('\', '/')
        $hash = Get-Sha256Lower $file.FullName
        Write-Host ("  {0,-48} {1,10} bytes  sha256:{2}" -f $rel, $file.Length, $hash)
    }

    if ($missing.Count -gt 0) {
        Write-Host ""
        Write-Warn "Release assembly is INCOMPLETE. Missing native/notice artifacts ($($missing.Count)):"
        foreach ($item in $missing) { Write-Warn "  - $item" }
        if ($AllowIncomplete) {
            Write-Warn "-AllowIncomplete specified: exiting 0 although dist/FrameShelf/ is not a complete release."
            exit 0
        }
        Write-Host "[build][INCOMPLETE] dist/FrameShelf/ was assembled but is NOT a complete release (exit code 2)." -ForegroundColor Red
        exit 2
    }

    Write-Info "Package complete: $outDir"
    exit 0
} finally {
    Pop-Location
}
