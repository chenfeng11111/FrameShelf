# Real-window verification: launches the Rune app in the background, drives a real OLE drag-and-drop
# from drop_source.exe (CF_HDROP IDataObject + IDropSource + DoDragDrop), captures screenshots,
# checks that the main window came to the foreground, then kills the app.
param(
    [string]$AppExe = (Join-Path $PSScriptRoot "..\target\debug\frameshelf-drag-drop.exe"),
    [string]$HelperExe = (Join-Path $PSScriptRoot "..\target\debug\drop_source.exe"),
    [string]$Fixtures = "C:\Users\chenf\AppData\Local\Temp\opencode\drag-drop-fixtures",
    [string]$Out = "C:\Users\chenf\AppData\Local\Temp\opencode\drag-drop-spike\real",
    [ValidateSet("auto", "rune", "win32")]
    [string]$Mode = "auto",
    [int]$HoverMs = 1100,
    [int]$SettleMs = 1000
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing
if (-not ("DpiAwareShim" -as [type])) {
    Add-Type @"
using System.Runtime.InteropServices;
public static class DpiAwareShim {
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
}
"@
}
# Use physical pixels for Screen bounds and CopyFromScreen (the desktop is 2560x1600 at 150%).
$null = [DpiAwareShim]::SetProcessDPIAware()

$AppExe = [System.IO.Path]::GetFullPath($AppExe)
$HelperExe = [System.IO.Path]::GetFullPath($HelperExe)
if (-not (Test-Path $AppExe)) { throw "App exe not found: $AppExe" }
if (-not (Test-Path $HelperExe)) { throw "Helper exe not found: $HelperExe" }
if (-not (Test-Path (Join-Path $Fixtures "album"))) {
    & (Join-Path $PSScriptRoot "make-fixtures.ps1") -Root $Fixtures | Out-Host
}
New-Item -ItemType Directory -Force -Path $Out | Out-Null

function Save-Screen([string]$Path) {
    $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $bmp = New-Object System.Drawing.Bitmap $bounds.Width, $bounds.Height
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($bounds.Location, [System.Drawing.Point]::Empty, $bounds.Size)
    $bmp.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose()
    $bmp.Dispose()
}

function Save-Crop([string]$Path, [int]$X, [int]$Y, [int]$W, [int]$H) {
    $bounds = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $W = [Math]::Min($W, $bounds.Width - $X)
    $H = [Math]::Min($H, $bounds.Height - $Y)
    $bmp = New-Object System.Drawing.Bitmap $W, $H
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($X, $Y, 0, 0, (New-Object System.Drawing.Size($W, $H)))
    $bmp.Save($Path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose()
    $bmp.Dispose()
}

$log = Join-Path $Out "app-$Mode.log"
$appOut = Join-Path $Out "app-$Mode.stdout.txt"
$appErr = Join-Path $Out "app-$Mode.stderr.txt"
$helperOut = Join-Path $Out "helper-$Mode.stdout.txt"
$helperErr = Join-Path $Out "helper-$Mode.stderr.txt"
Remove-Item -Force $log, $appOut, $appErr, $helperOut, $helperErr -ErrorAction SilentlyContinue
Remove-Item -Force (Join-Path $Out "*-$Mode.png") -ErrorAction SilentlyContinue

$still = Join-Path $Fixtures "still.png"
$album = Join-Path $Fixtures "album"
$notes = Join-Path $Fixtures "notes.txt"

$app = $null
$helper = $null
try {
    $env:FS_DRAGDROP_LOG = $log
    $env:FS_ACTIVATION_MODE = $Mode
    $app = Start-Process -FilePath $AppExe -PassThru -RedirectStandardOutput $appOut -RedirectStandardError $appErr
    Write-Output "app.pid=$($app.Id) mode=$Mode"

    # Wait until on_ready wrote the HWND into the log (max 20 s).
    $ready = $false
    for ($i = 0; $i -lt 100; $i++) {
        Start-Sleep -Milliseconds 200
        if ($app.HasExited) { throw "app exited early with code $($app.ExitCode)" }
        if ((Test-Path $log) -and (Select-String -Path $log -Pattern "app.on_ready" -Quiet)) { $ready = $true; break }
    }
    if (-not $ready) { throw "timed out waiting for app.on_ready / window" }
    Start-Sleep -Milliseconds 1200

    # Physical pixels: at 150% scaling the 1160x780-point window is ~1740x1170 px. Keep the
    # logical size so the spike's fixed-width panels and the 760-point import dialog fit.
    $screen = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
    $targetW = [Math]::Min(1740, $screen.Width - 420)
    $targetH = [Math]::Min(1170, $screen.Height - 100)
    $targetX = [Math]::Max(0, $screen.Width - $targetW - 30)
    $targetY = 40
    $cropX = [Math]::Max(0, $targetX - 10)
    $cropY = 0
    $cropW = [Math]::Min($targetW + 20, $screen.Width - $cropX)
    $cropH = [Math]::Min($targetH + 70, $screen.Height)
    Write-Output "screen=$($screen.Width)x$($screen.Height) target=($targetX,$targetY,$targetW,$targetH)"

    Save-Screen (Join-Path $Out "01-initial-$Mode.png")
    Save-Crop (Join-Path $Out "01-initial-target-$Mode.png") $cropX $cropY $cropW $cropH

    $helperArgLine = "--title `"FrameShelf Drag-Drop Spike`" --hover-ms $HoverMs --settle-ms $SettleMs --target-x $targetX --target-y $targetY --target-w $targetW --target-h $targetH -- `"$still`" `"$album`" `"$notes`" `"$still`""
    $helper = Start-Process -FilePath $HelperExe -ArgumentList $helperArgLine -PassThru -RedirectStandardOutput $helperOut -RedirectStandardError $helperErr
    Write-Output "helper.pid=$($helper.Id)"

    # Screenshot during the hover phase (helper keeps the drag alive for HoverMs).
    Start-Sleep -Milliseconds 900
    Save-Screen (Join-Path $Out "02-hover-$Mode.png")
    Save-Crop (Join-Path $Out "02-hover-target-$Mode.png") $cropX $cropY $cropW $cropH

    if (-not $helper.WaitForExit(20000)) {
        throw "drop_source timed out"
    }
    $helper.WaitForExit()
    $helperCode = $helper.ExitCode
    Start-Sleep -Milliseconds 350
    Save-Screen (Join-Path $Out "03-after-drop-$Mode.png")
    Save-Crop (Join-Path $Out "03-after-drop-target-$Mode.png") $cropX $cropY $cropW $cropH

    if ($null -ne $helperCode) { Write-Output "helper.exit=$helperCode" } else { Write-Output "helper.finished=true" }
    Write-Output "== helper stdout =="
    if (Test-Path $helperOut) { Get-Content $helperOut | Out-Host }
    if (Test-Path $helperErr) { Get-Content $helperErr | Out-Host }
    Write-Output "== app log =="
    if (Test-Path $log) { Get-Content $log | Out-Host }
}
finally {
    if ($helper -and -not $helper.HasExited) { Stop-Process -Id $helper.Id -Force -ErrorAction SilentlyContinue }
    if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue }
    Remove-Item Env:\FS_ACTIVATION_MODE -ErrorAction SilentlyContinue
}
