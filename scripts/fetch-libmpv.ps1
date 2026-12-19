#requires -Version 5.1
<#
.SYNOPSIS
    Download the pinned third-party prebuilt libmpv package, verify it against
    third_party/versions.lock, and stage it under target/libmpv/.

.DESCRIPTION
    FrameShelf does not build mpv / FFmpeg. It uses a prebuilt libmpv package
    published by a third party (see third_party/README.md and versions.lock).

    Steps:
      1. Read third_party/versions.lock (JSON, schema 2).
      2. Download the pinned archive (resumable) or reuse a verified cached copy.
      3. Verify the archive SHA-256 against the lock.
      4. Extract it (Windows tar.exe handles .7z; 7z.exe is used as a fallback).
      5. Verify every pinned file inside the archive and stage it in target/libmpv/.
      6. Write target/libmpv/SHA256SUMS.txt.

    Nothing is written into the repository tree except under target/ (git-ignored).

.PARAMETER OutputDir
    Staging directory. Defaults to <repo>\target\libmpv.

.PARAMETER CacheDir
    Directory that keeps the downloaded archive between runs.
    Defaults to <repo>\target\libmpv-cache.

.PARAMETER Mirror
    Optional prefix used to rewrite https://github.com/ and
    https://codeload.github.com/ URLs when GitHub is not directly reachable,
    e.g. https://gh-proxy.com/ (the original URL is appended to it).
    Defaults to the FRAMESHELF_GITHUB_MIRROR environment variable.

.PARAMETER Proxy
    Optional HTTP(S) proxy for the download, e.g. http://127.0.0.1:7897.
    Defaults to FRAMESHELF_PROXY, then HTTPS_PROXY / https_proxy.
    curl.exe does not pick up the Windows system proxy on its own; pass it here
    when downloads are slow.

.PARAMETER Force
    Re-download the archive even when a verified copy exists in CacheDir.

.PARAMETER VerifyOnly
    Do not download or modify anything; only verify that the files already
    staged in OutputDir match versions.lock.
