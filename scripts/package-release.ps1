#requires -Version 5.1
<#
.SYNOPSIS
    Assemble GitHub Release assets from dist\FrameShelf\ for the current Cargo version.

.DESCRIPTION
    Produces under publish\ (git-ignored):
      - FrameShelf-<ver>-win64-update.zip   update payload (no sources/, includes files.sha256)
      - latest.json                         update manifest consumed by the client
      - latest.json.sig                     Ed25519 signature (when UPDATE_SIGNING_KEY is set)
      - FrameShelf-<ver>-win64-setup.exe    per-user Inno Setup installer (required unless -SkipInstaller)
      - FrameShelf-<ver>-win64.zip/.sha256  portable full package (copied from dist/, if built with -Zip)
      - FrameShelf-<ver>-sources.tar.gz     corresponding source bundle for GPL

.PARAMETER Version
    Three-part version (e.g. 1.0.0). Defaults to the workspace version from Cargo.toml.

.PARAMETER NotesPath
    Optional release notes file. Defaults to docs\releases\v<ver>.md when present.

.PARAMETER SkipSign
    Allow building without UPDATE_SIGNING_KEY (development/local testing only).

.PARAMETER SkipInstaller
    Do not try to build the Inno Setup installer.
#>
[CmdletBinding()]
param(
    [string]$Version = '',
    [string]$DistDir = '',
    [string]$OutputDir = '',
    [string]$NotesPath = '',
    [string]$ReleaseBaseUrl = 'https://github.com/chenfeng11111/FrameShelf/releases/download',
    [switch]$SkipSign,
    [switch]$SkipInstaller
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
. (Join-Path $PSScriptRoot 'version.ps1')
if ([string]::IsNullOrWhiteSpace($DistDir)) { $DistDir = Join-Path $RepoRoot 'dist\FrameShelf' }
if ([string]::IsNullOrWhiteSpace($OutputDir)) { $OutputDir = Join-Path $RepoRoot 'publish' }
$DistDir = [System.IO.Path]::GetFullPath($DistDir)
$OutputDir = [System.IO.Path]::GetFullPath($OutputDir)

function Write-Info([string]$Message) { Write-Host "[release] $Message" }
function Write-Warn([string]$Message) { Write-Host "[release][WARN] $Message" -ForegroundColor Yellow }
function Stop-WithError([string]$Message, [int]$Code = 1) {
    Write-Host "[release][ERROR] $Message" -ForegroundColor Red
    exit $Code
}
function Get-Sha256Lower([string]$Path) {
    return (Get-FileHash -LiteralPath $Path -Algorithm SHA256).Hash.ToLowerInvariant()
}
function Write-Utf8NoBom([string]$Path, [string]$Content) {
    $normalized = $Content.Replace("`r`n", "`n")
    $utf8 = New-Object System.Text.UTF8Encoding($false)
    [System.IO.File]::WriteAllText($Path, $normalized, $utf8)
}

if ([string]::IsNullOrWhiteSpace($Version)) {
    try { $Version = Get-FrameShelfVersion -RepoRoot $RepoRoot }
    catch { Stop-WithError $_.Exception.Message }
} else {
    $displayMatch = [regex]::Match($Version, '^(\d+)\.(\d+)\.(\d+)$')
    if (-not $displayMatch.Success) { Stop-WithError "Version must be three-part major.minor.patch (e.g. 1.0.0), got '$Version'." }
    $Version = "$($displayMatch.Groups[1].Value).$($displayMatch.Groups[2].Value).$($displayMatch.Groups[3].Value)"
}

if (-not (Test-Path -LiteralPath (Join-Path $DistDir 'frameshelf.exe') -PathType Leaf)) {
    Stop-WithError "Missing $DistDir\frameshelf.exe. Run scripts\build.ps1 -Zip first."
}
if (-not (Test-Path -LiteralPath (Join-Path $DistDir 'libmpv-2.dll') -PathType Leaf)) {
    Stop-WithError "Missing $DistDir\libmpv-2.dll. Run scripts\fetch-libmpv.ps1 and scripts\build.ps1 first."
}

if (Test-Path -LiteralPath $OutputDir) { Remove-Item -LiteralPath $OutputDir -Recurse -Force }
New-Item -ItemType Directory -Force -Path $OutputDir | Out-Null
Write-Info "Version: $Version"

# ---------------------------------------------------------------------------
# 1. Update payload zip (no sources/, includes files.sha256)
# ---------------------------------------------------------------------------
$stageRoot = Join-Path $RepoRoot 'dist\update-staging'
if (Test-Path -LiteralPath $stageRoot) { Remove-Item -LiteralPath $stageRoot -Recurse -Force }
$appStage = Join-Path $stageRoot 'FrameShelf'
New-Item -ItemType Directory -Force -Path $appStage | Out-Null

Get-ChildItem -LiteralPath $DistDir -Force | Where-Object { $_.Name -ne 'sources' } | ForEach-Object {
    Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $appStage $_.Name) -Recurse -Force
}
$minZipTime = [datetime]'1980-01-02'
foreach ($oldFile in @(Get-ChildItem -LiteralPath $appStage -Recurse -File -Force | Where-Object { $_.LastWriteTime -lt $minZipTime })) {
    try { $oldFile.LastWriteTime = $minZipTime } catch { }
}

