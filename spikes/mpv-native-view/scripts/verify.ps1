#requires -Version 5.1
<#
Phase 0 Spike 2 automated verification (Windows PowerShell 5.1 + System.Drawing).

Drives spikes/mpv-native-view via its --cmd-file / --report protocol and checks:
  * selecting media never creates mpv; clicking/play lazily creates mpv + loadfile
  * libmpv option baseline readback (wid, gpu-next/d3d11, hwdec, no OSC/input, cache)
  * play / pause / stop / exact seek / speed 0.5-2x / volume / mute via mpv properties
  * file-handle release after stop / switch / destroy (exclusive open + rename)
  * two coexisting players; destroying player 1 leaves player 0 playing
  * desktop screenshots of the embedded video frames + pixel statistics
  * Rune in-window dropdown overlay and native popup menu over the video area
  * window move/resize tracking (app HWND follows Rune NativeView container)
  * final destroy-while-playing + quit (mpv_terminate_destroy, handle release)

Artifacts (screenshots, report, logs, media, summary) go to
C:\Users\chenf\AppData\Local\Temp\opencode\mpv-native-view\ by default.
Nothing is written into the repository except this script itself.
#>
param(
    [string]$Dll = "",
    [string]$OutDir = "C:\Users\chenf\AppData\Local\Temp\opencode\mpv-native-view",
    [switch]$SkipBuildCheck
)

$ErrorActionPreference = "Stop"

# --- DPI awareness first, so screen coordinates match physical pixels (Rune is per-monitor aware).
Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class SpikeWin32 {
    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left; public int Top; public int Right; public int Bottom; }
    [DllImport("user32.dll")] public static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] public static extern bool SetProcessDPIAware();
    [DllImport("user32.dll")] public static extern bool MoveWindow(IntPtr hWnd, int X, int Y, int nWidth, int nHeight, bool bRepaint);
    [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr hWnd, IntPtr hWndInsertAfter, int X, int Y, int cx, int cy, uint uFlags);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern void keybd_event(byte bVk, byte bScan, uint dwFlags, UIntPtr dwExtraInfo);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int X, int Y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint dwFlags, uint dx, uint dy, uint dwData, UIntPtr dwExtraInfo);
}
"@
if (-not [SpikeWin32]::SetProcessDpiAwarenessContext([IntPtr](-4))) {
    [void][SpikeWin32]::SetProcessDPIAware()
}
Add-Type -AssemblyName System.Windows.Forms
Add-Type -AssemblyName System.Drawing

$script:RepoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
$script:SpikeDir = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$script:Exe = Join-Path $script:SpikeDir "target\debug\mpv-native-view.exe"

if (-not (Test-Path $script:Exe)) {
    throw "Missing $($script:Exe). Run 'cargo build' in spikes/mpv-native-view first."
}
if (-not $Dll) {
    # Preferred order: (1) locally built target/libmpv, (2) prebuilt DLL fetched to temp for this spike.
    $candidate1 = Join-Path $script:RepoRoot "target\libmpv\libmpv-2.dll"
    $candidate2 = "C:\Users\chenf\AppData\Local\Temp\opencode\libmpv\libmpv-2.dll"
    if (Test-Path $candidate1) { $Dll = $candidate1 }
    elseif (Test-Path $candidate2) { $Dll = $candidate2 }
    else { throw "No libmpv-2.dll found (target/libmpv or temp prebuilt); pass -Dll <path>." }
}
if (-not (Test-Path $Dll)) { throw "DLL not found: $Dll" }

$MediaDir = Join-Path $OutDir "media"
$ShotsDir = Join-Path $OutDir "shots"
$RunStamp = Get-Date -Format "yyyyMMdd-HHmmss"
$RunDir = Join-Path $OutDir ("run-" + $RunStamp)
$LogDir = Join-Path $RunDir "logs"
$Report = Join-Path $RunDir "report.jsonl"
$CmdFile = Join-Path $RunDir "commands.txt"
$SummaryFile = Join-Path $RunDir "summary.txt"
foreach ($d in @($MediaDir, $ShotsDir, $RunDir, $LogDir)) {
    New-Item -ItemType Directory -Force -Path $d | Out-Null
}
Get-ChildItem $ShotsDir -Filter "*.png" -ErrorAction SilentlyContinue | Remove-Item -Force -ErrorAction SilentlyContinue

$script:Report = $Report
$script:CmdFile = $CmdFile
$script:Utf8NoBom = New-Object System.Text.UTF8Encoding($false)
$script:Summary = New-Object System.Collections.Generic.List[string]
$script:FailureCount = 0
$script:TopHwnd = [IntPtr]::Zero
$script:LastWindowRect = $null

# Other agents share this desktop; keep the spike window topmost while capturing pixels.
function Ensure-Top {
    if ($script:TopHwnd -ne [IntPtr]::Zero -and [SpikeWin32]::IsWindow($script:TopHwnd)) {
        [void][SpikeWin32]::SetWindowPos($script:TopHwnd, [IntPtr](-1), 0, 0, 0, 0, 0x0013) # TOPMOST|NOMOVE|NOSIZE|NOACTIVATE
        [void][SpikeWin32]::SetForegroundWindow($script:TopHwnd)
        Start-Sleep -Milliseconds 80
    }
}

function Say([string]$msg) {
    Write-Output $msg
    $script:Summary.Add($msg)
}
function Check([bool]$cond, [string]$msg) {
    if ($cond) {
        Say "PASS  $msg"
    } else {
        $script:FailureCount++
        Say "FAIL  $msg"
        throw "CHECK FAILED: $msg"
    }
}
function Info([string]$msg) { Say "INFO  $msg" }

