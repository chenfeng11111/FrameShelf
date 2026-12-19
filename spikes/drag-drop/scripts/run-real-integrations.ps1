# Real desktop integration probe: native Open File / Open Folder dialogs (non-blocking), open with
# default program, reveal in Explorer. Uses the app's env-driven probe hook (FS_SPIKE_PROBE).
param(
    [string]$AppExe = (Join-Path $PSScriptRoot "..\target\debug\frameshelf-drag-drop.exe"),
    [string]$Fixtures = "C:\Users\chenf\AppData\Local\Temp\opencode\drag-drop-fixtures",
    [string]$Out = "C:\Users\chenf\AppData\Local\Temp\opencode\drag-drop-spike\integrations",
    [string]$Only = ""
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
$null = [DpiAwareShim]::SetProcessDPIAware()

if (-not ("NativeWin" -as [type])) {
Add-Type @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;
public static class NativeWin {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);
    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc cb, IntPtr lParam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowText(IntPtr hWnd, StringBuilder sb, int max);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetClassName(IntPtr hWnd, StringBuilder sb, int max);
    [DllImport("user32.dll")] public static extern uint GetWindowThreadProcessId(IntPtr hWnd, out uint pid);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);
    public class WinInfo { public IntPtr Hwnd; public uint Pid; public string Title; public string Class; }
    public static List<WinInfo> Windows() {
        var list = new List<WinInfo>();
        EnumWindows((h, l) => {
            if (!IsWindowVisible(h)) return true;
            var t = new StringBuilder(512); GetWindowText(h, t, 512);
            var c = new StringBuilder(256); GetClassName(h, c, 256);
            uint pid; GetWindowThreadProcessId(h, out pid);
            list.Add(new WinInfo { Hwnd = h, Pid = pid, Title = t.ToString(), Class = c.ToString() });
            return true;
        }, IntPtr.Zero);
        return list;
    }
}
"@
}

$AppExe = [System.IO.Path]::GetFullPath($AppExe)
if (-not (Test-Path $AppExe)) { throw "App exe not found: $AppExe" }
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
    $g.Dispose(); $bmp.Dispose()
}

function Wait-Log([string]$Path, [string]$Pattern, [int]$TimeoutMs = 12000) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        if ((Test-Path $Path) -and (Select-String -Path $Path -Pattern $Pattern -Quiet)) { return $true }
        Start-Sleep -Milliseconds 150
    }
    return $false
}

function Wait-Window([scriptblock]$Predicate, [int]$TimeoutMs = 10000) {
    $sw = [Diagnostics.Stopwatch]::StartNew()
    while ($sw.ElapsedMilliseconds -lt $TimeoutMs) {
        foreach ($w in [NativeWin]::Windows()) {
            if (& $Predicate $w) { return $w }
        }
        Start-Sleep -Milliseconds 200
    }
    return $null
}

$probes = @(
    @{ Name = "open-file"; Probe = "open-file"; Path = "" },
    @{ Name = "open-folder"; Probe = "open-folder"; Path = "" },
    @{ Name = "open-default"; Probe = "open-default"; Path = (Join-Path $Out "probe-open-default.txt") },
    @{ Name = "reveal"; Probe = "reveal"; Path = (Join-Path $Fixtures "still.png") }
)
if ($Only) { $probes = $probes | Where-Object { $_.Name -eq $Only } }

