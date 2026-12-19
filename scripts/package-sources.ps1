#requires -Version 5.1
<#
.SYNOPSIS
    Archive the pinned mpv and FFmpeg sources, build instructions, license
    texts and patches into dist/sources/ to satisfy GPLv2+ source-provision.

.DESCRIPTION
    Reads third_party/versions.lock (JSON), downloads each component's source
    archive from the URLs pinned there, verifies the pinned SHA-256, and
    assembles a self-contained source bundle under dist/sources/.

    A pre-fetched cache directory can be supplied via -CacheDir (or the
    FRAMESHELF_SOURCE_CACHE environment variable), e.g. on CI. Cached files are
    still verified against the pinned SHA-256 before being copied.

.PARAMETER OutputDir
    Destination directory. Defaults to <repo>\dist\sources (git-ignored).

.PARAMETER CacheDir
    Optional directory with previously downloaded archives named as in
    versions.lock (sourceArchiveName).

.PARAMETER Force
    Re-download archives even if valid copies already exist in OutputDir.

.PARAMETER VerifyOnly
    Do not download or modify anything; only verify that the archives and
    required files already exist in OutputDir and match versions.lock.
#>
[CmdletBinding()]
param(
    [string]$OutputDir = '',
    [string]$CacheDir = $env:FRAMESHELF_SOURCE_CACHE,
    [switch]$Force,
    [switch]$VerifyOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$LockPath = Join-Path $RepoRoot 'third_party\versions.lock'
if ([string]::IsNullOrWhiteSpace($OutputDir)) {
    $OutputDir = Join-Path $RepoRoot 'dist\sources'
}
$OutputDir = [System.IO.Path]::GetFullPath($OutputDir)

function Write-Info([string]$Message) {
    Write-Host "[sources] $Message"
}

function Stop-WithError([string]$Message, [int]$Code = 1) {
    Write-Host "[sources][ERROR] $Message" -ForegroundColor Red
    exit $Code
}

function Write-Utf8NoBom([string]$Path, [string]$Content) {
    $normalized = $Content.Replace("`r`n", "`n")
    $encoding = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $normalized, $encoding)
}

