#requires -Version 5.1
<#
.SYNOPSIS
    Verify a portable release zip/package in a clean, isolated environment (P5-16).

.PARAMETER RendererMode
    Renderer fallback check: default (unchanged), cpu-only sets
    RUNE_CPU_FIRST=only (force CpuPainter, no GPU) and warp sets
    RUNE_CPU_FIRST=off plus WGPU_ADAPTER_NAME="Microsoft Basic Render Driver".

.DESCRIPTION
    Extracts the portable zip (or uses an existing package directory), checks the
    required distributable files (package DLLs, bundled VC++ Runtime, licenses,
    embedded sources bundle and manifest), copies the legacy fixture library into
    an isolated working directory, restricts PATH to Windows system directories,
    redirects LOCALAPPDATA, launches frameshelf.exe directly and verifies:
      * the main window appears and closes cleanly with exit code 0
      * msvcp140.dll / vcruntime140.dll / vcruntime140_1.dll are loaded from the
        package directory instead of relying on a machine-wide VC Runtime.
    Real user data under %LOCALAPPDATA%\FrameShelf is never touched.
#>
[CmdletBinding()]
param(
    [string]$ZipPath = '',
    [string]$PackageDir = '',
    [int]$WaitSeconds = 15,
    [ValidateSet('default', 'cpu-only', 'warp')]
    [string]$RendererMode = 'default'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Root = Join-Path $RepoRoot 'target\clean-env'
$ExtractRoot = Join-Path $Root 'extract'
$LocalAppData = Join-Path $Root 'localappdata'
$Library = Join-Path $Root 'Library'

function Write-Info([string]$Message) { Write-Host "[clean-env] $Message" }

if ([string]::IsNullOrWhiteSpace($PackageDir) -and [string]::IsNullOrWhiteSpace($ZipPath)) {
    $distRoot = Join-Path $RepoRoot 'dist'
    $latestZip = Get-ChildItem -LiteralPath $distRoot -Filter 'FrameShelf-*-win64.zip' -File -ErrorAction SilentlyContinue |
        Sort-Object LastWriteTime -Descending | Select-Object -First 1
    if ($null -eq $latestZip) {
        throw "No dist\FrameShelf-*-win64.zip found (run scripts\build.ps1 -Zip first)."
    }
    $ZipPath = $latestZip.FullName
}

if (-not [string]::IsNullOrWhiteSpace($ZipPath)) {
    $ZipPath = (Resolve-Path -LiteralPath $ZipPath).Path
    $hashPath = "$ZipPath.sha256"
    if (Test-Path -LiteralPath $hashPath -PathType Leaf) {
        $expected = ((Get-Content -LiteralPath $hashPath -Raw -Encoding UTF8).Trim() -split '\s+')[0].ToLowerInvariant()
        $actual = (Get-FileHash -LiteralPath $ZipPath -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actual -ne $expected) { throw "Zip SHA-256 mismatch: $actual != $expected" }
        Write-Info "Zip SHA-256 matches sidecar: $actual"
    }
    if (Test-Path -LiteralPath $Root) { Remove-Item -LiteralPath $Root -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $ExtractRoot | Out-Null
    Write-Info "Extracting $ZipPath"
    Expand-Archive -LiteralPath $ZipPath -DestinationPath $ExtractRoot -Force
    $exeFound = Get-ChildItem -LiteralPath $ExtractRoot -Filter 'frameshelf.exe' -File -Recurse |
        Where-Object { $_.DirectoryName -eq (Join-Path $ExtractRoot 'FrameShelf') -or $_.DirectoryName -eq $ExtractRoot } |
        Select-Object -First 1
    if ($null -eq $exeFound) { throw 'Extracted zip does not contain frameshelf.exe.' }
    $PackageDir = $exeFound.DirectoryName
} else {
    $PackageDir = (Resolve-Path -LiteralPath $PackageDir).Path
    if (Test-Path -LiteralPath $Root) { Remove-Item -LiteralPath $Root -Recurse -Force }
}
$Exe = Join-Path $PackageDir 'frameshelf.exe'
if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) { throw "Missing executable: $Exe" }

$requiredFiles = @(
    'frameshelf.exe',
    'libmpv-2.dll',
    'libmediainfo.dll',
    'libcrypto-4-x64.dll',
    'msvcp140.dll',
    'vcruntime140.dll',
    'vcruntime140_1.dll',
    'LICENSE',
    'THIRD_PARTY_NOTICES.md',
    'licenses/README.md',
    'licenses/msvc-runtime/README.md',
    'sources/SHA256SUMS',
    'sources/versions.lock',
    'sources/fetch-libmpv.ps1',
    'sources/libmpv-dependencies.md',
    'sources/THIRD_PARTY_NOTICES.md'
)
foreach ($rel in $requiredFiles) {
    $path = Join-Path $PackageDir ($rel.Replace('/', '\'))
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) { throw "Package is missing required file: $rel" }
}
$webview = @(Get-ChildItem -LiteralPath $PackageDir -Recurse -File -ErrorAction SilentlyContinue |
    Where-Object { $_.Name -match 'WebView2' })
if ($webview.Count -gt 0) { throw "Unexpected WebView2 files in package: $($webview.Name -join ', ')" }
Write-Info "Required package files present in $PackageDir"

New-Item -ItemType Directory -Force -Path $LocalAppData | Out-Null
$fixture = Join-Path $RepoRoot 'tests\fixtures\legacy-library'
Copy-Item -LiteralPath $fixture -Destination $Library -Recurse -Force
$libraryName = ''
$manifestPath = Join-Path $Library '.frameshelf\library.json'
if (Test-Path -LiteralPath $manifestPath -PathType Leaf) {
    $libraryName = [string]((Get-Content -LiteralPath $manifestPath -Raw -Encoding UTF8 | ConvertFrom-Json).name)
}

$oldLocal = $env:LOCALAPPDATA
$oldPath = $env:PATH
$oldCpuFirst = [Environment]::GetEnvironmentVariable('RUNE_CPU_FIRST', 'Process')
$oldWgpuAdapter = [Environment]::GetEnvironmentVariable('WGPU_ADAPTER_NAME', 'Process')
$env:LOCALAPPDATA = $LocalAppData
$env:PATH = "$env:SystemRoot\System32;$env:SystemRoot"
switch ($RendererMode) {
    'cpu-only' {
        [Environment]::SetEnvironmentVariable('RUNE_CPU_FIRST', 'only', 'Process')
        [Environment]::SetEnvironmentVariable('WGPU_ADAPTER_NAME', $null, 'Process')
    }
    'warp' {
        [Environment]::SetEnvironmentVariable('RUNE_CPU_FIRST', 'off', 'Process')
        [Environment]::SetEnvironmentVariable('WGPU_ADAPTER_NAME', 'Microsoft Basic Render Driver', 'Process')
    }
    default {
        if ($null -ne $oldCpuFirst) { [Environment]::SetEnvironmentVariable('RUNE_CPU_FIRST', $oldCpuFirst, 'Process') }
        if ($null -ne $oldWgpuAdapter) { [Environment]::SetEnvironmentVariable('WGPU_ADAPTER_NAME', $oldWgpuAdapter, 'Process') }
    }
}
Write-Info "Renderer mode: $RendererMode"
$proc = $null
try {
    $proc = Start-Process -FilePath $Exe -ArgumentList @('--library', ('"' + $Library + '"')) -WorkingDirectory $PackageDir -PassThru
    $deadline = (Get-Date).AddSeconds($WaitSeconds)
    $title = ''
    while ((Get-Date) -lt $deadline) {
        Start-Sleep -Milliseconds 250
        $proc.Refresh()
        if ($proc.HasExited) { throw "Process exited early with code $($proc.ExitCode)." }
        if ($proc.MainWindowHandle -ne 0 -and -not [string]::IsNullOrWhiteSpace($proc.MainWindowTitle)) {
            $currentTitle = $proc.MainWindowTitle
            if ([string]::IsNullOrWhiteSpace($libraryName) -or $currentTitle.Contains($libraryName)) {
                $title = $currentTitle
                break
            }
        }
    }
    if ([string]::IsNullOrWhiteSpace($title)) { throw "Main window was not shown within $WaitSeconds seconds." }
    if ($title -notmatch 'FrameShelf') { throw "Unexpected main window title: $title" }

    $packagePrefix = $PackageDir.TrimEnd('\') + '\'
    $loadedRuntime = @($proc.Modules | Where-Object { $_.ModuleName -match '^(msvcp140|vcruntime140|vcruntime140_1)\.dll$' } |
        Select-Object ModuleName, FileName)
    $loadedNames = @($loadedRuntime | ForEach-Object { $_.ModuleName.ToLowerInvariant() })
    foreach ($rtName in @('msvcp140.dll', 'vcruntime140.dll', 'vcruntime140_1.dll')) {
        if ($loadedNames -notcontains $rtName) { throw "Expected runtime DLL was not loaded: $rtName" }
        $module = $loadedRuntime | Where-Object { $_.ModuleName.ToLowerInvariant() -eq $rtName } | Select-Object -First 1
        if (-not ([string]$module.FileName).ToLowerInvariant().StartsWith($packagePrefix.ToLowerInvariant())) {
            throw "Runtime $rtName was loaded from outside the package: $($module.FileName)"
        }
    }
    Write-Info ("Runtime loaded from package: " + ((@($loadedRuntime | ForEach-Object { $_.ModuleName }) | Sort-Object) -join ', '))

    for ($attempt = 0; $attempt -lt 5; $attempt++) {
        if ($attempt -eq 0) { Start-Sleep -Milliseconds 2500 } else { Start-Sleep -Milliseconds 1000 }
        $proc.Refresh()
        if ($proc.HasExited) { break }
        $null = $proc.CloseMainWindow()
        if ($proc.WaitForExit(5000)) { break }
    }
    if (-not $proc.HasExited) {
        $proc.Kill(); $proc.WaitForExit()
        throw 'Process did not exit after WM_CLOSE retries.'
    }
    if ($proc.ExitCode -ne 0) { throw "Process exited with code $($proc.ExitCode)." }

    Write-Info "Window title: $title; exit code: 0; isolated PATH and LOCALAPPDATA"
    Write-Info 'Clean package verification passed'
    exit 0
} finally {
    if ($null -ne $proc) {
        try {
            $proc.Refresh()
            if (-not $proc.HasExited) { $proc.Kill(); $proc.WaitForExit() }
        } catch { }
    }
    $env:LOCALAPPDATA = $oldLocal
    $env:PATH = $oldPath
    [Environment]::SetEnvironmentVariable('RUNE_CPU_FIRST', $oldCpuFirst, 'Process')
    [Environment]::SetEnvironmentVariable('WGPU_ADAPTER_NAME', $oldWgpuAdapter, 'Process')
}