#>
[CmdletBinding()]
param(
    [string]$OutputDir = '',
    [string]$CacheDir = '',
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
if ([string]::IsNullOrWhiteSpace($OutputDir)) { $OutputDir = Join-Path $RepoRoot 'target\libmpv' }
if ([string]::IsNullOrWhiteSpace($CacheDir)) { $CacheDir = Join-Path $RepoRoot 'target\libmpv-cache' }
$OutputDir = [System.IO.Path]::GetFullPath($OutputDir)
$CacheDir = [System.IO.Path]::GetFullPath($CacheDir)

function Write-Info([string]$Message) {
    Write-Host "[libmpv] $Message"
}

function Stop-WithError([string]$Message, [int]$Code = 1) {
    Write-Host "[libmpv][ERROR] $Message" -ForegroundColor Red
    exit $Code
}

function Get-Sha256Lower([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Write-Utf8NoBom([string]$Path, [string]$Content) {
    $normalized = $Content.Replace("`r`n", "`n")
    $encoding = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $normalized, $encoding)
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
$artifact = $lock.artifact
if ($null -eq $artifact) {
    Stop-WithError "versions.lock has no 'artifact' section."
}
$archiveName = [string]$artifact.name
$archiveUrl = [string]$artifact.url
$archiveSha = ([string]$artifact.sha256).ToLowerInvariant()
if ([string]::IsNullOrWhiteSpace($archiveName) -or [string]::IsNullOrWhiteSpace($archiveUrl) -or $archiveSha -notmatch '^[0-9a-f]{64}$') {
    Stop-WithError "versions.lock artifact needs a name, a url and a 64-character lowercase sha256."
}
$files = @($artifact.files)
if ($files.Count -eq 0) {
    Stop-WithError "versions.lock artifact.files is empty; refusing to stage unverified files."
}

# ---------------------------------------------------------------------------
# VerifyOnly: compare the staged files with the lock.
# ---------------------------------------------------------------------------
if ($VerifyOnly) {
    $bad = 0
    foreach ($f in $files) {
        $rel = [string]$f.path
        $expected = ([string]$f.sha256).ToLowerInvariant()
        $full = Join-Path $OutputDir ($rel.Replace('/', '\'))
        if (-not (Test-Path -LiteralPath $full)) {
            Write-Host "[libmpv][ERROR] Missing staged file: $rel" -ForegroundColor Red
            $bad++
            continue
        }
        $actual = Get-Sha256Lower $full
        if ($actual -ne $expected) {
            Write-Host "[libmpv][ERROR] SHA-256 mismatch for ${rel}: got $actual, expected $expected" -ForegroundColor Red
            $bad++
        } else {
            Write-Info "OK $rel ($actual)"
        }
    }
    if ($bad -gt 0) { Stop-WithError "Verification failed: $bad problem(s) in $OutputDir" }
    Write-Info "Verification OK: staged files in $OutputDir match versions.lock."
    exit 0
}

$curl = Get-Command curl.exe -ErrorAction SilentlyContinue
if ($null -eq $curl) {
    Stop-WithError "curl.exe not found in PATH; cannot download the pinned archive."
}
$tar = Get-Command tar.exe -ErrorAction SilentlyContinue
$sevenZip = Get-Command 7z.exe -ErrorAction SilentlyContinue
if ($null -eq $tar -and $null -eq $sevenZip) {
    Stop-WithError "Neither tar.exe nor 7z.exe was found in PATH; cannot extract $archiveName."
}

# ---------------------------------------------------------------------------
# 1. Obtain a verified archive (cache first, then download).
# ---------------------------------------------------------------------------
New-Item -ItemType Directory -Force -Path $CacheDir | Out-Null
$archivePath = Join-Path $CacheDir $archiveName
$haveArchive = $false
if ((Test-Path -LiteralPath $archivePath) -and -not $Force) {
    $cachedSha = Get-Sha256Lower $archivePath
    if ($cachedSha -eq $archiveSha) {
        Write-Info "Using cached archive $archiveName (SHA-256 $cachedSha)"
        $haveArchive = $true
    } else {
        Write-Info "Cached archive hash mismatch (got $cachedSha); re-downloading"
        Remove-Item -LiteralPath $archivePath -Force
    }
}

if (-not $haveArchive) {
    $part = "$archivePath.part"
    $url = Get-MirroredUrl $archiveUrl $Mirror
    Write-Info "Downloading $archiveName <- $url"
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
    if ($actual -ne $archiveSha) {
        Remove-Item -LiteralPath $part -Force
        Stop-WithError "Archive SHA-256 mismatch: got $actual, expected $archiveSha. Refusing to use an unverified archive."
    }
    Move-Item -LiteralPath $part -Destination $archivePath -Force
    Write-Info "Verified archive SHA-256 $actual"
}

# ---------------------------------------------------------------------------
# 2. Extract into a scratch directory.
# ---------------------------------------------------------------------------
$scratch = Join-Path $CacheDir ('extract-' + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Force -Path $scratch | Out-Null
try {
    $extracted = $false
    if ($null -ne $tar) {
        & $tar.Source -xf $archivePath -C $scratch
        if ($LASTEXITCODE -eq 0) { $extracted = $true }
    }
    if (-not $extracted -and $null -ne $sevenZip) {
        & $sevenZip.Source x -y "-o$scratch" $archivePath | Out-Null
        if ($LASTEXITCODE -eq 0) { $extracted = $true }
    }
    if (-not $extracted) {
        Stop-WithError "Failed to extract $archiveName with tar.exe / 7z.exe."
    }

    # -----------------------------------------------------------------------
    # 3. Verify every pinned file, then stage.
    # -----------------------------------------------------------------------
    $resolved = @()
    foreach ($f in $files) {
        $rel = [string]$f.path
        $expected = ([string]$f.sha256).ToLowerInvariant()
        $src = Join-Path $scratch ($rel.Replace('/', '\'))
        if (-not (Test-Path -LiteralPath $src)) {
            Stop-WithError "Archive does not contain the pinned file '$rel'."
        }
        $actual = Get-Sha256Lower $src
        if ($actual -ne $expected) {
            Stop-WithError "SHA-256 mismatch for '$rel' inside the archive: got $actual, expected $expected."
        }
        $resolved += [pscustomobject]@{ Rel = $rel; Src = $src; Sha256 = $actual }
    }

    if (Test-Path -LiteralPath $OutputDir) {
        Remove-Item -LiteralPath $OutputDir -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null

    $manifestLines = New-Object System.Collections.Generic.List[string]
    foreach ($item in $resolved) {
        $dest = Join-Path $OutputDir ($item.Rel.Replace('/', '\'))
        $parent = Split-Path -Parent $dest
        if (-not (Test-Path -LiteralPath $parent)) { New-Item -ItemType Directory -Force -Path $parent | Out-Null }
        Copy-Item -LiteralPath $item.Src -Destination $dest -Force
        $manifestLines.Add("$($item.Sha256)  $($item.Rel)")
        Write-Info "Staged $($item.Rel)"
    }
    Write-Utf8NoBom (Join-Path $OutputDir 'SHA256SUMS.txt') ((@($manifestLines) -join "`n") + "`n")
} finally {
    if (Test-Path -LiteralPath $scratch) {
        Remove-Item -LiteralPath $scratch -Recurse -Force -ErrorAction SilentlyContinue
    }
}

Write-Info "libmpv staged at $OutputDir (archive: $archiveName, provider: $($lock.provider.name) $($lock.provider.releaseTag))"
Write-Info "Next: run scripts/build.ps1 to assemble dist/FrameShelf/."
exit 0