function Read-Shared([string]$path) {
    if (-not (Test-Path $path)) { return "" }
    try {
        $fs = [System.IO.File]::Open($path, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::ReadWrite)
        $sr = New-Object System.IO.StreamReader($fs, [System.Text.Encoding]::UTF8)
        $text = $sr.ReadToEnd()
        $sr.Dispose()
        $fs.Dispose()
        return $text
    } catch {
        return ""
    }
}
function Get-ReportObjects {
    $text = Read-Shared $script:Report
    $out = @()
    if (-not $text) { return $out }
    foreach ($line in ($text -split "`r?`n")) {
        if ($line.StartsWith("{")) {
            try { $out += ($line | ConvertFrom-Json) } catch { }
        }
    }
    return $out
}
function Get-ResultObjects {
    return @(Get-ReportObjects | Where-Object { $_.type -eq "result" })
}
function Get-Events {
    return @(Get-ReportObjects | Where-Object { $_.type -eq "event" })
}
function Invoke-AppCmd {
    param([string]$Line, [double]$TimeoutSec = 15)
    $before = @(Get-ResultObjects).Count
    [System.IO.File]::AppendAllText($script:CmdFile, $Line + "`n", $script:Utf8NoBom)
    $deadline = (Get-Date).AddSeconds($TimeoutSec)
    while ((Get-Date) -lt $deadline) {
        $res = @(Get-ResultObjects)
        if ($res.Count -gt $before) {
            for ($i = $before; $i -lt $res.Count; $i++) {
                if ($res[$i].line -eq $Line) { return $res[$i] }
            }
        }
        Start-Sleep -Milliseconds 50
    }
    throw "Timeout waiting for app result: $Line"
}
function Wait-Player {
    param([int]$Index, [scriptblock]$Predicate, [double]$TimeoutSec = 15, [string]$What = "condition")
    $deadline = (Get-Date).AddSeconds($TimeoutSec)
    $last = $null
    while ((Get-Date) -lt $deadline) {
        $r = Invoke-AppCmd "status $Index"
        $last = $r.players[0]
        if (& $Predicate $last) { return $last }
        Start-Sleep -Milliseconds 120
    }
    throw "Timeout waiting for player $Index ($What). Last: $($last | ConvertTo-Json -Compress -Depth 4)"
}
function Get-PlayerLog([int]$Index) {
    return Read-Shared (Join-Path $LogDir "player$Index.log")
}
function Test-ExclusiveOpen([string]$Path) {
    try {
        $fs = [System.IO.File]::Open($Path, [System.IO.FileMode]::Open, [System.IO.FileAccess]::Read, [System.IO.FileShare]::None)
        $fs.Dispose()
        return $true
    } catch {
        return $false
    }
}
function Test-RenameRoundTrip([string]$Path) {
    $tmp = "$Path.rename-test"
    try {
        [System.IO.File]::Move($Path, $tmp)
        [System.IO.File]::Move($tmp, $Path)
        return $true
    } catch {
        if (Test-Path $tmp) { try { [System.IO.File]::Move($tmp, $Path) } catch { } }
        return $false
    }
}
function Save-ShotRect([string]$Name, $wr) {
    $x = [int]$wr.left; $y = [int]$wr.top; $w = [int]$wr.width; $h = [int]$wr.height
    $path = Join-Path $ShotsDir $Name
    $bmp = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($x, $y, 0, 0, $bmp.Size)
    $bmp.Save($path, [System.Drawing.Imaging.ImageFormat]::Png)
    $g.Dispose(); $bmp.Dispose()
    Info "SHOT $path (window x=$x y=$y w=$w h=$h)"
    return $path
}
function Save-WindowShot([string]$Name) {
    Ensure-Top
    $r = Invoke-AppCmd "rects"
    $script:LastWindowRect = $r.window.rect
    return Save-ShotRect $Name $r.window.rect
}
# Capture without touching z-order/foreground (used while a native Win32 menu is open).
function Save-WindowShotRaw([string]$Name) {
    $wr = $script:LastWindowRect
    if (-not $wr) {
        throw "No cached window rect for raw screenshot"
    }
    return Save-ShotRect $Name $wr
}
function Get-RegionStats([int]$x, [int]$y, [int]$w, [int]$h) {
    Ensure-Top
    $bmp = New-Object System.Drawing.Bitmap $w, $h
    $g = [System.Drawing.Graphics]::FromImage($bmp)
    $g.CopyFromScreen($x, $y, 0, 0, $bmp.Size)
    $g.Dispose()
    # Central 60% avoids letterbox bars and the 1px Rune border.
    $cx0 = [int]($w * 0.2); $cy0 = [int]($h * 0.2)
    $cw = [int]($w * 0.6); $ch = [int]($h * 0.6)
    $step = [Math]::Max(1, [Math]::Floor([Math]::Min($cw, $ch) / 80))
    $n = 0; $sumL = 0.0; $sumL2 = 0.0; $colorful = 0; $bright = 0
    for ($yy = $cy0; $yy -lt ($cy0 + $ch); $yy += $step) {
        for ($xx = $cx0; $xx -lt ($cx0 + $cw); $xx += $step) {
            $c = $bmp.GetPixel($xx, $yy)
            $max = [Math]::Max($c.R, [Math]::Max($c.G, $c.B))
            $min = [Math]::Min($c.R, [Math]::Min($c.G, $c.B))
            $l = 0.299 * $c.R + 0.587 * $c.G + 0.114 * $c.B
            $n++
            $sumL += $l
            $sumL2 += $l * $l
            if (($max - $min) -gt 25) { $colorful++ }
            if ($max -gt 50) { $bright++ }
        }
    }
    $bmp.Dispose()
    if ($n -eq 0) { return [pscustomobject]@{ Samples = 0; MeanLuma = 0; StdLuma = 0; ColorfulFrac = 0; BrightFrac = 0 } }
    $mean = $sumL / $n
    $var = [Math]::Max(0.0, $sumL2 / $n - $mean * $mean)
    return [pscustomobject]@{
        Samples      = $n
        MeanLuma     = [Math]::Round($mean, 1)
        StdLuma      = [Math]::Round([Math]::Sqrt($var), 1)
        ColorfulFrac = [Math]::Round($colorful / $n, 3)
        BrightFrac   = [Math]::Round($bright / $n, 3)
    }
}
function Get-PanelRect([int]$Index) {
    $st = Invoke-AppCmd "status $Index"
    return $st.players[0].hwnd_rect
}
function Send-Key([byte]$vk, [int]$holdMs = 60) {
    [SpikeWin32]::keybd_event($vk, 0, 0, [UIntPtr]::Zero)
    Start-Sleep -Milliseconds $holdMs
    [SpikeWin32]::keybd_event($vk, 0, 2, [UIntPtr]::Zero)
}

