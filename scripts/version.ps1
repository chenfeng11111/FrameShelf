function Get-FrameShelfVersion {
    param([Parameter(Mandatory = $true)][string]$RepoRoot)

    $cargoToml = Get-Content -LiteralPath (Join-Path $RepoRoot 'Cargo.toml') -Raw -Encoding UTF8
    $match = [regex]::Match($cargoToml, '(?m)^version\s*=\s*"(\d+)\.(\d+)\.(\d+)"')
    if (-not $match.Success) {
        throw 'Unable to read three-part workspace version from Cargo.toml.'
    }
    return "$($match.Groups[1].Value).$($match.Groups[2].Value).$($match.Groups[3].Value)"
}
