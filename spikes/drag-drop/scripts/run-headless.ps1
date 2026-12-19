# Headless Rune scripted run: drives synthetic drag_files / drop_files events and saves PNG snaps.
param(
    [string]$Exe = (Join-Path $PSScriptRoot "..\target\debug\frameshelf-drag-drop.exe"),
    [string]$Fixtures = "C:\Users\chenf\AppData\Local\Temp\opencode\drag-drop-fixtures",
    [string]$Out = "C:\Users\chenf\AppData\Local\Temp\opencode\drag-drop-spike\headless"
)

$ErrorActionPreference = "Stop"
$Exe = [System.IO.Path]::GetFullPath($Exe)
if (-not (Test-Path $Exe)) { throw "Executable not found: $Exe (build with: cargo build --bin frameshelf-drag-drop)" }
if (-not (Test-Path (Join-Path $Fixtures "album"))) {
    & (Join-Path $PSScriptRoot "make-fixtures.ps1") -Root $Fixtures | Out-Host
}
New-Item -ItemType Directory -Force -Path $Out | Out-Null

function Fwd([string]$p) { return ($p -replace '\\', '/') }
$still = Fwd (Join-Path $Fixtures "still.png")
$album = Fwd (Join-Path $Fixtures "album")
$notes = Fwd (Join-Path $Fixtures "notes.txt")

# -InputObject keeps a one-element event list as a JSON array (piping would unwrap it to an object).
$hoverEvents = @(
    @{ t = 0.05; drag_files = @{ paths = @($still, $album, $notes); key = "drop-zone" } }
)
$dropEvents = @(
    @{ t = 0.05; drag_files = @{ paths = @($still, $album, $notes); key = "drop-zone" } },
    @{ t = 0.15; drop_files = @{ paths = @($still, $album, $notes, $still); key = "drop-zone" } }
)
$rejectedEvents = @(
    @{ t = 0.05; drag_files = @{ paths = @($notes); key = "drop-zone" } }
)
$hoverScript = ConvertTo-Json -InputObject $hoverEvents -Depth 6
$dropScript = ConvertTo-Json -InputObject $dropEvents -Depth 6
$rejectedScript = ConvertTo-Json -InputObject $rejectedEvents -Depth 6

# Rune's JSON parser rejects a UTF-8 BOM, so write BOM-less UTF-8 explicitly.
$utf8NoBom = New-Object System.Text.UTF8Encoding($false)
[IO.File]::WriteAllText((Join-Path $Out "hover.json"), $hoverScript, $utf8NoBom)
[IO.File]::WriteAllText((Join-Path $Out "drop.json"), $dropScript, $utf8NoBom)
[IO.File]::WriteAllText((Join-Path $Out "rejected.json"), $rejectedScript, $utf8NoBom)

$env:FS_DRAGDROP_LOG = Join-Path $Out "app.log"
Remove-Item -Force $env:FS_DRAGDROP_LOG -ErrorAction SilentlyContinue

function Run-Native([string]$Name, [string[]]$NativeArgs) {
    Write-Output "== $Name =="
    # Rune prints its GPU/frame summary to stderr; Windows PowerShell 5.1 turns stderr into a
    # terminating NativeCommandError when $ErrorActionPreference is Stop, so relax it here.
    $old = $ErrorActionPreference
    $ErrorActionPreference = "Continue"
    $captured = & $Exe @NativeArgs 2>&1 | Out-String
    $code = $LASTEXITCODE
    $ErrorActionPreference = $old
    [IO.File]::WriteAllText((Join-Path $Out "$Name.out.txt"), $captured, (New-Object System.Text.UTF8Encoding($false)))
    Write-Output "exit=$code"
    if ($code -ne 0) { Write-Output $captured }
}

Run-Native "hover" @("--script", (Join-Path $Out "hover.json"), "--frames", "20", "--snap", (Join-Path $Out "hover.png"))
Run-Native "rejected" @("--script", (Join-Path $Out "rejected.json"), "--frames", "20", "--snap", (Join-Path $Out "rejected.png"))
Run-Native "import" @("--script", (Join-Path $Out "drop.json"), "--frames", "45", "--snap", (Join-Path $Out "import.png"))
Run-Native "tree" @("--script", (Join-Path $Out "drop.json"), "--frames", "45", "--tree", (Join-Path $Out "import-tree.json"))

Get-ChildItem $Out | Select-Object Name, Length | Format-Table -AutoSize | Out-Host
Write-Output "== app.log (headless synthetic drop) =="
if (Test-Path $env:FS_DRAGDROP_LOG) { Get-Content $env:FS_DRAGDROP_LOG | Out-Host }