# --- Generate 10 s test media (with audio) if missing ------------------------------------------
$mp4 = Join-Path $MediaDir "clip.mp4"
$mkv = Join-Path $MediaDir "clip2.mkv"
$webm = Join-Path $MediaDir "clip3.webm"
$ffmpeg = (Get-Command ffmpeg -ErrorAction SilentlyContinue).Source
if (-not (Test-Path $mp4) -or -not (Test-Path $mkv) -or -not (Test-Path $webm)) {
    if (-not $ffmpeg) { throw "ffmpeg not found in PATH and test media missing in $MediaDir" }
    if (-not (Test-Path $mp4)) {
        & $ffmpeg -y -hide_banner -loglevel error -f lavfi -i "testsrc2=size=640x360:rate=30:duration=10" -f lavfi -i "sine=frequency=440:sample_rate=48000:duration=10" -c:v libx264 -preset veryfast -crf 23 -pix_fmt yuv420p -c:a aac -b:a 128k -shortest -movflags +faststart $mp4
        if ($LASTEXITCODE -ne 0) { throw "ffmpeg mp4 generation failed" }
    }
    if (-not (Test-Path $mkv)) {
        & $ffmpeg -y -hide_banner -loglevel error -f lavfi -i "testsrc=size=480x270:rate=30:duration=10" -f lavfi -i "sine=frequency=660:sample_rate=48000:duration=10" -c:v libx264 -preset veryfast -crf 23 -pix_fmt yuv420p -c:a aac -b:a 128k -shortest $mkv
        if ($LASTEXITCODE -ne 0) { throw "ffmpeg mkv generation failed" }
    }
    if (-not (Test-Path $webm)) {
        & $ffmpeg -y -hide_banner -loglevel error -f lavfi -i "testsrc2=size=480x270:rate=30:duration=10" -f lavfi -i "sine=frequency=880:sample_rate=48000:duration=10" -c:v libvpx-vp9 -deadline realtime -cpu-used 5 -b:v 700k -pix_fmt yuv420p -c:a libopus -b:a 96k -shortest $webm
        if ($LASTEXITCODE -ne 0) { throw "ffmpeg webm generation failed" }
    }
}

