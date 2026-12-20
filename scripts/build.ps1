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

.PARAMETER VCRuntimeDir
    Optional directory containing the x64 Microsoft.VC143.CRT runtime DLLs
    (msvcp140.dll, vcruntime140.dll, vcruntime140_1.dll). When omitted the
    script discovers the newest Visual Studio VC Redist directory.

.PARAMETER Zip
    Also create dist/FrameShelf-<version>-win64.zip and its .sha256 file.
#>
[CmdletBinding()]
param(
    [switch]$AllowIncomplete,
    [string]$MediaInfoDir = '',
    [string]$VCRuntimeDir = '',
    [switch]$Zip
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

function Test-VCRuntimeDir([string]$Dir) {
    if ([string]::IsNullOrWhiteSpace($Dir)) { return $false }
    foreach ($name in @('msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll')) {
        if (-not (Test-Path -LiteralPath (Join-Path $Dir $name) -PathType Leaf)) { return $false }
    }
    return $true
}

function Find-VCRuntimeDir([string]$ExplicitDir) {
    if (-not [string]::IsNullOrWhiteSpace($ExplicitDir)) {
        if (Test-VCRuntimeDir $ExplicitDir) { return (Resolve-Path -LiteralPath $ExplicitDir).Path }
        return $null
    }

    $candidates = New-Object System.Collections.Generic.List[string]
    if (-not [string]::IsNullOrWhiteSpace($env:VCToolsRedistDir)) {
        $candidates.Add((Join-Path $env:VCToolsRedistDir 'x64\Microsoft.VC143.CRT'))
    }
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio\Installer\vswhere.exe'
    if (Test-Path -LiteralPath $vswhere -PathType Leaf) {
        $installs = @(& $vswhere -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null)
        foreach ($install in $installs) {
            if ([string]::IsNullOrWhiteSpace($install)) { continue }
            $redistRoot = Join-Path $install.Trim() 'VC\Redist\MSVC'
            if (-not (Test-Path -LiteralPath $redistRoot -PathType Container)) { continue }
            foreach ($versionDir in @(Get-ChildItem -LiteralPath $redistRoot -Directory | Sort-Object Name -Descending)) {
                $candidates.Add((Join-Path $versionDir.FullName 'x64\Microsoft.VC143.CRT'))
            }
        }
    }
    foreach ($pattern in @(
        'C:\Program Files\Microsoft Visual Studio\2022\*\VC\Redist\MSVC\*\x64\Microsoft.VC143.CRT',
        'C:\Program Files (x86)\Microsoft Visual Studio\2022\*\VC\Redist\MSVC\*\x64\Microsoft.VC143.CRT')) {
        foreach ($dir in @(Get-Item -Path $pattern -ErrorAction SilentlyContinue | Sort-Object FullName -Descending)) {
            $candidates.Add($dir.FullName)
        }
    }
    foreach ($candidate in $candidates) {
        if (Test-VCRuntimeDir $candidate) { return (Resolve-Path -LiteralPath $candidate).Path }
    }
    return $null
}

Push-Location $RepoRoot
$stageDir = $null
$backupDir = $null
$zipTemp = $null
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
    # 3b. Microsoft Visual C++ Runtime (x64) for clean Windows environments
    # -----------------------------------------------------------------------
    $resolvedVcDir = Find-VCRuntimeDir $VCRuntimeDir
    if ($null -ne $resolvedVcDir) {
        foreach ($rtName in @('msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll')) {
            $rtSrc = Join-Path $resolvedVcDir $rtName
            Copy-Item -LiteralPath $rtSrc -Destination (Join-Path $outDir $rtName) -Force
            $rtVersion = (Get-Item -LiteralPath $rtSrc).VersionInfo.FileVersion
            Write-Info "Copied VC Runtime $rtName ($rtVersion) from $resolvedVcDir"
        }
    } else {
        $missing.Add('VC++ Runtime x64 DLLs (msvcp140.dll, vcruntime140.dll, vcruntime140_1.dll)')
        Write-Warn 'Visual C++ x64 Runtime DLLs were not found. Install the MSVC redistributable files or pass -VCRuntimeDir <dir>.'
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

    # ZIP (DOS) timestamps cannot represent files older than 1980 (some upstream
    # license texts carry 1970 mtimes); clamp those timestamps in the staged copy.
    $minZipTime = [datetime]'1980-01-02'
    foreach ($oldFile in @(Get-ChildItem -LiteralPath $outDir -Recurse -File -Force | Where-Object { $_.LastWriteTime -lt $minZipTime })) {
        try { $oldFile.LastWriteTime = $minZipTime } catch { }
    }
    foreach ($oldDir in @(Get-ChildItem -LiteralPath $outDir -Recurse -Directory -Force | Where-Object { $_.LastWriteTime -lt $minZipTime } | Sort-Object FullName -Descending)) {
        try { $oldDir.LastWriteTime = $minZipTime } catch { }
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

    if ($Zip) {
        $versionText = [string]$exeInfo.FileVersion
        if ([string]::IsNullOrWhiteSpace($versionText)) { $versionText = 'dev' }
        $versionText = $versionText.Trim()
        # 用户可见版本使用两位式 major.minor（例如 1.0 / 1.1 / 1.10）。
        $versionParts = @($versionText.Split('.'))
        if ($versionParts.Count -ge 2) {
            $versionText = "$($versionParts[0]).$($versionParts[1])"
        }
        $zipName = "FrameShelf-$versionText-win64.zip"
        $zipPath = Join-Path $distRoot $zipName
        $zipTemp = Join-Path $distRoot ".$zipName.$runId.tmp.zip"
        if (Test-Path -LiteralPath $zipTemp) { Remove-Item -LiteralPath $zipTemp -Force }
        Write-Info "Creating portable zip $zipName"
        Compress-Archive -Path $finalDir -DestinationPath $zipTemp -CompressionLevel Optimal
        Move-Item -LiteralPath $zipTemp -Destination $zipPath -Force
        $zipTemp = $null
        $zipHash = Get-Sha256Lower $zipPath
        $hashPath = "$zipPath.sha256"
        [System.IO.File]::WriteAllText($hashPath, "$zipHash  $zipName`n", (New-Object System.Text.UTF8Encoding($false)))
        Write-Info "Portable zip ready: $zipPath (sha256 $zipHash)"
    }

    Write-Info "Package complete: $finalDir"
    exit 0
} finally {
    if ($null -ne $stageDir -and (Test-Path -LiteralPath $stageDir)) {
        Remove-Item -LiteralPath $stageDir -Recurse -Force -ErrorAction SilentlyContinue
    }
    if ($null -ne $zipTemp -and (Test-Path -LiteralPath $zipTemp)) {
        Remove-Item -LiteralPath $zipTemp -Force -ErrorAction SilentlyContinue
    }
    Pop-Location
}
