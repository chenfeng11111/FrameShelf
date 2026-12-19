param(
    [string]$MediaDir = "C:\Users\chenf\AppData\Local\Temp\opencode\animated-formats-media"
)

$ErrorActionPreference = "Stop"

$env:ANIMATED_FORMATS_MEDIA = $MediaDir

& (Join-Path $PSScriptRoot "gen-media.ps1") -OutDir $MediaDir

Push-Location (Join-Path $PSScriptRoot "..")
try {
    cargo build --release --bin animated-formats
    if ($LASTEXITCODE -ne 0) { throw "build failed" }
    cargo test --release --test verify -- --nocapture
    if ($LASTEXITCODE -ne 0) { throw "tests failed" }
} finally {
    Pop-Location
}
