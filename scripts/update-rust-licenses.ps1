#requires -Version 5.1
<#
.SYNOPSIS
    Regenerate licenses/rust-dependencies/ from Cargo.lock / cargo metadata.

.DESCRIPTION
    Collects every third-party Rust crate that FrameShelf builds for the
    x86_64-pc-windows-msvc target, copies the license files shipped inside
    each crate checkout into licenses/rust-dependencies/<name>-<version>/,
    and writes README.md + manifest.json.

    Crate sources must already exist locally (run `cargo fetch --locked` and
    build once). The script works offline and never downloads anything.
#>
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$DestRoot = Join-Path $RepoRoot 'licenses\rust-dependencies'
$RuneSharedDest = Join-Path $RepoRoot 'licenses\rune'
$SkiaWrapperLicense = Join-Path $RepoRoot 'licenses\skia\LICENSE-rust-skia'

Push-Location $RepoRoot
try {
    $cargo = Get-Command cargo -ErrorAction SilentlyContinue
    if ($null -eq $cargo) { throw 'cargo not found in PATH.' }

    Write-Host '[rust-licenses] reading cargo metadata (offline, locked, windows x64)'
    $metadataText = (& $cargo.Source metadata --offline --locked --filter-platform x86_64-pc-windows-msvc --format-version 1) -join "`n"
    if ($LASTEXITCODE -ne 0) { throw "cargo metadata failed with exit code $LASTEXITCODE" }
    $metadata = $metadataText | ConvertFrom-Json

    $packages = @($metadata.packages | Where-Object {
        $_.source -and $_.source -notmatch '^path\+'
    } | Sort-Object name, version)
    if ($packages.Count -eq 0) { throw 'cargo metadata returned no third-party packages.' }

    if (Test-Path -LiteralPath $DestRoot) {
        Remove-Item -LiteralPath $DestRoot -Recurse -Force
    }
    New-Item -ItemType Directory -Force -Path $DestRoot | Out-Null

    # Rune shared notices/fonts (all Rune workspace crates point at one revision).
    $runeRoot = $null
    $runePackage = $packages | Where-Object { $_.name -eq 'rune' } | Select-Object -First 1
    if ($null -ne $runePackage) {
        $dir = Split-Path -Parent $runePackage.manifest_path
        while ($dir -and -not (Test-Path -LiteralPath (Join-Path $dir 'LICENSE'))) {
            $parent = Split-Path -Parent $dir
            if ($parent -eq $dir) { break }
            $dir = $parent
        }
        if (Test-Path -LiteralPath (Join-Path $dir 'LICENSE')) { $runeRoot = $dir }
    }
    if ($null -ne $runeRoot) {
        New-Item -ItemType Directory -Force -Path $RuneSharedDest | Out-Null
        foreach ($copy in @(
            @{ Src = 'LICENSE'; Dst = 'LICENSE' },
            @{ Src = 'THIRD_PARTY_NOTICES.md'; Dst = 'THIRD_PARTY_NOTICES.md' },
            @{ Src = 'crates\rune-a11y\THIRD_PARTY_NOTICES.md'; Dst = 'rune-a11y-THIRD_PARTY_NOTICES.md' },
            @{ Src = 'crates\rune-text-fonts\assets\Inter-LICENSE.txt'; Dst = 'fonts\Inter-LICENSE.txt' },
            @{ Src = 'crates\rune-text-fonts\assets\IBMPlexMono-LICENSE.txt'; Dst = 'fonts\IBMPlexMono-LICENSE.txt' }
        )) {
            $srcPath = Join-Path $runeRoot $copy.Src
            if (Test-Path -LiteralPath $srcPath) {
                $dstPath = Join-Path $RuneSharedDest $copy.Dst
                $dstParent = Split-Path -Parent $dstPath
                if (-not (Test-Path -LiteralPath $dstParent)) { New-Item -ItemType Directory -Force -Path $dstParent | Out-Null }
                Copy-Item -LiteralPath $srcPath -Destination $dstPath -Force
            }
        }
    }

    $licenseFileRegex = '^(LICENSE|LICENCE|COPYING|NOTICE|UNLICENSE|COPYRIGHT)'
    $manifestEntries = New-Object System.Collections.Generic.List[object]

    foreach ($pkg in $packages) {
        $srcDir = Split-Path -Parent $pkg.manifest_path
        $folderName = "$($pkg.name)-$($pkg.version)"
        $dstDir = Join-Path $DestRoot $folderName
        New-Item -ItemType Directory -Force -Path $dstDir | Out-Null

        $copied = New-Object System.Collections.Generic.List[string]
        $localLicenseFiles = @(Get-ChildItem -LiteralPath $srcDir -File -ErrorAction SilentlyContinue |
            Where-Object { $_.Name -match $licenseFileRegex } | Sort-Object Name)
        foreach ($file in $localLicenseFiles) {
            Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $dstDir $file.Name) -Force
            $copied.Add($file.Name)
        }

        # Crates in the Rune workspace share the repository root MIT LICENSE.
        if ($null -ne $runeRoot -and $pkg.source -like 'git+https://github.com/anomalyco/rune*') {
            if (-not (Test-Path -LiteralPath (Join-Path $dstDir 'LICENSE'))) {
                Copy-Item -LiteralPath (Join-Path $runeRoot 'LICENSE') -Destination (Join-Path $dstDir 'LICENSE') -Force
                $copied.Add('LICENSE')
            }
            if ($pkg.name -eq 'rune-text-fonts') {
                $fontsDest = Join-Path $dstDir 'fonts'
                New-Item -ItemType Directory -Force -Path $fontsDest | Out-Null
                foreach ($fontLicense in @('Inter-LICENSE.txt', 'IBMPlexMono-LICENSE.txt')) {
                    $srcFont = Join-Path $runeRoot "crates\rune-text-fonts\assets\$fontLicense"
                    if (Test-Path -LiteralPath $srcFont) {
                        Copy-Item -LiteralPath $srcFont -Destination (Join-Path $fontsDest $fontLicense) -Force
                        $copied.Add("fonts/$fontLicense")
                    }
                }
            }
        }

        # skia-safe / skia-bindings crates.io packages do not bundle the
        # workspace LICENSE file; copy the rust-skia MIT text fetched from
        # the pinned upstream repository.
        if (@('skia-safe', 'skia-bindings') -contains $pkg.name) {
            if (-not (Test-Path -LiteralPath $SkiaWrapperLicense)) {
                throw "Missing $SkiaWrapperLicense (rust-skia MIT license text)."
            }
            Copy-Item -LiteralPath $SkiaWrapperLicense -Destination (Join-Path $dstDir 'LICENSE-rust-skia') -Force
            $copied.Add('LICENSE-rust-skia')
        }

        if ($copied.Count -eq 0) {
            throw "No license files found for $($pkg.name) $($pkg.version) at $srcDir"
        }

        $manifestEntries.Add([ordered]@{
            name = [string]$pkg.name
            version = [string]$pkg.version
            license = [string]$pkg.license
            repository = [string]$pkg.repository
            source = [string]$pkg.source
            directory = $folderName
            files = @($copied | Sort-Object)
        })
    }

    $manifest = [ordered]@{
        generatedBy = 'scripts/update-rust-licenses.ps1'
        target = 'x86_64-pc-windows-msvc'
        lockfile = 'Cargo.lock'
        packageCount = $manifestEntries.Count
        packages = $manifestEntries
    }
    $manifestJson = $manifest | ConvertTo-Json -Depth 6
    $utf8 = New-Object System.Text.UTF8Encoding($false)
    [IO.File]::WriteAllText((Join-Path $DestRoot 'manifest.json'), $manifestJson.Replace("`r`n", "`n") + "`n", $utf8)

    $lines = New-Object System.Collections.Generic.List[string]
    $lines.Add('# Rust 第三方依赖许可证清单')
    $lines.Add('')
    $lines.Add('本目录由 `scripts/update-rust-licenses.ps1` 根据 `Cargo.lock` 生成，收录 FrameShelf 在')
    $lines.Add('`x86_64-pc-windows-msvc` 目标上实际构建的全部第三方 Rust crate（含 Rune 工作区 crate 与')
    $lines.Add('其传递依赖）。每个子目录保存对应 crate 源码包中随附的许可证原文；Rune 工作区 crate 共享')
    $lines.Add('根仓库 MIT 许可证，字体资产另附 SIL OFL 1.1 文本，完整第三方声明见')
    $lines.Add('`licenses/rune/THIRD_PARTY_NOTICES.md`。`skia-safe` / `skia-bindings` 的 wrapper 为 MIT，')
    $lines.Add('取自上游 rust-skia（`licenses/skia/LICENSE-rust-skia`）；Skia 自身 BSD-3-Clause 见')
    $lines.Add('`licenses/skia/LICENSE`。')
    $lines.Add('')
    $lines.Add("共 **$($manifestEntries.Count)** 个 crate。机器可读清单：`manifest.json`。")
    $lines.Add('')
    $lines.Add('| crate | 版本 | 许可证（Cargo.toml） | 源码仓库 | 许可证文件 |')
    $lines.Add('| --- | --- | --- | --- | --- |')
    foreach ($entry in $manifestEntries) {
        $repo = if ([string]::IsNullOrWhiteSpace($entry.repository)) { '—' } else { $entry.repository }
        $filesCell = (@($entry.files | ForEach-Object { "$($entry.directory)/$_" }) -join '<br>')
        $lines.Add("| ``$($entry.name)`` | $($entry.version) | $($entry.license) | $repo | $filesCell |")
    }
    $lines.Add('')
    [IO.File]::WriteAllText((Join-Path $DestRoot 'README.md'), ($lines -join "`n") + "`n", $utf8)

    Write-Host "[rust-licenses] wrote $($manifestEntries.Count) packages and $((Get-ChildItem -LiteralPath $DestRoot -Recurse -File).Count) files"
    exit 0
} finally {
    Pop-Location
}
