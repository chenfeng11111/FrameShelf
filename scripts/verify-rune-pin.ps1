#requires -Version 5.1
<#
.SYNOPSIS
    Verify that the pinned Rune revision is consistent across the repository.

.DESCRIPTION
    `.rune-pin.json` is the single source of truth for the Rune git revision.
    This script checks that every Rune dependency declared in the workspace
    `Cargo.toml` and every Rune entry locked in `Cargo.lock` (both the `rev`
    query and the resolved `#commit` fragment) uses exactly that revision, so a
    partially updated pin cannot slip through.

    Exits with code 1 (and prints every mismatch) when anything disagrees.

.NOTES
    Kept ASCII-only on purpose: Windows PowerShell 5.1 reads BOM-less .ps1
    files using the system ANSI code page, which breaks non-ASCII literals.
#>
[CmdletBinding()]
param()

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$pinPath = Join-Path $repoRoot '.rune-pin.json'
$cargoTomlPath = Join-Path $repoRoot 'Cargo.toml'
$cargoLockPath = Join-Path $repoRoot 'Cargo.lock'

function Fail {
    param([Parameter(Mandatory = $true)][string[]]$Messages)

    foreach ($message in $Messages) {
        Write-Host "[verify-rune-pin][ERROR] $message" -ForegroundColor Red
    }
    exit 1
}

if (-not (Test-Path -LiteralPath $pinPath -PathType Leaf)) {
    Fail "Missing pin file: $pinPath"
}

$pin = Get-Content -LiteralPath $pinPath -Raw -Encoding UTF8 | ConvertFrom-Json
$pinnedRepo = [string]$pin.repo
$pinnedRev = [string]$pin.rev
if ([string]::IsNullOrWhiteSpace($pinnedRepo) -or [string]::IsNullOrWhiteSpace($pinnedRev)) {
    Fail "Invalid pin file (repo/rev must be non-empty): $pinPath"
}
if ($pinnedRev -notmatch '^[0-9a-fA-F]{40}$') {
    Fail "Invalid pin file (rev must be a full 40-hex commit SHA): $pinnedRev"
}

function Get-Revs {
    param(
        [Parameter(Mandatory = $true)][string]$Text,
        [Parameter(Mandatory = $true)][string]$Pattern,
        [Parameter(Mandatory = $true)][string]$Repo
    )

    $revs = [System.Collections.Generic.List[object]]::new()
    foreach ($match in [regex]::Matches($Text, $Pattern)) {
        if ($match.Groups['repo'].Value -ne $Repo) { continue }
        $commit = ''
        if ($match.Groups['commit'].Success) { $commit = $match.Groups['commit'].Value }
        $revs.Add([pscustomobject]@{ Rev = $match.Groups['rev'].Value; Commit = $commit })
    }
    return $revs
}

$errors = [System.Collections.Generic.List[string]]::new()

# 1. Workspace manifest: every `git = "<repo>", rev = "<rev>"` dependency.
$cargoToml = Get-Content -LiteralPath $cargoTomlPath -Raw -Encoding UTF8
$manifestRevs = @(Get-Revs -Text $cargoToml `
        -Pattern 'git\s*=\s*"(?<repo>[^"]+)"\s*,\s*rev\s*=\s*"(?<rev>[^"]+)"' `
        -Repo $pinnedRepo)
if ($manifestRevs.Count -eq 0) {
    $errors.Add("Cargo.toml declares no git dependency for $pinnedRepo (pin file may be stale)")
}
foreach ($entry in $manifestRevs) {
    if ($entry.Rev -ne $pinnedRev) {
        $errors.Add("Cargo.toml Rune revision differs from .rune-pin.json: $($entry.Rev) (pinned: $pinnedRev)")
    }
}

# 2. Lock file: every `source = "git+<repo>?rev=<rev>#<commit>"` entry.
$lockRevs = @()
if (Test-Path -LiteralPath $cargoLockPath -PathType Leaf) {
    $cargoLock = Get-Content -LiteralPath $cargoLockPath -Raw -Encoding UTF8
    $lockRevs = @(Get-Revs -Text $cargoLock `
            -Pattern 'source\s*=\s*"git\+(?<repo>[^"?]+)\?rev=(?<rev>[0-9a-fA-F]{7,40})(?:#(?<commit>[0-9a-fA-F]{7,40}))?"' `
            -Repo $pinnedRepo)
    if ($lockRevs.Count -eq 0) {
        $errors.Add("Cargo.lock has no entry for $pinnedRepo (run cargo to refresh the lock file)")
    }
    foreach ($entry in $lockRevs) {
        if ($entry.Rev -ne $pinnedRev) {
            $errors.Add("Cargo.lock Rune revision differs from .rune-pin.json: $($entry.Rev) (pinned: $pinnedRev)")
        }
        if ($entry.Commit -and $entry.Commit -ne $pinnedRev) {
            $errors.Add("Cargo.lock Rune commit differs from .rune-pin.json: $($entry.Commit) (pinned: $pinnedRev)")
        }
    }
} else {
    $errors.Add("Missing lock file: $cargoLockPath")
}

if ($errors.Count -gt 0) {
    Fail $errors.ToArray()
}

Write-Host "[verify-rune-pin] OK: $pinnedRepo @ $pinnedRev (Cargo.toml: $($manifestRevs.Count), Cargo.lock: $($lockRevs.Count) entries match)"
