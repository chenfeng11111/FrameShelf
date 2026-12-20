#requires -Version 5.1
<#
.SYNOPSIS
    Two-phase verification of the update path (P5-15).

.DESCRIPTION
    Phase Prepare:
      - Creates an isolated verification root under target\update-path-verification
        with a copy of tests\fixtures\legacy-library and a custom settings.json
        under a redirected LOCALAPPDATA.
      - Launches the *currently assembled* dist\FrameShelf\frameshelf.exe with
        --library, waits for the main window, closes it gracefully, and records
        hashes of the library data and the preserved settings fields.

    Phase Verify (run after rebuilding with scripts\build.ps1):
      - Launches the freshly assembled executable against the same isolated
        user data, closes it, and verifies:
          * .frameshelf data files are byte-identical (no migration/loss)
          * settings.json custom fields are preserved (layout fields may update)
          * no .frameshelf.discarded / settings.json.bad was produced
          * dist\FrameShelf has no WebView2 dependency files

    Real user data (%LOCALAPPDATA%\FrameShelf) is never touched.
#>
[CmdletBinding()]
param(
    [ValidateSet('Prepare','Verify')]
    [string]$Phase = 'Prepare',
    [int]$WaitSeconds = 12
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$Root = Join-Path $RepoRoot 'target\update-path-verification'
$LocalAppData = Join-Path $Root 'localappdata'
$SettingsDir = Join-Path $LocalAppData 'FrameShelf'
$SettingsPath = Join-Path $SettingsDir 'settings.json'
$Library = Join-Path $Root 'Library'
$StatePath = Join-Path $Root 'state.json'
$Exe = Join-Path $RepoRoot 'dist\FrameShelf\frameshelf.exe'

function Write-Info([string]$Message) { Write-Host "[update-path] $Message" }

function Get-FileHashes([string]$Dir) {
    $result = [ordered]@{}
    if (-not (Test-Path -LiteralPath $Dir)) { return $result }
    $prefix = (Resolve-Path -LiteralPath $Dir).Path.TrimEnd('\') + '\'
    Get-ChildItem -LiteralPath $Dir -Recurse -File | Sort-Object FullName | ForEach-Object {
        if ($_.Name -like '*.db-shm' -or $_.Name -like '*.db-wal') { return }
        $rel = $_.FullName.Substring($prefix.Length).Replace('\', '/')
        $result[$rel] = (Get-FileHash -LiteralPath $_.FullName -Algorithm SHA256).Hash.ToLowerInvariant()
    }
    return $result
}

function Get-StableSettings([string]$Path) {
    $raw = Get-Content -LiteralPath $Path -Raw -Encoding UTF8 | ConvertFrom-Json
    $recent = @($raw.recentLibraries | ForEach-Object { [ordered]@{ path = [string]$_.path; name = [string]$_.name } })
    return [ordered]@{
        windowWidth = [double]$raw.windowWidth
        windowHeight = [double]$raw.windowHeight
        leftColumnRatio = [double]$raw.leftColumnRatio
        rightColumnRatio = [double]$raw.rightColumnRatio
        duplicatePreviewRatio = [double]$raw.duplicatePreviewRatio
        duplicateToleranceMs = [int]$raw.duplicateToleranceMs
        leftTopRatio = [double]$raw.leftTopRatio
        rightTopRatio = [double]$raw.rightTopRatio
        itemsPerRow = [int]$raw.itemsPerRow
        ffmpegPath = if ($null -eq $raw.ffmpegPath) { $null } else { [string]$raw.ffmpegPath }
        playbackRate = [double]$raw.playbackRate
        ratingNote = [string]$raw.ratingNote
        thumbnailCacheLimitBytes = [long]$raw.thumbnailCacheLimitBytes
        recentLibraries = $recent
        dialogSizes = $raw.dialogSizes
    }
}

function Start-And-CloseApp {
    if (-not (Test-Path -LiteralPath $Exe -PathType Leaf)) {
        throw "Missing executable: $Exe (run scripts\build.ps1 first)."
    }
    $oldLocal = $env:LOCALAPPDATA
    $env:LOCALAPPDATA = $LocalAppData
    try {
        $proc = Start-Process -FilePath $Exe -ArgumentList '--library', $Library -WorkingDirectory (Split-Path -Parent $Exe) -PassThru
        $deadline = (Get-Date).AddSeconds($WaitSeconds)
        $windowSeen = $false
        $title = ''
        while ((Get-Date) -lt $deadline) {
            Start-Sleep -Milliseconds 250
            $proc.Refresh()
            if ($proc.HasExited) { break }
            if ($proc.MainWindowHandle -ne 0) {
                $windowSeen = $true
                $title = $proc.MainWindowTitle
                if (-not [string]::IsNullOrWhiteSpace($title)) { break }
            }
        }
        if (-not $windowSeen) {
            if (-not $proc.HasExited) { $proc.Kill(); $proc.WaitForExit() }
            throw "Main window was not shown within $WaitSeconds seconds."
        }
        if ($proc.HasExited) { throw "Process exited early with code $($proc.ExitCode)." }
        # Let initial async load/render finish before sending WM_CLOSE; retry if
        # the first WM_CLOSE arrives while the window is still settling.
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
        return [ordered]@{ windowSeen = $true; title = $title; exitCode = $proc.ExitCode }
    } finally {
        $env:LOCALAPPDATA = $oldLocal
    }
}

if ($Phase -eq 'Prepare') {
    if (Test-Path -LiteralPath $Root) { Remove-Item -LiteralPath $Root -Recurse -Force }
    New-Item -ItemType Directory -Force -Path $SettingsDir | Out-Null
    $fixture = Join-Path $RepoRoot 'tests\fixtures\legacy-library'
    Copy-Item -LiteralPath $fixture -Destination $Library -Recurse -Force
    $settings = [ordered]@{
        windowWidth = 1320; windowHeight = 840; windowLeft = 120; windowTop = 80; windowMaximized = $false
        leftColumnRatio = 0.20061728395061729; rightColumnRatio = 0.2932098765432099
        duplicatePreviewRatio = 0.3134; duplicateToleranceMs = 500
        leftTopRatio = 0.6; rightTopRatio = 0.6
        itemsPerRow = 6; ffmpegPath = $null; playbackRate = 1.5
        ratingNote = 'P5-15 update path check'
        thumbnailCacheLimitBytes = 1073741824
        recentLibraries = @([ordered]@{ path = $Library; name = 'UpdatePathLibrary'; lastOpened = '2026-12-20T07:00:00+00:00' })
        dialogSizes = [ordered]@{
            duplicateVideos = [ordered]@{ width = 1440; height = 960 }
            importMedia = [ordered]@{ width = 900; height = 640 }
            moveTo = [ordered]@{ width = 520; height = 600 }
            tagPicker = [ordered]@{ width = 560; height = 640 }
        }
    }
    $utf8 = New-Object System.Text.UTF8Encoding($false)
    [IO.File]::WriteAllText($SettingsPath, ($settings | ConvertTo-Json -Depth 6), $utf8)

    # First open may migrate the copied fixture to the current schema; that is
    # the baseline for the subsequent rebuild/update verification.
    $run = Start-And-CloseApp
    $frameshelfDir = Join-Path $Library '.frameshelf'
    $state = [ordered]@{
        phase = 'prepared'
        timestamp = (Get-Date).ToString('o')
        executable = [ordered]@{
            path = $Exe
            sha256 = (Get-FileHash -LiteralPath $Exe -Algorithm SHA256).Hash.ToLowerInvariant()
            fileVersion = (Get-Item -LiteralPath $Exe).VersionInfo.FileVersion
        }
        libraryHashes = Get-FileHashes $Library
        frameshelfHashes = Get-FileHashes $frameshelfDir
        settings = Get-StableSettings $SettingsPath
        launch = $run
    }
    [IO.File]::WriteAllText($StatePath, ($state | ConvertTo-Json -Depth 8), $utf8)
    Write-Info "Prepared $Library"
    Write-Info "Executable: $Exe ($($state.executable.sha256))"
    Write-Info "Window title: $($run.title); exit code: $($run.exitCode)"
    Write-Info "Hashed $($state.libraryHashes.Count) library file(s)"
    Write-Info 'Now rebuild with scripts\build.ps1, then run this script with -Phase Verify.'
    exit 0
}

# Phase Verify
if (-not (Test-Path -LiteralPath $StatePath)) { throw "Run with -Phase Prepare first (missing $StatePath)." }
$before = Get-Content -LiteralPath $StatePath -Raw -Encoding UTF8 | ConvertFrom-Json
$run = Start-And-CloseApp
$frameshelfDir = Join-Path $Library '.frameshelf'
$afterLibrary = Get-FileHashes $Library
$afterFrameshelf = Get-FileHashes $frameshelfDir
$afterSettings = Get-StableSettings $SettingsPath

$errors = New-Object System.Collections.Generic.List[string]
foreach ($key in @($before.frameshelfHashes.PSObject.Properties.Name)) {
    # SQLite -shm/-wal are transient per-process files, not user data.
    if ($key -like '*.db-shm' -or $key -like '*.db-wal') { continue }
    if (-not $afterFrameshelf.Contains($key)) { $errors.Add("Library data file disappeared: $key"); continue }
    if ($afterFrameshelf[$key] -ne $before.frameshelfHashes.$key) { $errors.Add("Library data file changed: $key") }
}
foreach ($key in @($before.libraryHashes.PSObject.Properties.Name)) {
    if ($key -like '.frameshelf/*') { continue }
    if (-not $afterLibrary.Contains($key)) { $errors.Add("Library file disappeared: $key"); continue }
    if ($afterLibrary[$key] -ne $before.libraryHashes.$key) { $errors.Add("Library file changed: $key") }
}
if (Test-Path -LiteralPath (Join-Path $Library '.frameshelf.discarded')) { $errors.Add('.frameshelf.discarded was created') }
if (Test-Path -LiteralPath ($SettingsPath + '.bad')) { $errors.Add('settings.json.bad was created') }

$beforeSettingsJson = $before.settings | ConvertTo-Json -Depth 6 -Compress
$afterSettingsJson = $afterSettings | ConvertTo-Json -Depth 6 -Compress
if ($beforeSettingsJson -ne $afterSettingsJson) {
    $errors.Add("Stable settings fields changed: before=$beforeSettingsJson after=$afterSettingsJson")
}
$newExeSha = (Get-FileHash -LiteralPath $Exe -Algorithm SHA256).Hash.ToLowerInvariant()
if ($newExeSha -eq [string]$before.executable.sha256) {
    Write-Host '[update-path][WARN] Executable hash did not change; did you rebuild after Prepare?' -ForegroundColor Yellow
}
$webview = @(Get-ChildItem -LiteralPath (Split-Path -Parent $Exe) -Recurse -File -ErrorAction SilentlyContinue | Where-Object { $_.Name -match 'webview2|WebView2Loader' })
if ($webview.Count -gt 0) { $errors.Add("Unexpected WebView2 files in package: $($webview.Name -join ', ')") }

$result = [ordered]@{
    phase = 'verified'
    timestamp = (Get-Date).ToString('o')
    executableBefore = $before.executable
    executableAfter = [ordered]@{
        path = $Exe
        sha256 = $newExeSha
        fileVersion = (Get-Item -LiteralPath $Exe).VersionInfo.FileVersion
    }
    executableChanged = ($newExeSha -ne [string]$before.executable.sha256)
    launch = $run
    libraryHashCount = $afterLibrary.Count
    frameshelfHashCount = $afterFrameshelf.Count
    settings = $afterSettings
    webView2Files = $webview.Count
    errors = @($errors)
    passed = ($errors.Count -eq 0)
}
$utf8 = New-Object System.Text.UTF8Encoding($false)
[IO.File]::WriteAllText((Join-Path $Root 'result.json'), ($result | ConvertTo-Json -Depth 8), $utf8)
if ($errors.Count -gt 0) {
    Write-Host '[update-path][FAILED]' -ForegroundColor Red
    foreach ($e in $errors) { Write-Host "  - $e" -ForegroundColor Red }
    exit 1
}
Write-Info "Verified $Library"
Write-Info "Executable changed after rebuild: $($result.executableChanged)"
Write-Info "Window title: $($run.title); exit code: $($run.exitCode)"
Write-Info "Library files unchanged: $($afterLibrary.Count); .frameshelf files unchanged: $($afterFrameshelf.Count)"
Write-Info 'Settings custom fields preserved; no WebView2 files in package.'
Write-Info 'Update-path verification passed'
exit 0
