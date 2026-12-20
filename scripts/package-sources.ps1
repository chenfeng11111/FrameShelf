#requires -Version 5.1
<#
.SYNOPSIS
    Archive the source code that corresponds to the pinned prebuilt libmpv into
    dist/sources/ (GPL source provision).

.DESCRIPTION
    FrameShelf ships a third-party prebuilt libmpv-2.dll (see third_party/README.md).
    This script assembles the matching source bundle:

      - mpv source at the commit reported by the binary
      - FFmpeg source at the commit reported by the binary
      - mpv-winbuild-cmake build scripts at the release tag
      - versions.lock, fetch-libmpv.ps1, libmpv-dependencies.md,
        THIRD_PARTY_NOTICES.md and licenses/
      - README.md and a SHA256SUMS manifest

    Every source archive is verified against the SHA-256 pinned in
    third_party/versions.lock before it is accepted.

    The other libraries statically linked into libmpv-2.dll are NOT downloaded
    here; they are listed with their source addresses in libmpv-dependencies.md.

.PARAMETER OutputDir
    Destination directory. Defaults to <repo>\dist\sources (git-ignored).
    An existing bundle is replaced; a non-empty directory that does not look
    like a previous bundle is left untouched and the script fails.

.PARAMETER CacheDir
    Optional directory with previously downloaded archives named as in
    versions.lock. Cached files are still verified against the pinned SHA-256.

.PARAMETER Mirror
    Optional prefix used to rewrite https://codeload.github.com/ URLs when
    GitHub is not directly reachable, e.g. https://gh-proxy.com/.
    Defaults to the FRAMESHELF_GITHUB_MIRROR environment variable.

.PARAMETER Proxy
    Optional HTTP(S) proxy for the downloads, e.g. http://127.0.0.1:7897.
    Defaults to FRAMESHELF_PROXY, then HTTPS_PROXY / https_proxy.
    curl.exe does not pick up the Windows system proxy on its own; pass it here
    when downloads are slow.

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
    [string]$Mirror = $env:FRAMESHELF_GITHUB_MIRROR,
    [string]$Proxy = $env:FRAMESHELF_PROXY,
    [switch]$Force,
    [switch]$VerifyOnly
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

if ([string]::IsNullOrWhiteSpace($Proxy)) { $Proxy = $env:HTTPS_PROXY }
if ([string]::IsNullOrWhiteSpace($Proxy)) { $Proxy = $env:https_proxy }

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

function Get-MirroredUrl([string]$Url, [string]$MirrorPrefix) {
    if ([string]::IsNullOrWhiteSpace($MirrorPrefix)) { return $Url }
    if ($Url -notmatch '^https://(github|codeload)\.github\.com/') { return $Url }
    return ($MirrorPrefix.TrimEnd('/') + '/' + $Url)
}

if (-not (Test-Path -LiteralPath $LockPath)) {
    Stop-WithError "Missing $LockPath"
}
$lock = Get-Content -LiteralPath $LockPath -Raw -Encoding UTF8 | ConvertFrom-Json
if ([int]$lock.schema -ne 2) {
    Stop-WithError "Unsupported versions.lock schema '$($lock.schema)'; this script expects schema 2 (prebuilt libmpv)."
}
$sources = @($lock.sources)
if ($sources.Count -eq 0) {
    Stop-WithError "versions.lock has no 'sources' entries."
}
foreach ($source in $sources) {
    $sha = ([string]$source.sha256).ToLowerInvariant()
    if ([string]::IsNullOrWhiteSpace([string]$source.archive) -or [string]::IsNullOrWhiteSpace([string]$source.url) -or $sha -notmatch '^[0-9a-f]{64}$') {
        Stop-WithError "versions.lock source '$($source.name)' needs an archive, a url and a 64-character lowercase sha256."
    }
}

$curl = Get-Command curl.exe -ErrorAction SilentlyContinue
if (-not $VerifyOnly -and $null -eq $curl) {
    Stop-WithError "curl.exe not found in PATH; cannot download source archives."
}

if ($VerifyOnly) {
    if (-not (Test-Path -LiteralPath $OutputDir -PathType Container)) {
        Stop-WithError "Output directory does not exist: $OutputDir (run scripts/package-sources.ps1 first)"
    }
    $WorkDir = $OutputDir
} else {
    # Assemble into a sibling staging directory and replace OutputDir atomically
    # only after every archive and companion file has been written.
    if (Test-Path -LiteralPath $OutputDir) {
        $existing = @(Get-ChildItem -LiteralPath $OutputDir -Force)
        if ($existing.Count -gt 0 -and -not (Test-Path -LiteralPath (Join-Path $OutputDir 'SHA256SUMS'))) {
            Stop-WithError "$OutputDir is not empty and has no SHA256SUMS; refusing to overwrite it. Pass -OutputDir to use another directory."
        }
    }
    $parentDir = Split-Path -Parent $OutputDir
    if (-not [string]::IsNullOrWhiteSpace($parentDir) -and -not (Test-Path -LiteralPath $parentDir)) {
        New-Item -ItemType Directory -Force -Path $parentDir | Out-Null
    }
    $runId = [Guid]::NewGuid().ToString('N')
    $StageDir = "$OutputDir.staging-$runId"
    $BackupDir = "$OutputDir.backup-$runId"
    New-Item -ItemType Directory -Force -Path $StageDir | Out-Null
    $WorkDir = $StageDir
}

