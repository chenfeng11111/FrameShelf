#requires -Version 5.1
<#
.SYNOPSIS
    Build frameshelf-app in release mode and atomically assemble dist/FrameShelf/.

.DESCRIPTION
    Steps:
      1. cargo build --release -p frameshelf-app
      2. Refresh dist/sources/ (scripts/package-sources.ps1) and stage it under sources/
      3. Stage the executable and every DLL found under target/libmpv/
      4. Stage any MediaInfo native DLL found under target/mediainfo/ or
         target/native/ (or -MediaInfoDir) together with its sibling runtime DLLs
      5. Stage LICENSE, licenses/, THIRD_PARTY_NOTICES.md and version information
      6. Replace dist/FrameShelf/ atomically only after the staged package is complete
         (unless -AllowIncomplete is passed, an incomplete build leaves any existing
         dist/FrameShelf/ untouched and exits with code 2)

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
$stageDir = $null
$backupDir = $null
$swapped = $false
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
    # 1b. Refresh the corresponding source bundle (GPL source provision)
    # -----------------------------------------------------------------------
    $sourcesScript = Join-Path $RepoRoot 'scripts\package-sources.ps1'
    if (-not (Test-Path -LiteralPath $sourcesScript -PathType Leaf)) {
        Stop-WithError "Missing source bundle script: $sourcesScript"
    }
    $windowsPowerShell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
    if (-not (Test-Path -LiteralPath $windowsPowerShell -PathType Leaf)) {
        $windowsPowerShell = 'powershell.exe'
    }
    Write-Info "Refreshing dist/sources/ via scripts/package-sources.ps1"
    & $windowsPowerShell -NoProfile -ExecutionPolicy Bypass -File $sourcesScript
    if ($LASTEXITCODE -ne 0) {
        Stop-WithError "scripts/package-sources.ps1 failed with exit code $LASTEXITCODE" $LASTEXITCODE
    }

    # -----------------------------------------------------------------------
    # 2. Prepare staging directory (dist/FrameShelf is replaced atomically at the end)
    # -----------------------------------------------------------------------
    $distRoot = Join-Path $RepoRoot 'dist'
    $finalDir = Join-Path $distRoot 'FrameShelf'
    $runId = [Guid]::NewGuid().ToString('N')
    $stageDir = Join-Path $distRoot ".FrameShelf.staging-$runId"
    $backupDir = Join-Path $distRoot ".FrameShelf.backup-$runId"
    New-Item -ItemType Directory -Force -Path $stageDir | Out-Null
    $outDir = $stageDir

    $missing = New-Object System.Collections.Generic.List[string]

    Copy-Item -LiteralPath $exePath -Destination (Join-Path $outDir 'frameshelf.exe') -Force
    $exeInfo = (Get-Item -LiteralPath (Join-Path $outDir 'frameshelf.exe')).VersionInfo
    Write-Info "Copied executable frameshelf.exe ($($exeInfo.ProductName) $($exeInfo.FileVersion))"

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
        Write-Info "Copied licenses/ ($($licenseFiles.Count) file(s))"
    } else {
        $missing.Add('licenses/')
        Write-Warn "licenses/ directory is missing."
    }

    $notices = Join-Path $RepoRoot 'THIRD_PARTY_NOTICES.md'
    if (Test-Path -LiteralPath $notices) {
        Copy-Item -LiteralPath $notices -Destination (Join-Path $outDir 'THIRD_PARTY_NOTICES.md') -Force
        Write-Info "Copied THIRD_PARTY_NOTICES.md"
    } else {
        $missing.Add('THIRD_PARTY_NOTICES.md')
        Write-Warn "THIRD_PARTY_NOTICES.md is missing."
    }

    # -----------------------------------------------------------------------
    # 5b. Corresponding source bundle (mpv / FFmpeg / mpv-winbuild-cmake + licenses)
    # -----------------------------------------------------------------------
    $sourcesDir = Join-Path $RepoRoot 'dist\sources'
    if (Test-Path -LiteralPath $sourcesDir -PathType Container) {
        $destSources = Join-Path $outDir 'sources'
        Copy-Item -LiteralPath $sourcesDir -Destination $destSources -Recurse -Force
        $sourceFiles = @(Get-ChildItem -LiteralPath $destSources -Recurse -File)
        Write-Info "Copied sources/ ($($sourceFiles.Count) file(s))"
        if (-not (Test-Path -LiteralPath (Join-Path $destSources 'SHA256SUMS'))) {
            $missing.Add('sources/SHA256SUMS')
            Write-Warn "sources/SHA256SUMS is missing from the staged package."
        }
    } else {
        $missing.Add('sources/ corresponding source bundle')
        Write-Warn "dist/sources/ is missing; run scripts/package-sources.ps1 first."
    }

    # -----------------------------------------------------------------------
    # 6. Summary
    # -----------------------------------------------------------------------
    Write-Host ""
    Write-Info "Assembled files (staged for dist/FrameShelf):"
    $allFiles = @(Get-ChildItem -LiteralPath $outDir -Recurse -File | Sort-Object FullName)
    foreach ($file in $allFiles) {
        $rel = $file.FullName.Substring($outDir.Length).TrimStart('\').Replace('\', '/')
        $hash = Get-Sha256Lower $file.FullName
        Write-Host ("  {0,-58} {1,10} bytes  sha256:{2}" -f $rel, $file.Length, $hash)
    }

    if ($missing.Count -gt 0) {
        Write-Host ""
        Write-Warn "Release assembly is INCOMPLETE. Missing native/notice/source artifacts ($($missing.Count)):"
        foreach ($item in $missing) { Write-Warn "  - $item" }
        if (-not $AllowIncomplete) {
            Write-Host "[build][INCOMPLETE] dist/FrameShelf/ was NOT replaced (staging discarded, exit code 2)." -ForegroundColor Red
            exit 2
        }
        Write-Warn "-AllowIncomplete specified: replacing dist/FrameShelf/ with incomplete package and exiting 0."
    }

    # -----------------------------------------------------------------------
    # 7. Atomically swap staging into dist/FrameShelf
    # -----------------------------------------------------------------------
    $hadExisting = Test-Path -LiteralPath $finalDir
    if ($hadExisting) {
        [System.IO.Directory]::Move($finalDir, $backupDir)
    }
    try {
        [System.IO.Directory]::Move($stageDir, $finalDir)
    } catch {
        if ($hadExisting -and -not (Test-Path -LiteralPath $finalDir) -and (Test-Path -LiteralPath $backupDir)) {
            [System.IO.Directory]::Move($backupDir, $finalDir)
        }
        throw
    }
    $swapped = $true
    $stageDir = $null
    if ($hadExisting) {
        try {
            Remove-Item -LiteralPath $backupDir -Recurse -Force
            $backupDir = $null
        } catch {
            Write-Warn "Old package backup could not be removed: $backupDir ($($_.Exception.Message))"
        }
    }

    Write-Info "Package complete: $finalDir"
    exit 0
} finally {
    if ($null -ne $stageDir -and (Test-Path -LiteralPath $stageDir)) {
        Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue
    }
    Pop-Location
}