$files = @(Get-ChildItem -LiteralPath $appStage -Recurse -File -Force | Where-Object { $_.Name -ne 'files.sha256' } | Sort-Object FullName)
$lines = New-Object System.Collections.Generic.List[string]
$fileEntries = New-Object System.Collections.Generic.List[object]
foreach ($file in $files) {
    $rel = $file.FullName.Substring($appStage.Length).TrimStart('\').Replace('\', '/')
    $hash = Get-Sha256Lower $file.FullName
    $lines.Add("$hash  $rel")
    $fileEntries.Add([ordered]@{ path = $rel; size = $file.Length; sha256 = $hash })
}
Write-Utf8NoBom (Join-Path $appStage 'files.sha256') (($lines -join "`n") + "`n")
Write-Info "files.sha256 lists $($lines.Count) file(s)"

$updateZipName = "FrameShelf-$Version-win64-update.zip"
$updateZip = Join-Path $OutputDir $updateZipName
Compress-Archive -Path $appStage -DestinationPath $updateZip -CompressionLevel Optimal
$updateSize = (Get-Item -LiteralPath $updateZip).Length
$updateSha = Get-Sha256Lower $updateZip
Write-Info "Update package: $updateZipName ($updateSize bytes, sha256 $updateSha)"

# ---------------------------------------------------------------------------
# 2. Update manifest latest.json + signature
# ---------------------------------------------------------------------------
$notes = ''
if ([string]::IsNullOrWhiteSpace($NotesPath)) {
    $defaultNotes = Join-Path $RepoRoot "docs\releases\v$Version.md"
    if (Test-Path -LiteralPath $defaultNotes -PathType Leaf) { $NotesPath = $defaultNotes }
}
if (-not [string]::IsNullOrWhiteSpace($NotesPath)) {
    if (-not (Test-Path -LiteralPath $NotesPath -PathType Leaf)) { Stop-WithError "Notes file not found: $NotesPath" }
    $notes = (Get-Content -LiteralPath $NotesPath -Raw -Encoding UTF8).Replace("`r`n", "`n").Trim()
}

$fileEntriesArray = $fileEntries.ToArray()
$manifest = [ordered]@{
    schema = 1
    version = $Version
    channel = 'stable'
    pubDate = (Get-Date).ToUniversalTime().ToString('yyyy-MM-ddTHH:mm:ssZ')
    notes = $notes
    assets = @(
        [ordered]@{
            target = 'windows-x86_64'
            url = "$($ReleaseBaseUrl.TrimEnd('/'))/v$Version/$updateZipName"
            size = $updateSize
            sha256 = $updateSha
            files = $fileEntriesArray
        }
    )
}
$manifestPath = Join-Path $OutputDir 'latest.json'
$manifestJson = ($manifest | ConvertTo-Json -Depth 8).Replace("`r`n", "`n")
Write-Utf8NoBom $manifestPath ($manifestJson + "`n")
Write-Info "Manifest: $manifestPath"

$sigPath = "$manifestPath.sig"
if (-not $SkipSign) {
    if ([string]::IsNullOrWhiteSpace($env:UPDATE_SIGNING_KEY)) {
        Stop-WithError 'UPDATE_SIGNING_KEY is not set. Configure the GitHub secret or pass -SkipSign for local testing.'
    }
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if ($null -eq $cargo) { Stop-WithError 'cargo not found in PATH (needed to run frameshelf-release-signer).' }
    & $cargo.Source run --quiet --release -p frameshelf-release-signer -- sign $manifestPath $sigPath
    if ($LASTEXITCODE -ne 0) { Stop-WithError "Manifest signing failed with exit code $LASTEXITCODE." }
    if (-not (Test-Path -LiteralPath $sigPath -PathType Leaf)) { Stop-WithError 'Manifest signature file was not created.' }

    # Verify the signature against the public key embedded in the client: a mismatched
    # key would otherwise produce a green CI release that every client rejects.
    $updateLibPath = Join-Path $RepoRoot 'crates\frameshelf-update\src\lib.rs'
    $updateLib = Get-Content -LiteralPath $updateLibPath -Raw -Encoding UTF8
    $keyMatch = [regex]::Match($updateLib, 'UPDATE_PUBLIC_KEY_HEX:\s*&str\s*=\s*"([0-9a-fA-F]+)"')
    if (-not $keyMatch.Success) { Stop-WithError 'Unable to read UPDATE_PUBLIC_KEY_HEX from frameshelf-update/src/lib.rs.' }
    $embeddedPublicKey = $keyMatch.Groups[1].Value
    & $cargo.Source run --quiet --release -p frameshelf-release-signer -- verify $manifestPath $sigPath $embeddedPublicKey
    if ($LASTEXITCODE -ne 0) {
        Stop-WithError "Manifest signature does not verify with the client's embedded public key ($embeddedPublicKey)."
    }
    Write-Info "Signature: $sigPath (verified against embedded public key)"
} else {
    Write-Warn 'Skipping manifest signing (-SkipSign).'
}

# ---------------------------------------------------------------------------
# 3. Inno Setup installer (per-user)
# ---------------------------------------------------------------------------
if (-not $SkipInstaller) {
    $isccCandidates = New-Object System.Collections.Generic.List[string]
    $cmd = Get-Command ISCC.exe -ErrorAction SilentlyContinue
    if ($null -ne $cmd) { $isccCandidates.Add($cmd.Source) }
    foreach ($base in @(${env:ProgramFiles(x86)}, $env:ProgramFiles)) {
        if ([string]::IsNullOrWhiteSpace($base)) { continue }
        $isccCandidates.Add((Join-Path $base 'Inno Setup 6\ISCC.exe'))
    }
    $iscc = $isccCandidates | Where-Object { Test-Path -LiteralPath $_ -PathType Leaf } | Select-Object -First 1
    if ($null -eq $iscc) {
        Stop-WithError 'ISCC.exe (Inno Setup 6) not found; cannot build the installer (use -SkipInstaller for local tests).'
    } else {
        $iss = Join-Path $RepoRoot 'scripts\installer.iss'
        $icon = Join-Path $RepoRoot 'crates\frameshelf-app\assets\FrameShelf.ico'
        & $iscc "/Qp" "/DMyAppVersion=$Version" "/DMyAppDir=$DistDir" "/DOutputDir=$OutputDir" "/DMyIcon=$icon" $iss
        if ($LASTEXITCODE -ne 0) { Stop-WithError "ISCC failed with exit code $LASTEXITCODE." }
        $setupName = "FrameShelf-$Version-win64-setup.exe"
        if (-not (Test-Path -LiteralPath (Join-Path $OutputDir $setupName) -PathType Leaf)) {
            Stop-WithError "Installer not found after ISCC: $setupName"
        }
        Write-Info "Installer: $setupName"
    }
} else {
    Write-Warn 'Skipping installer build (-SkipInstaller).'
}

# ---------------------------------------------------------------------------
# 4. Portable full zip + corresponding sources archive
# ---------------------------------------------------------------------------
$portableZip = Join-Path $RepoRoot "dist\FrameShelf-$Version-win64.zip"
if (-not (Test-Path -LiteralPath $portableZip -PathType Leaf)) {
    Stop-WithError "Portable zip not found: $portableZip (run scripts\build.ps1 -Zip first)."
}
Copy-Item -LiteralPath $portableZip -Destination (Join-Path $OutputDir (Split-Path -Leaf $portableZip)) -Force
$portableSha = "$portableZip.sha256"
if (-not (Test-Path -LiteralPath $portableSha -PathType Leaf)) {
    Stop-WithError "Portable zip checksum not found: $portableSha (run scripts\build.ps1 -Zip first)."
}
Copy-Item -LiteralPath $portableSha -Destination (Join-Path $OutputDir (Split-Path -Leaf $portableSha)) -Force
Write-Info "Copied portable zip: $(Split-Path -Leaf $portableZip)"

$sourcesDir = Join-Path $RepoRoot 'dist\sources'
if (-not (Test-Path -LiteralPath $sourcesDir -PathType Container)) {
    Stop-WithError "dist\sources not found (run scripts\package-sources.ps1 and scripts\build.ps1 first)."
}
$tar = Get-Command tar.exe -ErrorAction SilentlyContinue
if ($null -eq $tar) {
    Stop-WithError 'tar.exe not found; cannot build the corresponding sources archive.'
}
$sourcesTar = Join-Path $OutputDir "FrameShelf-$Version-sources.tar.gz"
& $tar.Source -czf $sourcesTar -C (Join-Path $RepoRoot 'dist') sources
if ($LASTEXITCODE -ne 0) { Stop-WithError "Failed to archive sources with tar (exit $LASTEXITCODE)." }
Write-Info "Sources archive: $(Split-Path -Leaf $sourcesTar)"

# ---------------------------------------------------------------------------
# 5. Summary
# ---------------------------------------------------------------------------
Write-Host ''
Write-Info "Release assets in $OutputDir :"
foreach ($file in @(Get-ChildItem -LiteralPath $OutputDir -File | Sort-Object Name)) {
    Write-Host ("  {0,-48} {1,12} bytes  sha256:{2}" -f $file.Name, $file.Length, (Get-Sha256Lower $file.FullName))
}
exit 0
