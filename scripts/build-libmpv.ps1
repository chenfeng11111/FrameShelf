#requires -Version 5.1
<#
.SYNOPSIS
    Reproducibly build libmpv-2.dll and its runtime dependencies from the
    versions pinned in third_party/versions.lock.

.DESCRIPTION
    Route: MSYS2 MINGW64 + Meson + Ninja.
    FFmpeg is configured with --enable-gpl (GPLv2+, no --enable-version3) and
    built as shared libraries. mpv is configured with -Dgpl=true -Dlibmpv=true
    and linked against that FFmpeg prefix.

    All work directories and outputs stay under target/ (already git-ignored):
      target/libmpv-work/   downloads, extracted sources, build trees, staging
      target/libmpv/        libmpv-2.dll + dependent DLLs + SHA256SUMS.txt

    The script never installs MSYS2 packages automatically. If the toolchain is
    incomplete it prints the exact pacman command and exits with code 1.

.PARAMETER Msys2Root
    MSYS2 installation root. Defaults to $env:MSYS2_ROOT, then C:\msys64,
    then %ProgramFiles%\msys64.

.PARAMETER Clean
    Also delete cached downloads under target/libmpv-work/downloads.

.PARAMETER ForceDownload
    Re-download source archives even if a cached file exists.

.NOTES
    Exit codes: 0 = libmpv built and staged, 1 = setup/configuration error,
    otherwise the failing command's non-zero exit code.