foreach ($p in $probes) {
    $name = $p.Name
    $log = Join-Path $Out "probe-$name.log"
    $outFile = Join-Path $Out "probe-$name.stdout.txt"
    $errFile = Join-Path $Out "probe-$name.stderr.txt"
    Remove-Item -Force $log, $outFile, $errFile -ErrorAction SilentlyContinue
    if ($name -eq "open-default") {
        Set-Content -Encoding ASCII $p.Path "FrameShelf Spike default-program open probe"
    }
    $before = @([NativeWin]::Windows() | ForEach-Object { $_.Hwnd })

    $app = $null
    try {
        $env:FS_DRAGDROP_LOG = $log
        $env:FS_SPIKE_PROBE = $p.Probe
        if ($p.Path) { $env:FS_SPIKE_PROBE_PATH = $p.Path } else { Remove-Item Env:\FS_SPIKE_PROBE_PATH -ErrorAction SilentlyContinue }
        $app = Start-Process -FilePath $AppExe -PassThru -RedirectStandardOutput $outFile -RedirectStandardError $errFile
        $null = Wait-Log $log "app.on_ready" 15000
        $triggered = Wait-Log $log "probe.trigger" 10000
        Write-Output "== probe $name pid=$($app.Id) triggered=$triggered =="

        if ($name -eq "open-file" -or $name -eq "open-folder") {
            $requested = Wait-Log $log "dialog\.(open_file|open_folder)\.request" 8000
            $dlg = Wait-Window { param($w) $w.Pid -eq $app.Id -and $w.Class -eq "#32770" } 8000
            Start-Sleep -Milliseconds 700
            Save-Screen (Join-Path $Out "dialog-$name.png")
            Write-Output "requested=$requested dialogHwnd=$(if ($dlg) { '0x{0:x}' -f $dlg.Hwnd.ToInt64() } else { 'none' }) title=$(if ($dlg) { $dlg.Title } else { '' })"
            if ($dlg) {
                $null = [NativeWin]::PostMessage($dlg.Hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
                $cancelled = Wait-Log $log "dialog\..*\.cancelled" 8000
                Write-Output "closed_with_wm_close=true callback_cancelled_logged=$cancelled"
            } else {
                Write-Output "closed_with_wm_close=false"
            }
            # App still alive and logging after the dialog closed.
            $alive = -not $app.HasExited
            Write-Output "app_alive_after_dialog=$alive"
        }
        elseif ($name -eq "open-default") {
            $queued = Wait-Log $log "path\.open_path\.queued" 8000
            $leaf = [System.IO.Path]::GetFileName($p.Path)
            $win = Wait-Window { param($w) ($before -notcontains $w.Hwnd) -and ($w.Title -like "*$leaf*" -or $w.Title -like "*probe-open-default*") } 12000
            Start-Sleep -Milliseconds 700
            Save-Screen (Join-Path $Out "open-default.png")
            Write-Output "queued=$queued newWindow=$(if ($win) { '0x{0:x}' -f $win.Hwnd.ToInt64() } else { 'none' }) class=$(if ($win) { $win.Class } else { '' }) title=$(if ($win) { $win.Title } else { '' })"
            if ($win) {
                $null = [NativeWin]::PostMessage($win.Hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
                Start-Sleep -Milliseconds 500
                Write-Output "closed_probe_window=true"
            }
        }
        elseif ($name -eq "reveal") {
            $queued = Wait-Log $log "path\.reveal_path\.queued" 8000
            $win = Wait-Window { param($w) ($before -notcontains $w.Hwnd) -and ($w.Class -eq "CabinetWClass") -and ($w.Title -like "*drag-drop-fixtures*") } 12000
            Start-Sleep -Milliseconds 900
            Save-Screen (Join-Path $Out "reveal.png")
            Write-Output "queued=$queued explorerWindow=$(if ($win) { '0x{0:x}' -f $win.Hwnd.ToInt64() } else { 'none' }) class=$(if ($win) { $win.Class } else { '' }) title=$(if ($win) { $win.Title } else { '' })"
            if ($win) {
                $null = [NativeWin]::PostMessage($win.Hwnd, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
                Start-Sleep -Milliseconds 500
                Write-Output "closed_explorer_window=true"
            }
        }
        Write-Output "== app log =="
        if (Test-Path $log) { Get-Content $log | Out-Host }
    }
    finally {
        if ($app -and -not $app.HasExited) { Stop-Process -Id $app.Id -Force -ErrorAction SilentlyContinue }
        Remove-Item Env:\FS_SPIKE_PROBE -ErrorAction SilentlyContinue
        Remove-Item Env:\FS_SPIKE_PROBE_PATH -ErrorAction SilentlyContinue
        Start-Sleep -Milliseconds 400
    }
}