function Get-Sha256Lower([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

if (-not (Test-Path -LiteralPath $LockPath)) {
    Stop-WithError "Missing $LockPath"
}
$lock = Get-Content -LiteralPath $LockPath -Raw -Encoding UTF8 | ConvertFrom-Json
$components = @($lock.components)
foreach ($requiredName in @('mpv', 'ffmpeg')) {
    if (-not ($components | Where-Object { $_.name -eq $requiredName })) {
        Stop-WithError "versions.lock is missing required component '$requiredName'"
    }
}

$curl = Get-Command curl.exe -ErrorAction SilentlyContinue
if (-not $VerifyOnly -and $null -eq $curl) {
    Stop-WithError "curl.exe not found in PATH; cannot download source archives."
}

if (-not (Test-Path -LiteralPath $OutputDir)) {
    if ($VerifyOnly) {
        Stop-WithError "Output directory does not exist: $OutputDir (run scripts/package-sources.ps1 first)"
    }
    New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
}

function Get-VerifiedSourceArchive {
    param([Parameter(Mandatory = $true)]$Component)
    $name = [string]$Component.sourceArchiveName
    $expected = ([string]$Component.sourceSha256).ToLowerInvariant()
    if ([string]::IsNullOrWhiteSpace($expected) -or $expected -eq 'tbd') {
        Stop-WithError "versions.lock has no pinned sourceSha256 for $($Component.name)"
    }
    $dest = Join-Path $OutputDir $name

    if (Test-Path -LiteralPath $dest) {
        $existingHash = Get-Sha256Lower $dest
        if ($existingHash -eq $expected) {
            Write-Info "$name already present and verified (SHA-256 $existingHash)"
            return $true
        }
        if ($VerifyOnly) {
            Stop-WithError "$name SHA-256 mismatch: got $existingHash, expected $expected"
        }
        Write-Info "$name hash mismatch (got $existingHash, expected $expected); replacing"
        Remove-Item -LiteralPath $dest -Force
    } elseif ($VerifyOnly) {
        Stop-WithError "Missing archive $dest"
    }

    # Use a verified pre-fetched cache if available.
    if (-not [string]::IsNullOrWhiteSpace($CacheDir)) {
        $cached = Join-Path $CacheDir $name
        if (Test-Path -LiteralPath $cached) {
            $cachedHash = Get-Sha256Lower $cached
            if ($cachedHash -eq $expected) {
                Copy-Item -LiteralPath $cached -Destination $dest -Force
                Write-Info "$name copied from cache and verified (SHA-256 $cachedHash)"
                return $true
            }
            Write-Info "Ignoring cached $cached (hash mismatch: $cachedHash)"
        }
    }

    $urls = @($Component.sourceUrls)
    if ($urls.Count -eq 0) { $urls = @([string]$Component.sourceUrl) }
    foreach ($url in $urls) {
        if ([string]::IsNullOrWhiteSpace([string]$url)) { continue }
        $part = "$dest.part"
        if (Test-Path -LiteralPath $part) { Remove-Item -LiteralPath $part -Force }
        Write-Info "Downloading $name <- $url"
        # Resumable download: keep a .part file and resume with curl -C - after
        # timeouts/resets on servers that support HTTP ranges (e.g. ffmpeg.org).
        $curlExit = -1
        for ($attempt = 1; $attempt -le 8; $attempt++) {
            & $curl.Source --http1.1 -fL -sS -C - --connect-timeout 20 --max-time 600 -o $part $url
            $curlExit = $LASTEXITCODE
            if ($curlExit -eq 0 -or $curlExit -eq 22 -or $curlExit -eq 33 -or $curlExit -eq 36) { break }
            if (-not (Test-Path -LiteralPath $part)) { break }
            Write-Info "Download interrupted (curl exit $curlExit, attempt $attempt/8); resuming..."
            Start-Sleep -Seconds 2
        }
        if (Test-Path -LiteralPath $part) {
            if ((Get-Item -LiteralPath $part).Length -gt 0) {
                $actual = Get-Sha256Lower $part
                if ($actual -eq $expected) {
                    Move-Item -LiteralPath $part -Destination $dest -Force
                    Write-Info "Verified $name SHA-256 $actual"
                    return $true
                }
                Write-Info "SHA-256 mismatch for $url (got $actual, expected $expected; curl exit $curlExit); discarding"
            } else {
                Write-Info "Download produced an empty file for $url (curl exit $curlExit)"
            }
            Remove-Item -LiteralPath $part -Force
        } else {
            Write-Info "Download failed for $url (curl exit $curlExit)"
        }
    }
    Stop-WithError "Unable to obtain a verified copy of $name from any pinned URL (expected SHA-256 $expected)."
}

$archiveResults = @()
foreach ($component in $components) {
    if ([string]$component.sourceArchiveName -eq '' -or [string]$component.sourceSha256 -eq '') {
        Write-Info "Skipping component '$($component.name)' (no sourceArchiveName/sourceSha256 pinned)"
        continue
    }
    $ok = Get-VerifiedSourceArchive $component
    if ($ok) {
        $archiveResults += [pscustomobject]@{
            Name = [string]$component.name
            Version = [string]$component.version
            Commit = [string]$component.commit
            Archive = [string]$component.sourceArchiveName
            Sha256 = ([string]$component.sourceSha256).ToLowerInvariant()
        }
    }
    # Optional detached signature (FFmpeg .asc); best effort, never fatal.
    $hasSignatureUrl = ($null -ne $component.PSObject.Properties['sourceSignatureUrl'])
    if (-not $VerifyOnly -and $hasSignatureUrl -and -not [string]::IsNullOrWhiteSpace([string]$component.sourceSignatureUrl)) {
        $sigUrl = [string]$component.sourceSignatureUrl
        $sigDest = (Join-Path $OutputDir ([string]$component.sourceArchiveName)) + '.asc'
        if (-not (Test-Path -LiteralPath $sigDest) -or $Force) {
            Write-Info "Downloading detached signature $(Split-Path -Leaf $sigDest) <- $sigUrl"
            & $curl.Source --http1.1 -fL -sS --retry 3 --retry-delay 2 --retry-all-errors --connect-timeout 20 --max-time 60 -o $sigDest $sigUrl
            if ($LASTEXITCODE -ne 0) {
                Write-Host "[sources][WARN] Could not download detached signature: $sigUrl" -ForegroundColor Yellow
                if (Test-Path -LiteralPath $sigDest) { Remove-Item -LiteralPath $sigDest -Force }
            }
        }
    }
}

# Copy build instructions, lock file, patches, license texts, and build script.
if (-not $VerifyOnly) {
    $docCopies = @(
        @{ Src = (Join-Path $RepoRoot 'third_party\BUILDING.md'); Dst = 'BUILDING.md'; Required = $true },
        @{ Src = (Join-Path $RepoRoot 'third_party\versions.lock'); Dst = 'versions.lock'; Required = $true },
        @{ Src = (Join-Path $RepoRoot 'scripts\build-libmpv.ps1'); Dst = 'build-libmpv.ps1'; Required = $true }
    )
    foreach ($item in $docCopies) {
        if (-not (Test-Path -LiteralPath $item.Src)) {
            if ($item.Required) { Stop-WithError "Required file missing: $($item.Src)" }
            continue
        }
        Copy-Item -LiteralPath $item.Src -Destination (Join-Path $OutputDir $item.Dst) -Force
        Write-Info "Copied $($item.Dst)"
    }

    $licensesSrc = Join-Path $RepoRoot 'licenses'
    if (Test-Path -LiteralPath $licensesSrc) {
        $licensesDst = Join-Path $OutputDir 'licenses'
        if (Test-Path -LiteralPath $licensesDst) { Remove-Item -LiteralPath $licensesDst -Recurse -Force }
        Copy-Item -LiteralPath $licensesSrc -Destination $licensesDst -Recurse -Force
        Get-ChildItem -LiteralPath $licensesDst -Recurse -File -Filter '.gitkeep' -ErrorAction SilentlyContinue | Remove-Item -Force
        Write-Info "Copied licenses/"
    } else {
        Stop-WithError "licenses/ directory is missing from repository root"
    }

    $patchesSrc = Join-Path $RepoRoot 'third_party\patches'
    $patchesDst = Join-Path $OutputDir 'patches'
    if (Test-Path -LiteralPath $patchesDst) { Remove-Item -LiteralPath $patchesDst -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $patchesDst | Out-Null
    if (Test-Path -LiteralPath $patchesSrc) {
        $patchItems = @(Get-ChildItem -LiteralPath $patchesSrc -Recurse -File | Where-Object { $_.Name -ne '.gitkeep' })
        foreach ($item in $patchItems) {
            $rel = $item.FullName.Substring($patchesSrc.Length).TrimStart('\')
            $target = Join-Path $patchesDst $rel
            $parent = Split-Path -Parent $target
            if (-not (Test-Path -LiteralPath $parent)) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
            Copy-Item -LiteralPath $item.FullName -Destination $target -Force
        }
        $patchFiles = @($patchItems | Where-Object { $_.Extension -in @('.patch', '.diff') })
        Write-Info "Archived patches/: $($patchFiles.Count) patch file(s) + README"
    }

    $readmeLines = @(
        '# FrameShelf corresponding source archive',
        '',
        "Generated (UTC): $([DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ'))",
        '',
        'This directory contains the corresponding source code for the mpv / FFmpeg',
        'native components distributed with FrameShelf, as required by GPL-2.0-or-later.',
        'Versions, commits, build options and expected hashes are pinned in versions.lock.',
        '',
        '## Source archives',
        ''
    )
    foreach ($entry in $archiveResults) {
        $readmeLines += "- ``$($entry.Archive)``: $($entry.Name) $($entry.Version), commit ``$($entry.Commit)``"
        $readmeLines += "  - SHA-256: ``$($entry.Sha256)``"
    }
    $readmeLines += @(
        '',
        '## Build instructions and patches',
        '',
        '- BUILDING.md: how to reproduce the libmpv/FFmpeg build on Windows (MSYS2 MINGW64).',
        '- build-libmpv.ps1: build script used to produce libmpv-2.dll and its DLL dependencies.',
        '- versions.lock: pinned versions, commits, source URLs, build options and toolchain requirements.',
        '- patches/: patches applied during the build (see patches/README.md). If only README.md is present, no patches were applied.',
        '- licenses/: upstream license texts for mpv and FFmpeg.',
        '',
        '## Integrity',
        '',
        'SHA256SUMS lists SHA-256 hashes for every file in this directory except itself.',
        'Upstream detached signatures (when available, e.g. ffmpeg-*.tar.xz.asc) are kept next to the archives.',
        ''
    )
    Write-Utf8NoBom (Join-Path $OutputDir 'README.md') ($readmeLines -join "`n")

    # Build SHA256SUMS manifest over the finished directory.
    $manifestPath = Join-Path $OutputDir 'SHA256SUMS'
    $files = @(Get-ChildItem -LiteralPath $OutputDir -Recurse -File | Where-Object { $_.FullName -ne $manifestPath } | Sort-Object FullName)
    $manifestLines = New-Object System.Collections.Generic.List[string]
    foreach ($file in $files) {
        $rel = $file.FullName.Substring($OutputDir.Length).TrimStart('\').Replace('\', '/')
        $hash = Get-Sha256Lower $file.FullName
        $manifestLines.Add("$hash  $rel")
    }
    Write-Utf8NoBom $manifestPath ((@($manifestLines) -join "`n") + "`n")
    Write-Info "Wrote SHA256SUMS ($($manifestLines.Count) files)"
} else {
    # VerifyOnly: required companion files and manifest.
    foreach ($req in @('BUILDING.md', 'versions.lock', 'build-libmpv.ps1', 'README.md', 'SHA256SUMS', 'patches\README.md')) {
        if (-not (Test-Path -LiteralPath (Join-Path $OutputDir $req))) {
            Stop-WithError "Missing required file in $OutputDir`: $req"
        }
    }
    $manifestPath = Join-Path $OutputDir 'SHA256SUMS'
    $bad = 0
    foreach ($line in (Get-Content -LiteralPath $manifestPath -Encoding UTF8)) {
        if ($line -notmatch '^([0-9a-fA-F]{64})  (.+)$') { continue }
        $expected = $Matches[1].ToLowerInvariant()
        $rel = $Matches[2]
        $full = Join-Path $OutputDir ($rel.Replace('/', '\'))
        if (-not (Test-Path -LiteralPath $full)) {
            Write-Host "[sources][ERROR] Manifest entry missing: $rel" -ForegroundColor Red
            $bad++
            continue
        }
        $actual = Get-Sha256Lower $full
        if ($actual -ne $expected) {
            Write-Host "[sources][ERROR] Manifest hash mismatch: $rel" -ForegroundColor Red
            $bad++
        }
    }
    if ($bad -gt 0) {
        Stop-WithError "Verification failed: $bad manifest/archive problem(s)."
    }
    Write-Info "Verification OK: archives, companion files and SHA256SUMS are consistent."
}

if (-not $VerifyOnly) {
    Write-Info "Source bundle ready at $OutputDir"
}
exit 0