function Get-VerifiedSourceArchive {
    param([Parameter(Mandatory = $true)]$Source)
    $name = [string]$Source.archive
    $expected = ([string]$Source.sha256).ToLowerInvariant()
    $dest = Join-Path $WorkDir $name

    if (Test-Path -LiteralPath $dest) {
        $existingHash = Get-Sha256Lower $dest
        if ($existingHash -eq $expected) {
            Write-Info "$name already present and verified (SHA-256 $existingHash)"
            return
        }
        if ($VerifyOnly) {
            Stop-WithError "$name SHA-256 mismatch: got $existingHash, expected $expected"
        }
        Write-Info "$name hash mismatch (got $existingHash, expected $expected); replacing"
        Remove-Item -LiteralPath $dest -Force
    } elseif ($VerifyOnly) {
        Stop-WithError "Missing archive $dest"
    }

    # Reuse verified archives from the previous output bundle (offline refresh).
    if (-not $VerifyOnly) {
        $previous = Join-Path $OutputDir $name
        if (Test-Path -LiteralPath $previous) {
            $previousHash = Get-Sha256Lower $previous
            if ($previousHash -eq $expected) {
                Copy-Item -LiteralPath $previous -Destination $dest -Force
                Write-Info "$name reused from existing bundle and verified (SHA-256 $previousHash)"
                return
            }
            Write-Info "Ignoring existing $previous (hash mismatch: $previousHash)"
        }
    }

    # Use a verified pre-fetched cache if available.
    if (-not [string]::IsNullOrWhiteSpace($CacheDir)) {
        $cached = Join-Path $CacheDir $name
        if (Test-Path -LiteralPath $cached) {
            $cachedHash = Get-Sha256Lower $cached
            if ($cachedHash -eq $expected) {
                Copy-Item -LiteralPath $cached -Destination $dest -Force
                Write-Info "$name copied from cache and verified (SHA-256 $cachedHash)"
                return
            }
            Write-Info "Ignoring cached $cached (hash mismatch: $cachedHash)"
        }
    }

    $url = Get-MirroredUrl ([string]$Source.url) $Mirror
    $part = "$dest.part"
    if (Test-Path -LiteralPath $part) { Remove-Item -LiteralPath $part -Force }
    Write-Info "Downloading $name <- $url"
    # Resumable download: keep a .part file and resume with curl -C - after
    # timeouts/resets on servers that support HTTP ranges.
    $curlExit = -1
    $curlArgs = @('--http1.1', '-fL', '-sS', '-C', '-', '--connect-timeout', '20', '--speed-limit', '1024', '--speed-time', '60', '--max-time', '900')
    if (-not [string]::IsNullOrWhiteSpace($Proxy)) { $curlArgs += @('--proxy', $Proxy) }
    for ($attempt = 1; $attempt -le 8; $attempt++) {
        & $curl.Source @curlArgs -o $part $url
        $curlExit = $LASTEXITCODE
        if ($curlExit -eq 0 -or $curlExit -eq 22) { break }
        if (-not (Test-Path -LiteralPath $part)) { break }
        if ($curlExit -eq 33 -or $curlExit -eq 36) {
            # The server does not support byte ranges: resuming is impossible, start over.
            Write-Info "Server does not support resuming; restarting the download (attempt $attempt/8)"
            Remove-Item -LiteralPath $part -Force
        } else {
            Write-Info "Download interrupted (curl exit $curlExit, attempt $attempt/8); resuming..."
        }
        Start-Sleep -Seconds 2
    }
    if (-not (Test-Path -LiteralPath $part) -or (Get-Item -LiteralPath $part).Length -eq 0) {
        Stop-WithError "Download failed for $url (curl exit $curlExit). If GitHub is not directly reachable, pass -Mirror (for example https://gh-proxy.com/)."
    }
    $actual = Get-Sha256Lower $part
    if ($actual -ne $expected) {
        Remove-Item -LiteralPath $part -Force
        Stop-WithError "SHA-256 mismatch for ${url}: got $actual, expected $expected. The commit in versions.lock is authoritative; re-verify and update the lock if the upstream archive changed."
    }
    Move-Item -LiteralPath $part -Destination $dest -Force
    Write-Info "Verified $name SHA-256 $actual"
}

$archiveResults = @()
foreach ($source in $sources) {
    Get-VerifiedSourceArchive $source
    $archiveResults += [pscustomobject]@{
        Name = [string]$source.name
        Archive = [string]$source.archive
        Commit = [string]$source.commit
        Sha256 = ([string]$source.sha256).ToLowerInvariant()
    }
}

$requiredFiles = @('versions.lock', 'fetch-libmpv.ps1', 'libmpv-dependencies.md', 'THIRD_PARTY_NOTICES.md', 'README.md', 'SHA256SUMS')

