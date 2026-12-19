param(
    [string]$OutDir = "C:\Users\chenf\AppData\Local\Temp\opencode\animated-formats-media"
)

$ErrorActionPreference = "Stop"

# git URL rewrite only for this process (never persisted to git config).
$env:GIT_CONFIG_COUNT = "1"
$env:GIT_CONFIG_KEY_0 = "url.https://gh-proxy.com/https://github.com/.insteadOf"
$env:GIT_CONFIG_VALUE_0 = "https://github.com/"

Push-Location (Join-Path $PSScriptRoot "..")
try {
    cargo run --release --bin make_assets -- $OutDir
    if ($LASTEXITCODE -ne 0) { throw "make_assets failed with exit code $LASTEXITCODE" }
} finally {
    Pop-Location
}
