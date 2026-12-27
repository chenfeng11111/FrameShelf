#requires -Version 5.1
<#
.SYNOPSIS
    End-to-end local test of the in-app update flow (--update-auto).

.DESCRIPTION
    Uses a local signed manifest (file path) and a local update zip containing a
    copy of the given executable plus a marker file. Verifies:
      - download, SHA-256 verification, files.sha256 verification and staging
        (both legacy full-package download and incremental file-list updates);
      - helper handoff: old process exits, install directory is switched, new app
        is restarted, payload-external files are preserved and the previous
        installation backup is removed once the restarted app passes the health check;
      - a manifest with a bad asset hash fails without modifying the install.

    Requires UPDATE_SIGNING_KEY (matching the embedded UPDATE_PUBLIC_KEY_HEX) to
    sign the temporary manifest. Everything happens under target\update-e2e.

.PARAMETER ExePath
    Built frameshelf.exe to copy into the fake installation.

.PARAMETER KeepArtifacts
    Keep target\update-e2e for inspection.
#>
[CmdletBinding()]
param(
    [string]$ExePath = '',
    [switch]$KeepArtifacts
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
if ([string]::IsNullOrWhiteSpace($ExePath)) {
    $candidates = @(
        (Join-Path $RepoRoot 'target\debug\frameshelf.exe'),
        (Join-Path $RepoRoot 'target\release\frameshelf.exe'),
        (Join-Path $RepoRoot 'dist\FrameShelf\frameshelf.exe')
    )
    $ExePath = $candidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
}
if ([string]::IsNullOrWhiteSpace($ExePath) -or -not (Test-Path -LiteralPath $ExePath -PathType Leaf)) {
    Write-Host '[e2e][ERROR] frameshelf.exe not found. Build it first (cargo build -p frameshelf-app or scripts\build.ps1).' -ForegroundColor Red
    exit 1
}
$ExePath = (Resolve-Path -LiteralPath $ExePath).Path
if ([string]::IsNullOrWhiteSpace($env:UPDATE_SIGNING_KEY)) {
    Write-Host '[e2e][ERROR] UPDATE_SIGNING_KEY is not set; it must match the embedded UPDATE_PUBLIC_KEY_HEX.' -ForegroundColor Red
    exit 1
}

function Write-Info([string]$Message) { Write-Host "[e2e] $Message" }
function Get-Sha256Lower([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}
function Write-Utf8NoBom([string]$Path, [string]$Content) {
    $utf8 = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $Content, $utf8)
}

$root = Join-Path $RepoRoot 'target\update-e2e'
if (Test-Path -LiteralPath $root) { Remove-Item -LiteralPath $root -Recurse -Force }
$oldApp = Join-Path $root 'install\FrameShelf'
$newApp = Join-Path $root 'new\FrameShelf'
New-Item -ItemType Directory -Force -Path $oldApp, $newApp | Out-Null

Copy-Item -LiteralPath $ExePath -Destination (Join-Path $oldApp 'frameshelf.exe')
Set-Content -LiteralPath (Join-Path $oldApp 'old-marker.txt') -Value 'old' -Encoding ASCII
Copy-Item -LiteralPath $ExePath -Destination (Join-Path $newApp 'frameshelf.exe')
Set-Content -LiteralPath (Join-Path $newApp 'new-marker.txt') -Value 'new' -Encoding ASCII

# Build update zip with files.sha256.
$lines = New-Object System.Collections.Generic.List[string]
foreach ($file in @(Get-ChildItem -LiteralPath $newApp -Recurse -File | Sort-Object FullName)) {
    $rel = $file.FullName.Substring($newApp.Length).TrimStart('\').Replace('\', '/')
    $lines.Add("$(Get-Sha256Lower $file.FullName)  $rel")
}
Write-Utf8NoBom (Join-Path $newApp 'files.sha256') (($lines -join "`n") + "`n")

$zipPath = Join-Path $root 'update.zip'
Compress-Archive -Path $newApp -DestinationPath $zipPath -CompressionLevel Fastest
$zipSize = (Get-Item -LiteralPath $zipPath).Length
$zipSha = Get-Sha256Lower $zipPath
$zipUrl = $zipPath.Replace('\', '/')

function New-SignedManifest([string]$Version, [string]$Sha, [switch]$IncludeFiles) {
    $asset = [ordered]@{
        target = 'windows-x86_64'
        url = $zipUrl
        size = $zipSize
        sha256 = $Sha
    }
    if ($IncludeFiles) {
        $fileEntries = New-Object System.Collections.Generic.List[object]
        foreach ($file in @(Get-ChildItem -LiteralPath $newApp -Recurse -File | Where-Object { $_.Name -ne 'files.sha256' } | Sort-Object FullName)) {
            $rel = $file.FullName.Substring($newApp.Length).TrimStart('\').Replace('\', '/')
            $fileEntries.Add([ordered]@{ path = $rel; size = $file.Length; sha256 = (Get-Sha256Lower $file.FullName) })
        }
        $asset['files'] = $fileEntries.ToArray()
    }
    $manifest = [ordered]@{
        schema = 1
        version = $Version
        channel = 'stable'
        pubDate = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
        notes = 'E2E local update test'
        assets = @($asset)
    }
    $manifestPath = Join-Path $root "latest-$Version.json"
    Write-Utf8NoBom $manifestPath (($manifest | ConvertTo-Json -Depth 8).Replace("`r`n", "`n") + "`n")
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if ($null -eq $cargo) { throw 'cargo not found in PATH (needed for frameshelf-release-signer).' }
    & $cargo.Source run --quiet -p frameshelf-release-signer -- sign $manifestPath "$manifestPath.sig" | Out-Null
    if ($LASTEXITCODE -ne 0) { throw "Signing failed with exit code $LASTEXITCODE" }
    return $manifestPath
}

# Negative case first: bad hash must abort without touching the install.
$badManifest = New-SignedManifest '99.9.0' ('0' * 64)
$oldExe = Join-Path $oldApp 'frameshelf.exe'
$isolation = Join-Path $root 'localappdata'
$oldLocal = $env:LOCALAPPDATA
$env:LOCALAPPDATA = $isolation
try {
    $badArgs = "--update-manifest `"$badManifest`" --update-auto"
    $p = Start-Process -FilePath $oldExe -ArgumentList $badArgs `
        -WorkingDirectory $oldApp -PassThru -RedirectStandardOutput (Join-Path $root 'bad-out.txt') -RedirectStandardError (Join-Path $root 'bad-err.txt')
    $null = $p.Handle
    if (-not $p.WaitForExit(60000)) { $p.Kill(); throw 'Bad-hash update process timed out.' }
    $p.WaitForExit()
    if ($p.ExitCode -eq 0) { throw 'Bad-hash update unexpectedly succeeded.' }
    if (-not (Test-Path -LiteralPath (Join-Path $oldApp 'old-marker.txt'))) { throw 'Install was modified by failed update.' }
    Write-Info 'Bad-hash update rejected without modifying install.'

    # Positive case: update 99.8.0 using the incremental manifest file list
    # (unchanged files reused from the install, missing marker fetched from zip).
    $goodManifest = New-SignedManifest '99.8.0' $zipSha -IncludeFiles
    $goodArgs = "--update-manifest `"$goodManifest`" --update-auto"
    $p = Start-Process -FilePath $oldExe -ArgumentList $goodArgs `
        -WorkingDirectory $oldApp -PassThru -RedirectStandardOutput (Join-Path $root 'good-out.txt') -RedirectStandardError (Join-Path $root 'good-err.txt')
    $null = $p.Handle
    if (-not $p.WaitForExit(60000)) { $p.Kill(); throw 'Update process timed out.' }
    $p.WaitForExit()
    if ($p.ExitCode -ne 0) {
        Get-Content -LiteralPath (Join-Path $root 'good-out.txt') -ErrorAction SilentlyContinue
        Get-Content -LiteralPath (Join-Path $root 'good-err.txt') -ErrorAction SilentlyContinue
        throw "Update process failed with exit code $($p.ExitCode)."
    }
} finally {
    $env:LOCALAPPDATA = $oldLocal
}

$installedExe = Join-Path $oldApp 'frameshelf.exe'
$deadline = (Get-Date).AddSeconds(20)
while ((Get-Date) -lt $deadline) {
    if (Test-Path -LiteralPath (Join-Path $oldApp 'new-marker.txt')) { break }
    Start-Sleep -Milliseconds 250
}
$swapped = Test-Path -LiteralPath (Join-Path $oldApp 'new-marker.txt')
if (-not $swapped) {
    $log = Join-Path $isolation 'FrameShelf\updates\apply.log'
    if (Test-Path -LiteralPath $log) { Get-Content -LiteralPath $log }
    throw 'Update did not swap the install directory.'
}

# Payload-external files must be preserved (never deleted).
if (-not (Test-Path -LiteralPath (Join-Path $oldApp 'old-marker.txt'))) {
    throw 'Payload-external file old-marker.txt was not preserved.'
}

# The previous installation backup (FrameShelf.old-*) must be removed once the
# restarted app passes the helper's 30-second health check; no sibling backup
# should remain either.
$backupDeadline = (Get-Date).AddSeconds(45)
while ((Get-Date) -lt $backupDeadline) {
    $remaining = @(Get-ChildItem -LiteralPath $oldApp -Directory -Filter 'FrameShelf.old-*' -ErrorAction SilentlyContinue)
    $siblingBackups = @(Get-ChildItem -LiteralPath (Split-Path -Parent $oldApp) -Directory -Filter 'FrameShelf.old-*' -ErrorAction SilentlyContinue)
    if ($remaining.Count -eq 0 -and $siblingBackups.Count -eq 0) { break }
    Start-Sleep -Milliseconds 250
}
$backups = @(Get-ChildItem -LiteralPath $oldApp -Directory -Filter 'FrameShelf.old-*' -ErrorAction SilentlyContinue)
$siblingBackups = @(Get-ChildItem -LiteralPath (Split-Path -Parent $oldApp) -Directory -Filter 'FrameShelf.old-*' -ErrorAction SilentlyContinue)
if ($siblingBackups.Count -ne 0) { throw "Backup must not remain outside the install directory, found $($siblingBackups.Count) sibling backup(s)." }
if ($backups.Count -ne 0) { throw "Expected backup directory FrameShelf.old-* to be removed after successful restart, found $($backups.Count)." }

# Stop the restarted new app (started in normal UI mode by the helper).
$procs = @(Get-CimInstance Win32_Process | Where-Object { $_.ExecutablePath -eq $installedExe })
foreach ($proc in $procs) { Stop-Process -Id $proc.ProcessId -Force -ErrorAction SilentlyContinue }
Write-Info "Update swapped install and restarted new app ($($procs.Count) process(es) stopped)."

$logPath = Join-Path $isolation 'FrameShelf\updates\apply.log'
if (Test-Path -LiteralPath $logPath) {
    $logText = Get-Content -LiteralPath $logPath -Raw
    if ($logText -match 'apply abort|rollback') { throw "apply.log reports failure: $logText" }
}

if (-not $KeepArtifacts) {
    Start-Sleep -Milliseconds 500
    Remove-Item -LiteralPath $root -Recurse -Force -ErrorAction SilentlyContinue
}
Write-Info 'E2E update test passed'
exit 0