if (-not $VerifyOnly) {
    # Companion files: lock, fetch script, dependency inventory, notices.
    $docCopies = @(
        @{ Src = (Join-Path $RepoRoot 'third_party\versions.lock'); Dst = 'versions.lock' },
        @{ Src = (Join-Path $RepoRoot 'scripts\fetch-libmpv.ps1'); Dst = 'fetch-libmpv.ps1' },
        @{ Src = (Join-Path $RepoRoot 'third_party\libmpv-dependencies.md'); Dst = 'libmpv-dependencies.md' },
        @{ Src = (Join-Path $RepoRoot 'THIRD_PARTY_NOTICES.md'); Dst = 'THIRD_PARTY_NOTICES.md' }
    )
    foreach ($item in $docCopies) {
        if (-not (Test-Path -LiteralPath $item.Src)) {
            Stop-WithError "Required file missing: $($item.Src)"
        }
        Copy-Item -LiteralPath $item.Src -Destination (Join-Path $WorkDir $item.Dst) -Force
        Write-Info "Copied $($item.Dst)"
    }

    $licensesSrc = Join-Path $RepoRoot 'licenses'
    if (-not (Test-Path -LiteralPath $licensesSrc)) {
        Stop-WithError "licenses/ directory is missing from repository root"
    }
    $licensesDst = Join-Path $WorkDir 'licenses'
    Copy-Item -LiteralPath $licensesSrc -Destination $licensesDst -Recurse -Force
    Get-ChildItem -LiteralPath $licensesDst -Recurse -File -Filter '.gitkeep' -ErrorAction SilentlyContinue | Remove-Item -Force
    Write-Info "Copied licenses/"

    $readmeLines = @(
        '# FrameShelf corresponding source archive',
        '',
        "Generated (UTC): $([DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ'))",
        '',
        'This directory contains the source code that corresponds to the prebuilt',
        'libmpv-2.dll distributed with FrameShelf (see versions.lock for the pinned',
        'archive and its SHA-256). FrameShelf does not build mpv / FFmpeg itself.',
        '',
        '## Source archives',
        ''
    )
    foreach ($entry in $archiveResults) {
        $readmeLines += "- ``$($entry.Archive)``: $($entry.Name), commit ``$($entry.Commit)``"
        $readmeLines += "  - SHA-256: ``$($entry.Sha256)``"
    }
    $readmeLines += @(
        '',
        '## Companion files',
        '',
        '- versions.lock: pinned prebuilt archive, file hashes, mpv / FFmpeg commits and build options.',
        '- fetch-libmpv.ps1: script that downloads and verifies the prebuilt archive.',
        '- libmpv-dependencies.md: libraries statically linked into libmpv-2.dll, with source addresses.',
        '- THIRD_PARTY_NOTICES.md: third-party components and licenses.',
        '- licenses/: upstream license texts.',
        '',
        '## Scope',
        '',
        'The libraries listed in libmpv-dependencies.md are statically linked into',
        'libmpv-2.dll but are not included in this bundle; their source is obtained',
        'from the addresses listed there.',
        '',
        '## Integrity',
        '',
        'SHA256SUMS lists SHA-256 hashes for every file in this directory except itself.',
        ''
    )
    Write-Utf8NoBom (Join-Path $WorkDir 'README.md') ($readmeLines -join "`n")

    # Build SHA256SUMS manifest over the finished directory.
    $manifestPath = Join-Path $WorkDir 'SHA256SUMS'
    $files = @(Get-ChildItem -LiteralPath $WorkDir -Recurse -File | Where-Object { $_.FullName -ne $manifestPath } | Sort-Object FullName)
    $manifestLines = New-Object System.Collections.Generic.List[string]
    foreach ($file in $files) {
        $rel = $file.FullName.Substring($WorkDir.Length).TrimStart('\').Replace('\', '/')
        $hash = Get-Sha256Lower $file.FullName
        $manifestLines.Add("$hash  $rel")
    }
    Write-Utf8NoBom $manifestPath ((@($manifestLines) -join "`n") + "`n")
    Write-Info "Wrote SHA256SUMS ($($manifestLines.Count) files)"

    # Atomic replacement of the previous bundle (same volume: two directory moves).
    $hadExisting = Test-Path -LiteralPath $OutputDir
    if ($hadExisting) {
        [System.IO.Directory]::Move($OutputDir, $BackupDir)
    }
    try {
        [System.IO.Directory]::Move($StageDir, $OutputDir)
    } catch {
        if ($hadExisting -and -not (Test-Path -LiteralPath $OutputDir) -and (Test-Path -LiteralPath $BackupDir)) {
            [System.IO.Directory]::Move($BackupDir, $OutputDir)
        }
        throw
    }
    if ($hadExisting) {
        Remove-Item -LiteralPath $BackupDir -Recurse -Force
    }
    Write-Info "Source bundle ready at $OutputDir"
} else {
    # VerifyOnly: required companion files and manifest.
    foreach ($req in $requiredFiles) {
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
exit 0