Say "FrameShelf Spike 2 verification  $(Get-Date -Format s)"
Say "DLL:    $Dll"
Say "EXE:    $($script:Exe)"
Say "RUN:    $RunDir"
Say "MEDIA:  $mp4 ($((Get-Item $mp4).Length) bytes), $mkv ($((Get-Item $mkv).Length) bytes), $webm ($((Get-Item $webm).Length) bytes)"
Info ("Screen: " + [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Width + "x" + [System.Windows.Forms.Screen]::PrimaryScreen.Bounds.Height + " physical px")

$proc = $null
$top = [IntPtr]::Zero
try {
    New-Item -ItemType File -Force -Path $CmdFile | Out-Null

    # Note: use --media (Rune's debug tooling reserves --video for headless frame dumping).
    $argLine = "--dll `"$Dll`" --media `"$mp4`" --media `"$mkv`" --media `"$webm`" --cmd-file `"$CmdFile`" --report `"$Report`" --log-dir `"$LogDir`""
    $proc = Start-Process -FilePath $script:Exe -ArgumentList $argLine -PassThru
    Say "APP PID $($proc.Id)"

    # Wait for startup + both NativeView containers/app HWNDs.
    $deadline = (Get-Date).AddSeconds(20)
    $started = $false
    while ((Get-Date) -lt $deadline) {
        if ($proc.HasExited) {
            throw "App exited early (code $($proc.ExitCode)). Report:`n$(Read-Shared $Report)"
        }
        $events = Get-Events
        if ($events | Where-Object { $_.event -eq "startup_failed" }) {
            throw "App startup_failed: $(Read-Shared $Report)"
        }
        $hwndEvents = @($events | Where-Object { $_.event -eq "app_hwnd_created" })
        if (($events | Where-Object { $_.event -eq "startup" }) -and $hwndEvents.Count -ge 2) {
            $started = $true
            break
        }
        Start-Sleep -Milliseconds 150
    }
    Check $started "app started; both Rune NativeView slots attached and app child HWNDs created"

    $rects0 = Invoke-AppCmd "rects"
    $topHex = $rects0.window.hwnd
    Check ($topHex -match '^0x[0-9a-fA-F]+$') "top-level Rune window HWND reported: $topHex"
    $top = [IntPtr]([Convert]::ToInt64($topHex.Substring(2), 16))
    Check ([SpikeWin32]::IsWindow($top)) "top-level HWND is a live Win32 window"

    # 1280x840 logical points at 150% DPI = 1920x1260 physical; fits 2560x1600 screen.
    $script:TopHwnd = $top
    [void][SpikeWin32]::MoveWindow($top, 60, 40, 1920, 1260, $true)
    [void][SpikeWin32]::ShowWindow($top, 5)
    Ensure-Top
    Start-Sleep -Milliseconds 900

    # --- 1. initial status: mpv must NOT exist before play; select must not create it -------
    $st = Invoke-AppCmd "status"
    Check ((-not $st.players[0].mpv_created) -and (-not $st.players[1].mpv_created)) "startup: neither player has created mpv"
    Check ($st.players[0].hwnd_parent_matches_container -and $st.players[1].hwnd_parent_matches_container) "both app HWNDs are children of their Rune NativeView container HWNDs"
    Info ("startup player0: hwnd=$($st.players[0].hwnd) container=$($st.players[0].container_hwnd) rect=$($st.players[0].hwnd_rect | ConvertTo-Json -Compress)")
    Info ("startup player1: hwnd=$($st.players[1].hwnd) container=$($st.players[1].container_hwnd) rect=$($st.players[1].hwnd_rect | ConvertTo-Json -Compress)")
    Info ("window: $($st.window.hwnd) dpi=$($st.window.dpi) rune_scale=$($st.window.rune_scale) rect=$($st.window.rect | ConvertTo-Json -Compress)")

    $r = Invoke-AppCmd "select 0 1"
    Check ($r.ok -and (-not $r.mpv_created)) "select 0 1: response mpv_created=false"
    $st = Invoke-AppCmd "status 0"
    Check ((-not $st.players[0].mpv_created) -and ($st.players[0].selected -eq 1) -and ($st.players[0].selected_path -like "*clip2.mkv")) "selecting clip2.mkv updates state without creating mpv"
    [void](Invoke-AppCmd "select 0 0")

    # --- 2. play lazily creates mpv, loads file, option baseline ---------------------------
    $r = Invoke-AppCmd "play 0"
    Check $r.ok "play 0 (clip.mp4) accepted"
    $p0 = Wait-Player 0 { param($p) $p.mpv_created -and $p.loaded_path -like "*clip.mp4" -and $p.vo_configured -eq $true -and ($p.time_pos -ne $null) -and ($p.time_pos -gt 0.3) } 20 "clip.mp4 playing with time-pos > 0.3"
    Say "PASS  player 0 lazily created mpv + loadfile clip.mp4; time_pos=$($p0.time_pos)s; video_format=$($p0.video_format); hwdec_current=$($p0.hwdec_current); af=$($p0.af)"

    $evCreated = @(Get-Events | Where-Object { $_.event -eq "mpv_created" -and $_.player -eq 0 }) | Select-Object -Last 1
    Info ("mpv_created event: " + ($evCreated | ConvertTo-Json -Compress -Depth 5))
    $optRes = Invoke-AppCmd "dump-options 0"
    $opt = $optRes.options
    Say ("OPTIONS " + ($opt | ConvertTo-Json -Compress))
    Check ("$($opt.vo)" -like "*gpu-next*") "option vo=gpu-next"
    Check ("$($opt.'gpu-api')" -eq "d3d11") "option gpu-api=d3d11"
    Check ("$($opt.hwdec)" -eq "auto-safe") "option hwdec=auto-safe"
    Check ("$($opt.osc)" -eq "no") "option osc=no"
    Check ("$($opt.'osd-level')" -eq "0") "option osd-level=0"
    Check ("$($opt.'input-default-bindings')" -eq "no") "option input-default-bindings=no"
    Check ("$($opt.'input-vo-keyboard')" -eq "no") "option input-vo-keyboard=no"
    Check ("$($opt.'input-cursor')" -eq "no") "option input-cursor=no"
    Check ("$($opt.'audio-pitch-correction')" -eq "yes") "option audio-pitch-correction=yes"
    Check ([Math]::Abs([double]$opt.'volume-max' - 100.0) -lt 0.01) "option volume-max=100 (readback $($opt.'volume-max'))"
    Check ("$($opt.cache)" -eq "yes") "option cache=yes"
    Check ("$($opt.'cache-secs')" -like "3*") "option cache-secs=3"
    Check ("$($opt.'demuxer-readahead-secs')" -like "3*") "option demuxer-readahead-secs=3 (readback: $($opt.'demuxer-readahead-secs'))"
    Info "option demuxer-max-bytes readback: $($opt.'demuxer-max-bytes') (set to 64MiB)"
    Info "option wid readback: $($opt.wid) (report status hwnd: $($p0.hwnd))"
    $hwndDec = [Convert]::ToInt64($p0.hwnd.Substring(2), 16)
    Check ("$($opt.wid)" -eq "$hwndDec") "mpv wid option equals the app-owned child HWND ($($p0.hwnd))"
    $log0 = Get-PlayerLog 0
    Check ($log0 -match 'option vo=gpu-next' -and $log0 -match 'option gpu-api=d3d11' -and $log0 -match 'option wid=') "player0.log contains applied vo/gpu-api/wid option lines"
    Check ($log0 -match 'option demuxer-max-bytes=64MiB' -and $log0 -match 'option demuxer-readahead-secs=3' -and $log0 -match 'option cache-secs=3' -and $log0 -match 'option cache=yes') "player0.log contains slow-disk cache baseline option lines"
    Check ($p0.loaded_path -like "*clip.mp4" -and $p0.pause -eq $false) "player0 initial pause=false and loaded path is clip.mp4"

    # --- 3. screenshot + pixel stats confirm the video frame is rendered in the child HWND --
    $shot1 = Save-WindowShot "01-playing-clip.mp4.png"
    $vr = $p0.hwnd_rect
    $stats = Get-RegionStats ([int]$vr.left) ([int]$vr.top) ([int]$vr.width) ([int]$vr.height)
    Info ("player0 video region stats: " + ($stats | ConvertTo-Json -Compress))
    Check (($stats.BrightFrac -gt 0.2) -and ($stats.StdLuma -gt 8.0)) "desktop screenshot inside player0 video HWND shows a rendered, non-uniform video frame (bright=$($stats.BrightFrac), std=$($stats.StdLuma))"
    $wr = $st.window.rect
    Check (($vr.left -ge $wr.left) -and ($vr.top -ge $wr.top) -and (($vr.left + $vr.width) -le $wr.right) -and (($vr.top + $vr.height) -le $wr.bottom)) "player0 video HWND rect lies inside the Rune window"

    # --- 4. pause toggles property without releasing/creating anything ----------------------
    [void](Invoke-AppCmd "pause 0 1")
    $pa = Wait-Player 0 { param($p) $p.pause -eq $true } 5 "pause=true"
    $t1 = [double]$pa.time_pos
    Start-Sleep -Milliseconds 900
    $pb = Invoke-AppCmd "status 0"
    $t2 = [double]$pb.players[0].time_pos
    Check (($pb.players[0].pause -eq $true) -and ([Math]::Abs($t2 - $t1) -lt 0.08)) "pause keeps time-pos frozen ($t1 -> $t2 over 0.9s)"
    Check ($pb.players[0].mpv_created -and ($pb.players[0].loaded_path -like "*clip.mp4")) "pause keeps mpv alive and file loaded"
    $exclPaused = Test-ExclusiveOpen $mp4
    Info "exclusive open while paused/playing: $exclPaused (expected false while mpv holds the file)"
    Check (-not $exclPaused) "paused player still holds the media file (no release on pause)"
    [void](Invoke-AppCmd "pause 0 0")
    $pc = Wait-Player 0 { param($p) ($p.pause -eq $false) -and ($p.time_pos -gt ($t2 + 0.25)) } 6 "resume advances time-pos"
    Say "PASS  resume advances time-pos to $($pc.time_pos)s"

    # --- 5. exact seek (paused so time-pos is stable for readback) ---------------------------
    [void](Invoke-AppCmd "pause 0 1")
    [void](Wait-Player 0 { param($p) $p.pause -eq $true } 5 "paused for seek")
    [void](Invoke-AppCmd "seek 0 6.5")
    Start-Sleep -Milliseconds 500
    $sk = Invoke-AppCmd "status 0"
    $tp = [double]$sk.players[0].time_pos
    Check ([Math]::Abs($tp - 6.5) -lt 0.25) "seek 0 6.5 absolute+exact landed at time-pos=$tp (paused)"
    # Rewind to 1.0s while still paused so the speed test has headroom before EOF.
    [void](Invoke-AppCmd "seek 0 1.0")
    Start-Sleep -Milliseconds 350
    $rw = Invoke-AppCmd "status 0"
    Info "rewound to time_pos=$($rw.players[0].time_pos) before speed test"
    [void](Invoke-AppCmd "pause 0 0")
    [void](Wait-Player 0 { param($p) $p.pause -eq $false } 5 "unpaused after seek")

    # --- 6. speed 0.5x..2x + audio-pitch-correction=yes -------------------------------------
    [void](Invoke-AppCmd "speed 0 1.5")
    $sp = Wait-Player 0 { param($p) $p.speed -ne $null -and [Math]::Abs([double]$p.speed - 1.5) -lt 0.01 } 5 "speed=1.5"
    Start-Sleep -Milliseconds 700
    $sp = Invoke-AppCmd "status 0"
    Info ("speed 1.5 status: speed=$($sp.players[0].speed) af=$($sp.players[0].af) audio_pitch_correction=$($sp.players[0].audio_pitch_correction)")
    $ts0 = [double]$sp.players[0].time_pos
    Start-Sleep -Milliseconds 1200
    $sp2 = Invoke-AppCmd "status 0"
    $ts1 = [double]$sp2.players[0].time_pos
    Info ("speed 1.5: 1.2s wall advanced time-pos by $([Math]::Round($ts1 - $ts0, 3))s")
    Check ([Math]::Abs([double]$sp2.players[0].speed - 1.5) -lt 0.01) "speed property readback 1.5"
    $log0 = Get-PlayerLog 0
    $hasScaletempo = ($log0 -match 'scaletempo2')
    Say "PASS  player0.log mentions scaletempo2: $hasScaletempo"
    Check $hasScaletempo "mpv log shows scaletempo2 filter activity (pitch correction; listening not verified)"
    foreach ($spd in @(0.5, 1.0, 2.0)) {
        [void](Invoke-AppCmd "speed 0 $spd")
        Start-Sleep -Milliseconds 150
        $sx = Invoke-AppCmd "status 0"
        Check ([Math]::Abs([double]$sx.players[0].speed - $spd) -lt 0.01) "speed property readback $spd"
    }
    $log0 = Get-PlayerLog 0
    $scaleLines = @($log0 -split "`r?`n" | Where-Object { $_ -match 'scaletempo' } | Select-Object -First 5)
    foreach ($l in $scaleLines) { Info "LOG  $l" }

    # Reload clip.mp4 from the start so later checks are not affected by reaching EOF (10 s clip).
    [void](Invoke-AppCmd "play 0 0")
    $reload = Wait-Player 0 { param($p) ($p.loaded_path -like "*clip.mp4") -and ($p.time_pos -ne $null) -and ($p.time_pos -gt 0.2) -and ($p.eof -ne $true) } 10 "clip.mp4 reloaded before volume/stop tests"
    Say "PASS  reloaded clip.mp4 from the start (time_pos=$($reload.time_pos), eof=$($reload.eof))"

    # --- 7. volume + mute --------------------------------------------------------------------
    [void](Invoke-AppCmd "volume 0 55")
    $vv = Invoke-AppCmd "status 0"
    Check ([Math]::Abs([double]$vv.players[0].volume - 55.0) -lt 0.01) "volume property readback 55 (got $($vv.players[0].volume))"
    [void](Invoke-AppCmd "mute 0 1")
    $mm = Invoke-AppCmd "status 0"
    Check ($mm.players[0].mute -eq $true) "mute property readback true"
    [void](Invoke-AppCmd "mute 0 0")
    $mm2 = Invoke-AppCmd "status 0"
    Check ($mm2.players[0].mute -eq $false) "mute property readback false"
    [void](Invoke-AppCmd "volume 0 80")
    $vv2 = Invoke-AppCmd "status 0"
    Check ([Math]::Abs([double]$vv2.players[0].volume - 80.0) -lt 0.01) "volume property readback 80"

    # --- 8. stop unloads file and releases the file handle ----------------------------------
    $exclPlaying = Test-ExclusiveOpen $mp4
    Info "exclusive open while playing clip.mp4: $exclPlaying"
    Check (-not $exclPlaying) "playing player holds clip.mp4 open (exclusive open fails)"
    [void](Invoke-AppCmd "stop 0")
    $stopped = Wait-Player 0 { param($p) ($p.idle -eq $true) -and (-not $p.loaded_path) } 8 "stopped (idle-active=true, path unloaded)"
    Check ($stopped.mpv_created -eq $true) "stop keeps mpv handle/window alive (idle), only unloads file"
    Start-Sleep -Milliseconds 400
    $exclAfterStop = Test-ExclusiveOpen $mp4
    $renameAfterStop = Test-RenameRoundTrip $mp4
    Check ($exclAfterStop -and $renameAfterStop) "after stop: exclusive open=$exclAfterStop, rename round-trip=$renameAfterStop on clip.mp4"

    # --- 9. switching files (loadfile replace) releases the previous file -------------------
    [void](Invoke-AppCmd "play 0 1")
    $sw1 = Wait-Player 0 { param($p) $p.loaded_path -like "*clip2.mkv" -and $p.vo_configured -eq $true -and ($p.time_pos -ne $null) -and ($p.time_pos -gt 0.3) } 15 "clip2.mkv playing"
    $exclMkvPlaying = Test-ExclusiveOpen $mkv
    Info "exclusive open while playing clip2.mkv: $exclMkvPlaying"
    Check (-not $exclMkvPlaying) "playing player holds clip2.mkv open"
    [void](Invoke-AppCmd "play 0 0")
    $sw2 = Wait-Player 0 { param($p) $p.loaded_path -like "*clip.mp4" -and $p.vo_configured -eq $true -and ($p.time_pos -ne $null) -and ($p.time_pos -gt 0.2) } 15 "switched back to clip.mp4"
    Start-Sleep -Milliseconds 500
    $exclMkvAfter = Test-ExclusiveOpen $mkv
    $renameMkvAfter = Test-RenameRoundTrip $mkv
    Check ($exclMkvAfter -and $renameMkvAfter) "after switch clip2.mkv -> clip.mp4: previous clip2.mkv released (exclusive open=$exclMkvAfter, rename=$renameMkvAfter)"
    Check (-not (Test-ExclusiveOpen $mp4)) "new clip.mp4 is held open by the player"

    # --- 10. two coexisting players; destroying one does not affect the other ---------------
    [void](Invoke-AppCmd "play 1 2")
    $p1 = Wait-Player 1 { param($p) $p.mpv_created -and $p.loaded_path -like "*clip3.webm" -and $p.vo_configured -eq $true -and ($p.time_pos -ne $null) -and ($p.time_pos -gt 0.3) } 20 "clip3.webm playing on player 1"
    [void](Wait-Player 0 { param($p) $p.mpv_created -and $p.loaded_path -like "*clip.mp4" -and $p.time_pos -gt 0.2 } 8 "player0 still playing")
    $both = Invoke-AppCmd "status"
    Check ($both.players[0].mpv_created -and $both.players[1].mpv_created) "two mpv instances coexist (player0 + player1)"
    Check ($both.players[0].hwnd -ne $both.players[1].hwnd -and $both.players[0].container_hwnd -ne $both.players[1].container_hwnd) "players have distinct app HWNDs and NativeView container HWNDs"
    $shot2 = Save-WindowShot "02-two-players.png"
    $s0 = Get-RegionStats ([int]$both.players[0].hwnd_rect.left) ([int]$both.players[0].hwnd_rect.top) ([int]$both.players[0].hwnd_rect.width) ([int]$both.players[0].hwnd_rect.height)
    $s1 = Get-RegionStats ([int]$both.players[1].hwnd_rect.left) ([int]$both.players[1].hwnd_rect.top) ([int]$both.players[1].hwnd_rect.width) ([int]$both.players[1].hwnd_rect.height)
    Info ("player0 region: " + ($s0 | ConvertTo-Json -Compress))
    Info ("player1 region: " + ($s1 | ConvertTo-Json -Compress))
    Check (($s0.BrightFrac -gt 0.2) -and ($s1.BrightFrac -gt 0.2)) "both video regions show rendered frames simultaneously"

    [void](Invoke-AppCmd "speed 0 1.5")
    [void](Invoke-AppCmd "seek 0 2.0")
    Start-Sleep -Milliseconds 700
    $dual = Invoke-AppCmd "status"
    Check (([Math]::Abs([double]$dual.players[0].speed - 1.5) -lt 0.01) -and ([Math]::Abs([double]$dual.players[1].speed - 1.0) -lt 0.01)) "player0 speed=1.5 while player1 stays speed=1.0 (independent instances)"
    Info ("before destroy: p0.time_pos=$($dual.players[0].time_pos) p1.time_pos=$($dual.players[1].time_pos)")

    $oldHwnd1 = [IntPtr]([Convert]::ToInt64($dual.players[1].hwnd.Substring(2), 16))
    $oldContainer1 = $dual.players[1].container_hwnd
    $d = Invoke-AppCmd "destroy 1"
    Check ($d.ok -and $d.had_mpv -and $d.had_hwnd -and $d.destroyed) "destroy 1 called mpv_terminate_destroy + destroyed app HWND (had_mpv=$($d.had_mpv), had_hwnd=$($d.had_hwnd))"
    Start-Sleep -Milliseconds 500
    $afterDestroy = Invoke-AppCmd "status"
    Check ((-not $afterDestroy.players[1].mpv_created) -and $afterDestroy.players[1].destroyed -and (-not $afterDestroy.players[1].hwnd)) "player1 reported destroyed, mpv and app HWND gone"
    Check (-not [SpikeWin32]::IsWindow($oldHwnd1)) "old player1 app HWND is no longer a window"
    Check ($afterDestroy.players[0].mpv_created -and ($afterDestroy.players[0].loaded_path -like "*clip.mp4") -and ($afterDestroy.players[0].time_pos -gt 0.2)) "destroying player1 did not affect player0 (still loaded + playing)"
    $tp0a = [double]$afterDestroy.players[0].time_pos
    Start-Sleep -Milliseconds 600
    $afterDestroy2 = Invoke-AppCmd "status 0"
    Check ([double]$afterDestroy2.players[0].time_pos -gt ($tp0a + 0.15)) "player0 time-pos keeps advancing after player1 was destroyed ($tp0a -> $($afterDestroy2.players[0].time_pos))"
    Check ((Get-PlayerLog 1) -match '=== mpv_terminate_destroy returned ===') "player1.log records mpv_terminate_destroy returning"
    Start-Sleep -Milliseconds 300
    $exclWebm = Test-ExclusiveOpen $webm
    $renameWebm = Test-RenameRoundTrip $webm
    Check ($exclWebm -and $renameWebm) "destroying player1 released clip3.webm (exclusive open=$exclWebm, rename=$renameWebm)"
    # Reload player0 from start so the screenshot shows an active frame (the 10 s clip is
    # close to EOF after the independence checks above).
    [void](Invoke-AppCmd "play 0 0")
    $p0re = Wait-Player 0 { param($p) ($p.loaded_path -like "*clip.mp4") -and ($p.time_pos -ne $null) -and ($p.time_pos -gt 0.3) -and ($p.eof -ne $true) } 10 "clip.mp4 reloaded for post-destroy screenshot"
    $shot3 = Save-WindowShot "03-after-destroy-player1.png"
    $p0r = $p0re.hwnd_rect
    $s0b = Get-RegionStats ([int]$p0r.left) ([int]$p0r.top) ([int]$p0r.width) ([int]$p0r.height)
    Check ($s0b.BrightFrac -gt 0.2) "player0 video still rendered after player1 destroyed (bright=$($s0b.BrightFrac))"

    # --- 11. overlays vs video: Rune in-window dropdown + native popup menu ----------------
    # Reload clip.mp4 from the start so the video is actively rendering under the overlays.
    [void](Invoke-AppCmd "play 0 0")
    $ov0 = Wait-Player 0 { param($p) ($p.loaded_path -like "*clip.mp4") -and ($p.time_pos -ne $null) -and ($p.time_pos -gt 0.3) -and ($p.eof -ne $true) } 10 "clip.mp4 reloaded before overlay test"
    [void](Invoke-AppCmd "speed 0 1.0")
    [void](Invoke-AppCmd "menu 0 open")
    Start-Sleep -Milliseconds 600
    $shot4 = Save-WindowShot "04-rune-dropdown-over-video.png"
    [void](Invoke-AppCmd "menu 0 close")
    Start-Sleep -Milliseconds 250
    [void](Invoke-AppCmd "native-menu 0")
    Start-Sleep -Milliseconds 1100
    # Capture without SetWindowPos/SetForegroundWindow: touching the owner window's z-order
    # while a Win32 popup menu is open can dismiss or hide it.
    $shot5 = Save-WindowShotRaw "05-native-popup-menu-over-video.png"
    Send-Key 0x28 80   # Down
    Send-Key 0x0D 80   # Enter
    $menuEvents = @()
    $menuDeadline = (Get-Date).AddSeconds(2.5)
    while ((Get-Date) -lt $menuDeadline) {
        $menuEvents = @(Get-Events | Where-Object { $_.event -eq "native_menu_pick" })
        if ($menuEvents.Count -ge 1) { break }
        Start-Sleep -Milliseconds 100
    }
    if ($menuEvents.Count -eq 0) {
        # Keyboard selection can miss if another window grabbed the foreground; dismiss with Esc.
        Send-Key 0x1B 80
        Start-Sleep -Milliseconds 600
        $menuEvents = @(Get-Events | Where-Object { $_.event -eq "native_menu_pick" })
    }
    Info ("native_menu_pick events: " + (($menuEvents | ForEach-Object { $_ | ConvertTo-Json -Compress }) -join " | "))
    Check ($menuEvents.Count -ge 1) "native popup menu delivered pick/dismiss callback to Rune state (picked null = dismissed by Esc; non-null = picked by keys)"
    $ms = Invoke-AppCmd "status 0" -TimeoutSec 6
    Check ($ms.ok) "app responsive after native popup menu closed"
    $p0Still = Invoke-AppCmd "status 0"
    Check ($p0Still.players[0].mpv_created) "player0 still alive after overlays test"

    # --- 12. window move + resize: child HWNDs follow Rune NativeView containers -----------
    # Reload again so the resize screenshots also show an actively playing video frame.
    [void](Invoke-AppCmd "play 0 0")
    [void](Wait-Player 0 { param($p) ($p.loaded_path -like "*clip.mp4") -and ($p.time_pos -ne $null) -and ($p.time_pos -gt 0.3) -and ($p.eof -ne $true) } 10 "clip.mp4 reloaded before resize test")
    $rA = Invoke-AppCmd "rects"
    [void][SpikeWin32]::MoveWindow($top, 140, 90, 2160, 1380, $true)
    Start-Sleep -Milliseconds 1000
    $rB = Invoke-AppCmd "rects"
    $a0 = $rA.rects.players[0]; $b0 = $rB.rects.players[0]
    Info ("resize before: window=$($rA.window.rect | ConvertTo-Json -Compress) p0.hwnd=$($a0.hwnd_rect | ConvertTo-Json -Compress) p0.container=$($a0.container_rect | ConvertTo-Json -Compress)")
    Info ("resize after:  window=$($rB.window.rect | ConvertTo-Json -Compress) p0.hwnd=$($b0.hwnd_rect | ConvertTo-Json -Compress) p0.container=$($b0.container_rect | ConvertTo-Json -Compress)")
    Check (($b0.hwnd_rect.width -eq $b0.container_rect.width) -and ($b0.hwnd_rect.height -eq $b0.container_rect.height)) "after resize: player0 app HWND matches NativeView container size"
    Check (($b0.hwnd_rect.left -eq $b0.container_rect.left) -and ($b0.hwnd_rect.top -eq $b0.container_rect.top)) "after resize: player0 app HWND matches NativeView container position"
    Check (($b0.hwnd_rect.width -gt $a0.hwnd_rect.width) -and ($b0.hwnd_rect.height -gt $a0.hwnd_rect.height)) "after grow: player0 app HWND grew (w $($a0.hwnd_rect.width) -> $($b0.hwnd_rect.width), h $($a0.hwnd_rect.height) -> $($b0.hwnd_rect.height))"
    Check (($rB.window.dpi -eq $rA.window.dpi) -and [Math]::Abs([double]$rB.window.rune_scale - [double]$rA.window.rune_scale) -lt 0.001) "DPI/Rune scale stable across move+resize (dpi=$($rB.window.dpi), scale=$($rB.window.rune_scale))"
    $shot6 = Save-WindowShot "06-after-resize-grow.png"
    $b0r = $b0.hwnd_rect
    $statsB = Get-RegionStats ([int]$b0r.left) ([int]$b0r.top) ([int]$b0r.width) ([int]$b0r.height)
    Check ($statsB.BrightFrac -gt 0.2) "video still rendered after resize (bright=$($statsB.BrightFrac))"
    # Restore window position/size.
    [void][SpikeWin32]::MoveWindow($top, 60, 40, 1920, 1260, $true)
    Start-Sleep -Milliseconds 900
    $rC = Invoke-AppCmd "rects"
    $c0 = $rC.rects.players[0]
    Check (($c0.hwnd_rect.width -eq $c0.container_rect.width) -and ($c0.hwnd_rect.height -eq $c0.container_rect.height)) "after restore: player0 app HWND again matches container size"

    # --- 13. destroy remaining player while playing -> handle released; then quit -----------
    $exclBeforeDestroy0 = Test-ExclusiveOpen $mp4
    Info "exclusive open clip.mp4 before destroying player0: $exclBeforeDestroy0"
    Check (-not $exclBeforeDestroy0) "player0 holds clip.mp4 before destroy"
    $d0 = Invoke-AppCmd "destroy 0"
    Check ($d0.ok -and $d0.had_mpv -and $d0.had_hwnd) "destroy 0 called mpv_terminate_destroy + destroyed app HWND"
    Start-Sleep -Milliseconds 500
    $exclAfterDestroy0 = Test-ExclusiveOpen $mp4
    $renameAfterDestroy0 = Test-RenameRoundTrip $mp4
    Check ($exclAfterDestroy0 -and $renameAfterDestroy0) "after destroy 0 while playing: clip.mp4 released (exclusive open=$exclAfterDestroy0, rename=$renameAfterDestroy0)"
    Check ((Get-PlayerLog 0) -match '=== mpv_terminate_destroy returned ===') "player0.log records mpv_terminate_destroy returning"
    $stEnd = Invoke-AppCmd "status"
    Check ($stEnd.players[0].destroyed -and $stEnd.players[1].destroyed) "both players destroyed; app still responsive"

    $q = Invoke-AppCmd "quit"
    Check ($q.ok -and $q.quitting) "quit command accepted"
    $exited = $proc.WaitForExit(8000)
    if (-not $exited) { throw "app did not exit within 8s after quit" }
    Say "PASS  app exited with code $($proc.ExitCode)"
    Check ((Test-ExclusiveOpen $mp4) -and (Test-ExclusiveOpen $mkv) -and (Test-ExclusiveOpen $webm)) "all media files exclusively openable after app exit"
    Check ((Test-RenameRoundTrip $mp4) -and (Test-RenameRoundTrip $mkv) -and (Test-RenameRoundTrip $webm)) "all media files rename round-trip after app exit"

    $events = Get-Events
    $destroyEvents = @($events | Where-Object { $_.event -eq "destroy_player" })
    Check ($destroyEvents.Count -ge 2) "report contains destroy_player events with terminate_destroy confirmation"
    $shots = @(Get-ChildItem $ShotsDir -Filter "*.png" | Sort-Object Name | ForEach-Object { $_.FullName })
    Say "SHOTS $($shots -join '; ')"
    if ($script:FailureCount -eq 0) {
        Say "RESULT: ALL CHECKS PASSED"
    }
} catch {
    Say "ERROR: $($_.Exception.Message)"
    if ($script:FailureCount -eq 0) { $script:FailureCount = 1 }
    if ($proc -and (-not $proc.HasExited)) {
        try { [System.IO.File]::AppendAllText($script:CmdFile, "quit`n", $script:Utf8NoBom) } catch { }
        Start-Sleep -Milliseconds 600
        if (-not $proc.HasExited) { try { $proc.Kill() } catch { } }
    }
} finally {
    if ($proc -and (-not $proc.HasExited)) {
        try { $proc.Kill() } catch { }
    }
    try {
        [System.IO.File]::WriteAllLines($SummaryFile, $script:Summary.ToArray(), $script:Utf8NoBom)
        Write-Output "SUMMARY: $SummaryFile"
    } catch { }
}
if ($script:FailureCount -gt 0) { exit 1 }