#>
[CmdletBinding()]
param(
    [string]$Msys2Root = $env:MSYS2_ROOT,
    [switch]$Clean,
    [switch]$ForceDownload
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$LockPath = Join-Path $RepoRoot 'third_party\versions.lock'
$WorkRoot = Join-Path $RepoRoot 'target\libmpv-work'
$OutDir = Join-Path $RepoRoot 'target\libmpv'
$TargetRoot = Join-Path $RepoRoot 'target'

function Write-Info([string]$Message) {
    Write-Host "[libmpv] $Message"
}

function Stop-WithError([string]$Message, [int]$Code = 1) {
    Write-Host "[libmpv][ERROR] $Message" -ForegroundColor Red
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

function Test-VersionAtLeast([string]$Actual, [string]$Minimum) {
    try {
        $clean = ($Actual.Trim() -replace '[^0-9.].*$', '')
        if ([string]::IsNullOrWhiteSpace($clean)) { return $false }
        return ([version]$clean -ge [version]$Minimum)
    } catch {
        return $false
    }
}

function Assert-UnderTarget([string]$Path) {
    $full = [System.IO.Path]::GetFullPath($Path)
    $prefix = [System.IO.Path]::GetFullPath($TargetRoot).TrimEnd('\') + '\'
    if (-not $full.StartsWith($prefix, [System.StringComparison]::OrdinalIgnoreCase)) {
        throw "Refusing to write outside target/: $full"
    }
}

function Invoke-MsysBash {
    param(
        [Parameter(Mandatory = $true)][string]$BashExe,
        [Parameter(Mandatory = $true)][string]$ScriptPath,
        [hashtable]$Environment = @{},
        [switch]$CaptureOutput
    )
    $saved = @{}
    $savedKeys = @('MSYSTEM', 'CHERE_INVOKING') + @($Environment.Keys)
    foreach ($key in $savedKeys) {
        $saved[$key] = [Environment]::GetEnvironmentVariable($key, 'Process')
    }
    try {
        [Environment]::SetEnvironmentVariable('MSYSTEM', 'MINGW64', 'Process')
        [Environment]::SetEnvironmentVariable('CHERE_INVOKING', '1', 'Process')
        foreach ($key in $Environment.Keys) {
            [Environment]::SetEnvironmentVariable($key, [string]$Environment[$key], 'Process')
        }
        $posixPathRaw = & $BashExe -lc "cygpath -u '$ScriptPath'"
        if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace(($posixPathRaw | Out-String))) {
            throw "Failed to resolve MSYS2 path for $ScriptPath"
        }
        $posixPath = (($posixPathRaw | Select-Object -First 1) + '').Trim()
        if ($CaptureOutput) {
            $output = & $BashExe --login $posixPath 2>&1
            $code = $LASTEXITCODE
            foreach ($line in @($output)) { Write-Host ($line.ToString()) }
            return $code
        } else {
            # Stream child output to the host so it does not pollute this
            # function's return value; only the exit code is returned.
            & $BashExe --login $posixPath 2>&1 | ForEach-Object { Write-Host $_.ToString() }
            $code = $LASTEXITCODE
            return $code
        }
    } finally {
        foreach ($key in $savedKeys) {
            [Environment]::SetEnvironmentVariable($key, $saved[$key], 'Process')
        }
    }
}

# ---------------------------------------------------------------------------
# 1. Read and validate versions.lock
# ---------------------------------------------------------------------------
if (-not (Test-Path -LiteralPath $LockPath)) {
    Stop-WithError "Missing $LockPath"
}

$lock = Get-Content -LiteralPath $LockPath -Raw -Encoding UTF8 | ConvertFrom-Json
$components = @($lock.components)
$mpvComp = $components | Where-Object { $_.name -eq 'mpv' } | Select-Object -First 1
$ffmpegComp = $components | Where-Object { $_.name -eq 'ffmpeg' } | Select-Object -First 1
if ($null -eq $mpvComp -or $null -eq $ffmpegComp) {
    Stop-WithError "versions.lock must contain both 'mpv' and 'ffmpeg' components"
}

Write-Info "Pinned mpv: $($mpvComp.version) ($($mpvComp.commit))"
Write-Info "Pinned FFmpeg: $($ffmpegComp.version) ($($ffmpegComp.commit))"

# ---------------------------------------------------------------------------
# 2. Locate MSYS2 and validate the MINGW64 toolchain before doing any work
# ---------------------------------------------------------------------------
$installSteps = @"
Install MSYS2 (default C:\msys64) from https://www.msys2.org/ or set MSYS2_ROOT / -Msys2Root.
Then run these commands in the "MSYS2 MINGW64" shell (or via C:\msys64\usr\bin\bash.exe --login):

  pacman -Syu
  # If pacman asks to close the terminal, close it, reopen "MSYS2 MINGW64" and run:
  pacman -S --needed --noconfirm git curl tar xz gzip make patch diffutils ``
    mingw-w64-x86_64-toolchain mingw-w64-x86_64-meson mingw-w64-x86_64-ninja ``
    mingw-w64-x86_64-pkgconf mingw-w64-x86_64-python mingw-w64-x86_64-nasm ``
    mingw-w64-x86_64-libplacebo mingw-w64-x86_64-libass

Required tools: gcc, g++, meson >= 1.3.0, ninja, pkg-config, python3, nasm, make, patch, objdump, ldd.
Required pkg-config modules: libplacebo >= 7.387.0, libass >= 0.12.2.
"@

if ([string]::IsNullOrWhiteSpace($Msys2Root)) {
    $candidates = @('C:\msys64', (Join-Path $env:ProgramFiles 'msys64'), (Join-Path ${env:ProgramFiles(x86)} 'msys64'))
    foreach ($candidate in $candidates) {
        if ($candidate -and (Test-Path -LiteralPath (Join-Path $candidate 'usr\bin\bash.exe'))) {
            $Msys2Root = $candidate
            break
        }
    }
}
if ([string]::IsNullOrWhiteSpace($Msys2Root)) {
    Write-Host "[libmpv][ERROR] MSYS2 not found (no usr\bin\bash.exe in C:\msys64 or %ProgramFiles%\msys64)." -ForegroundColor Red
    Write-Host $installSteps
    exit 1
}
$BashExe = Join-Path $Msys2Root 'usr\bin\bash.exe'
if (-not (Test-Path -LiteralPath $BashExe)) {
    Write-Host "[libmpv][ERROR] MSYS2 bash not found at $BashExe" -ForegroundColor Red
    Write-Host $installSteps
    exit 1
}

Assert-UnderTarget $WorkRoot
Assert-UnderTarget $OutDir
New-Item -ItemType Directory -Force -Path $WorkRoot | Out-Null

Write-Info "Using MSYS2 at $Msys2Root"
$probeScriptPath = Join-Path $WorkRoot 'toolchain-probe.sh'
$probeScript = @'
#!/usr/bin/env bash
# Toolchain probe for MSYS2 MINGW64.
missing=0
for tool in gcc g++ meson ninja pkg-config python3 nasm make patch objdump ldd; do
  if command -v "$tool" >/dev/null 2>&1; then
    ver="$("$tool" --version 2>&1 | head -n 1 | tr -d '\r')"
    printf 'OK tool %s :: %s\n' "$tool" "$ver"
  else
    printf 'MISSING tool %s\n' "$tool"
    missing=1
  fi
done
if command -v pkg-config >/dev/null 2>&1; then
  for mod in libplacebo libass; do
    if pkg-config --exists "$mod" 2>/dev/null; then
      ver="$(pkg-config --modversion "$mod" 2>/dev/null | head -n 1 | tr -d '\r')"
      printf 'OK module %s :: %s\n' "$mod" "$ver"
    else
      printf 'MISSING module %s\n' "$mod"
      missing=1
    fi
  done
fi
exit $missing
'@
Write-Utf8NoBom $probeScriptPath $probeScript

Write-Info "Checking MINGW64 toolchain..."
$probeOutput = New-Object System.Collections.Generic.List[string]
$savedMsystem = [Environment]::GetEnvironmentVariable('MSYSTEM', 'Process')
try {
    [Environment]::SetEnvironmentVariable('MSYSTEM', 'MINGW64', 'Process')
    $posixProbe = & $BashExe -lc "cygpath -u '$probeScriptPath'"
    $posixProbePath = (($posixProbe | Select-Object -First 1) + '').Trim()
    $rawOutput = & $BashExe --login $posixProbePath 2>&1
    $probeExit = $LASTEXITCODE
} finally {
    [Environment]::SetEnvironmentVariable('MSYSTEM', $savedMsystem, 'Process')
}
foreach ($line in @($rawOutput)) {
    $text = $line.ToString().TrimEnd()
    if ($text.Length -gt 0) {
        $probeOutput.Add($text)
        Write-Host "  $text"
    }
}

$missingReasons = New-Object System.Collections.Generic.List[string]
if ($probeExit -ne 0) {
    foreach ($line in $probeOutput) {
        if ($line -match '^(MISSING .*)$') { $missingReasons.Add($Matches[1]) }
    }
}
$toolVersions = @{}
foreach ($line in $probeOutput) {
    if ($line -match '^OK tool (\S+) :: (.*)$') {
        $toolVersions[$Matches[1]] = $Matches[2].Trim()
    } elseif ($line -match '^OK module (\S+) :: (.*)$') {
        $toolVersions["pkg:$($Matches[1])"] = $Matches[2].Trim()
    }
}

$minMeson = '1.3.0'
if ($lock.toolchain -and $lock.toolchain.meson -and $lock.toolchain.meson.minimum) {
    $minMeson = [string]$lock.toolchain.meson.minimum
}
if ($toolVersions.ContainsKey('meson') -and -not (Test-VersionAtLeast $toolVersions['meson'] $minMeson)) {
    $missingReasons.Add("MISSING tool meson >= $minMeson (found $($toolVersions['meson']))")
}
$pkgRequirements = @(
    @{ Name = 'libplacebo'; Minimum = '7.387.0' },
    @{ Name = 'libass'; Minimum = '0.12.2' }
)
foreach ($req in $pkgRequirements) {
    $key = "pkg:$($req.Name)"
    if ($toolVersions.ContainsKey($key)) {
        if (-not (Test-VersionAtLeast $toolVersions[$key] $req.Minimum)) {
            $missingReasons.Add("MISSING module $($req.Name) >= $($req.Minimum) (found $($toolVersions[$key]))")
        }
    }
}

if ($missingReasons.Count -gt 0 -or $toolVersions.Count -eq 0) {
    Write-Host ""
    Write-Host "[libmpv][ERROR] MSYS2 is present at $Msys2Root, but the MINGW64 build toolchain is incomplete." -ForegroundColor Red
    foreach ($reason in $missingReasons) { Write-Host "  - $reason" -ForegroundColor Red }
    Write-Host ""
    Write-Host $installSteps
    exit 1
}
Write-Info "Toolchain OK (meson $($toolVersions['meson']), ninja $($toolVersions['ninja']), gcc $($toolVersions['gcc']))"

if ($Clean) {
    $downloadsDir = Join-Path $WorkRoot 'downloads'
    if (Test-Path -LiteralPath $downloadsDir) {
        Assert-UnderTarget $downloadsDir
        Write-Info "Clean: removing cached downloads at $downloadsDir"
        Remove-Item -LiteralPath $downloadsDir -Recurse -Force
    }
}

# ---------------------------------------------------------------------------
# 3. Download and verify source archives (pinned SHA-256 from versions.lock)
# ---------------------------------------------------------------------------
$DownloadsDir = Join-Path $WorkRoot 'downloads'
$SrcDir = Join-Path $WorkRoot 'src'
New-Item -ItemType Directory -Force -Path $DownloadsDir | Out-Null

$curl = Get-Command curl.exe -ErrorAction SilentlyContinue
if ($null -eq $curl) {
    Stop-WithError "curl.exe not found in PATH; Windows 10 1803+ ships curl.exe. Cannot download source archives."
}

function Get-SourceArchive {
    param([Parameter(Mandatory = $true)]$Component)
    $archiveName = [string]$Component.sourceArchiveName
    $dest = Join-Path $DownloadsDir $archiveName
    $expected = [string]$Component.sourceSha256
    if ($expected -eq '' -or $expected -eq 'TBD') {
        Stop-WithError "versions.lock has no pinned sourceSha256 for $($Component.name); refusing an unverifiable download."
    }
    if ((Test-Path -LiteralPath $dest) -and -not $ForceDownload) {
        $actualCached = Get-Sha256Lower $dest
        if ($actualCached -eq $expected.ToLowerInvariant()) {
            Write-Info "Using cached $archiveName (SHA-256 verified)"
            return $dest
        }
        Write-Info "Cached $archiveName hash mismatch; re-downloading"
        Remove-Item -LiteralPath $dest -Force
    }
    $urls = @($Component.sourceUrls)
    if ($urls.Count -eq 0) { $urls = @([string]$Component.sourceUrl) }
    foreach ($url in $urls) {
        $part = "$dest.part"
        if (Test-Path -LiteralPath $part) { Remove-Item -LiteralPath $part -Force }
        Write-Info "Downloading $archiveName <- $url"
        # Resumable download: curl -C - continues from a partial .part file after
        # timeouts/resets on servers that support HTTP ranges (e.g. ffmpeg.org).
        $curlExit = -1
        for ($attempt = 1; $attempt -le 6; $attempt++) {
            & $curl.Source --http1.1 -fL -sS -C - --connect-timeout 20 --max-time 600 -o $part $url
            $curlExit = $LASTEXITCODE
            if ($curlExit -eq 0 -or $curlExit -eq 22 -or $curlExit -eq 33 -or $curlExit -eq 36) { break }
            if (-not (Test-Path -LiteralPath $part)) { break }
            Write-Info "Download interrupted (curl exit $curlExit, attempt $attempt/6); resuming..."
            Start-Sleep -Seconds 2
        }
        if (Test-Path -LiteralPath $part) {
            if ((Get-Item -LiteralPath $part).Length -gt 0) {
                $actual = Get-Sha256Lower $part
                if ($actual -eq $expected.ToLowerInvariant()) {
                    Move-Item -LiteralPath $part -Destination $dest -Force
                    Write-Info "Verified SHA-256 $actual"
                    return $dest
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
    Stop-WithError "All source URLs failed or failed checksum verification for $archiveName. Expected SHA-256: $expected"
}

$ffmpegArchive = Get-SourceArchive $ffmpegComp
$mpvArchive = Get-SourceArchive $mpvComp

# Extract fresh every run so patches are never applied twice.
if (Test-Path -LiteralPath $SrcDir) {
    Assert-UnderTarget $SrcDir
    Remove-Item -LiteralPath $SrcDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $SrcDir | Out-Null
$tar = Get-Command tar.exe -ErrorAction SilentlyContinue
if ($null -eq $tar) {
    Stop-WithError "tar.exe not found in PATH; required to extract .tar.xz/.tar.gz archives."
}
foreach ($entry in @(
        @{ Archive = $ffmpegArchive; Dir = [string]$ffmpegComp.extractDir; Name = 'FFmpeg' },
        @{ Archive = $mpvArchive; Dir = [string]$mpvComp.extractDir; Name = 'mpv' })) {
    Write-Info "Extracting $($entry.Name) source..."
    & $tar.Source -xf $entry.Archive -C $SrcDir
    if ($LASTEXITCODE -ne 0) {
        Stop-WithError "Failed to extract $($entry.Archive)"
    }
    $extracted = Join-Path $SrcDir $entry.Dir
    if (-not (Test-Path -LiteralPath $extracted)) {
        Stop-WithError "Expected extracted directory $extracted was not created from $($entry.Archive)"
    }
}

# ---------------------------------------------------------------------------
# 4. Build FFmpeg and mpv inside MSYS2 MINGW64
# ---------------------------------------------------------------------------
$buildScriptPath = Join-Path $WorkRoot 'build-inner.sh'
$buildScript = @'
#!/usr/bin/env bash
set -euo pipefail

WORK="$(cygpath -u "$FRAMESHELF_WORK_WIN")"
SRC="$WORK/src"
FFMPEG_SRC="$SRC/$FRAMESHELF_FFMPEG_EXTRACT"
MPV_SRC="$SRC/$FRAMESHELF_MPV_EXTRACT"
FFMPEG_PREFIX="$WORK/ffmpeg-prefix"
BUILD_FFMPEG="$WORK/build-ffmpeg"
BUILD_MPV="$WORK/build-mpv"
STAGE="$WORK/stage"
PATCH_ROOT="$(cygpath -u "$FRAMESHELF_PATCHES_WIN")"

export PKG_CONFIG_PATH="$FFMPEG_PREFIX/lib/pkgconfig${PKG_CONFIG_PATH:+:$PKG_CONFIG_PATH}"
export PATH="$FFMPEG_PREFIX/bin:$PATH"

echo "== Toolchain =="
gcc --version | head -n 1
meson --version
ninja --version
python3 --version
nasm -v

apply_patches() {
  local component="$1"
  local src_dir="$2"
  local dir="$PATCH_ROOT/$component"
  [ -d "$dir" ] || return 0
  shopt -s nullglob
  for p in "$dir"/*.patch "$dir"/*.diff; do
    echo "Applying $component patch: $(basename "$p")"
    (cd "$src_dir" && patch -p1 --batch --forward < "$p")
  done
  shopt -u nullglob
}

apply_patches ffmpeg "$FFMPEG_SRC"
apply_patches mpv "$MPV_SRC"

echo "== Configure FFmpeg (GPLv2+, shared libraries) =="
rm -rf "$BUILD_FFMPEG" "$FFMPEG_PREFIX"
mkdir -p "$BUILD_FFMPEG" "$FFMPEG_PREFIX"
cd "$BUILD_FFMPEG"
"$FFMPEG_SRC/configure" \
  --prefix="$FFMPEG_PREFIX" \
  --enable-gpl \
  --disable-version3 \
  --disable-nonfree \
  --enable-shared \
  --disable-static \
  --disable-autodetect \
  --disable-programs \
  --disable-doc \
  --disable-debug \
  --enable-network \
  --enable-d3d11va \
  --enable-d3d12va \
  --enable-dxva2 \
  --enable-w32threads \
  --extra-cflags="-ffile-prefix-map=$FFMPEG_SRC=ffmpeg"
make -j"$(nproc)"
make install

echo "== Configure mpv (libmpv, GPL enabled) =="
rm -rf "$BUILD_MPV" "$STAGE"
cd "$WORK"
meson setup "$BUILD_MPV" "$MPV_SRC" \
  --buildtype=release \
  --default-library=shared \
  -Dgpl=true \
  -Dlibmpv=true \
  -Dcplayer=false \
  -Dbuild-date=false \
  -Dtests=false \
  -Dmanpage-build=disabled \
  -Dhtml-build=disabled \
  -Dpdf-build=disabled \
  -Dlua=disabled \
  -Djavascript=disabled \
  -Dcplugins=disabled \
  -Dcdda=disabled \
  -Ddvda=disabled \
  -Ddvdnav=disabled \
  -Dlibarchive=disabled \
  -Dlibbluray=disabled \
  -Dlibcurl=disabled \
  -Dsubrandr=disabled \
  -Duchardet=disabled \
  -Dzimg=disabled \
  -Dvapoursynth=disabled \
  -Drubberband=disabled \
  -Dlcms2=disabled \
  -Djpeg=disabled
ninja -C "$BUILD_MPV"

echo "== Stage libmpv-2.dll and runtime DLL dependencies =="
DLL="$(find "$BUILD_MPV" -maxdepth 3 -type f -iname 'libmpv-2.dll' | head -n 1)"
if [ -z "$DLL" ]; then
  DLL="$(find "$BUILD_MPV" -maxdepth 3 -type f -iname 'libmpv*.dll' | head -n 1)"
fi
if [ -z "$DLL" ]; then
  echo "ERROR: libmpv-2.dll was not produced under $BUILD_MPV" >&2
  exit 1
fi
if [ "$(basename "$DLL")" != "libmpv-2.dll" ]; then
  echo "WARNING: expected libmpv-2.dll, build produced $(basename "$DLL")" >&2
fi
mkdir -p "$STAGE"
cp "$DLL" "$STAGE/$(basename "$DLL")"

copy_dll() {
  local src="$1"
  local base
  base="$(basename "$src")"
  if [ ! -f "$STAGE/$base" ]; then
    cp "$src" "$STAGE/$base"
    echo "  + $base"
  fi
}

add_deps_of() {
  local f="$1"
  local line path
  while IFS= read -r line; do
    case "$line" in
      *"=>"*) path="${line#*=> }"; path="${path%% *}" ;;
      *) path="${line%% *}" ;;
    esac
    case "$path" in
      ""|"not"|/c/Windows/*|/c/windows/*|/Windows/*|/windows/*) continue ;;
    esac
    if [ -f "$path" ]; then
      copy_dll "$path"
    fi
  done < <(ldd "$f" 2>/dev/null || true)
}

# Collect the transitive DLL closure from PATH (includes FFmpeg prefix/bin and
# /mingw64/bin), skipping Windows system DLLs.
previous=""
while :; do
  current="$(ls -1 "$STAGE"/*.dll 2>/dev/null | sort | tr '\n' '|')"
  if [ "$current" = "$previous" ]; then
    break
  fi
  previous="$current"
  for f in "$STAGE"/*.dll; do
    add_deps_of "$f"
  done
done

echo "Staged DLLs:"
ls -1 "$STAGE"
'@
Write-Utf8NoBom $buildScriptPath $buildScript

$patchesDir = Join-Path $RepoRoot 'third_party\patches'
$envVars = @{
    FRAMESHELF_WORK_WIN = $WorkRoot
    FRAMESHELF_FFMPEG_EXTRACT = [string]$ffmpegComp.extractDir
    FRAMESHELF_MPV_EXTRACT = [string]$mpvComp.extractDir
    FRAMESHELF_PATCHES_WIN = $patchesDir
}

Write-Info "Starting FFmpeg + mpv build in MSYS2 MINGW64 (this may take a while)..."
$buildExit = Invoke-MsysBash -BashExe $BashExe -ScriptPath $buildScriptPath -Environment $envVars
if ($buildExit -ne 0) {
    Stop-WithError "libmpv build failed with exit code $buildExit. Build trees remain under $WorkRoot for inspection." $buildExit
}

# ---------------------------------------------------------------------------
# 5. Publish to target/libmpv/ with hashes and build info
# ---------------------------------------------------------------------------
$StageDir = Join-Path $WorkRoot 'stage'
if (-not (Test-Path -LiteralPath $StageDir)) {
    Stop-WithError "Build reported success but staging directory is missing: $StageDir"
}
$mainDll = Join-Path $StageDir 'libmpv-2.dll'
if (-not (Test-Path -LiteralPath $mainDll)) {
    Stop-WithError "Build reported success but libmpv-2.dll is missing from $StageDir"
}

if (Test-Path -LiteralPath $OutDir) {
    Assert-UnderTarget $OutDir
    Remove-Item -LiteralPath $OutDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $OutDir | Out-Null
Get-ChildItem -LiteralPath $StageDir -File | ForEach-Object {
    Copy-Item -LiteralPath $_.FullName -Destination (Join-Path $OutDir $_.Name) -Force
}

$hashLines = New-Object System.Collections.Generic.List[string]
$dllFiles = @(Get-ChildItem -LiteralPath $OutDir -Filter '*.dll' -File | Sort-Object Name)
foreach ($dll in $dllFiles) {
    $hash = Get-Sha256Lower $dll.FullName
    $hashLines.Add("$hash  $($dll.Name)")
    Write-Info ("SHA-256 {0}  {1}" -f $hash, $dll.Name)
}
Write-Utf8NoBom (Join-Path $OutDir 'SHA256SUMS.txt') ((@($hashLines) -join "`n") + "`n")

$buildInfo = @(
    "FrameShelf libmpv reproducible build output",
    "Built (UTC): $([DateTime]::UtcNow.ToString('yyyy-MM-ddTHH:mm:ssZ'))",
    "mpv: $($mpvComp.version) commit $($mpvComp.commit) (GPL-2.0-or-later build, -Dgpl=true)",
    "FFmpeg: $($ffmpegComp.version) commit $($ffmpegComp.commit) (--enable-gpl, --disable-version3)",
    "Toolchain: MSYS2 MINGW64 at $Msys2Root",
    "  gcc: $($toolVersions['gcc'])",
    "  meson: $($toolVersions['meson'])",
    "  ninja: $($toolVersions['ninja'])",
    "  python3: $($toolVersions['python3'])",
    "  nasm: $($toolVersions['nasm'])",
    "  libplacebo: $($toolVersions['pkg:libplacebo'])",
    "  libass: $($toolVersions['pkg:libass'])",
    "Artifacts:"
) + @($hashLines | ForEach-Object { "  $_" })
Write-Utf8NoBom (Join-Path $OutDir 'BUILD-INFO.txt') (($buildInfo -join "`n") + "`n")

Write-Info "Done. Output: $OutDir"
Write-Info "Next: update the artifact sha256 values in third_party/versions.lock (currently TBD) and run scripts/build.ps1."
exit 0
