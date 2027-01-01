#Requires -Version 5.1
# Run on the interactive desktop, with the extracted portable or installed exe.
[CmdletBinding()]
param([Parameter(Mandatory)][string] $Exe, [switch] $Warp, [switch] $Media)
Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'
$Exe = (Resolve-Path -LiteralPath $Exe).Path
if ((Split-Path -Leaf $Exe) -ine 'wavora.exe') { throw 'Expected a packaged wavora.exe' }
if (![Environment]::UserInteractive -or [Diagnostics.Process]::GetCurrentProcess().SessionId -eq 0) {
    throw 'Run in a logged-in desktop session.'
}

# Probe only the HWND owned by the new process. No mouse or key injection.
if (-not ('WavoraWindowCheck' -as [type])) {
    Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class WavoraWindowCheck {
    [StructLayout(LayoutKind.Sequential)] struct Rect { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct MonitorInfo {
        public int Size;
        public Rect Monitor, Work;
        public uint Flags;
    }
    [DllImport("user32.dll")] static extern IntPtr MonitorFromWindow(IntPtr h, uint flags);
    [DllImport("user32.dll")] static extern bool GetMonitorInfo(IntPtr monitor, ref MonitorInfo info);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] static extern bool ClientToScreen(IntPtr h, ref Point p);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr h, out Rect r);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr h);
    [DllImport("user32.dll")] static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern IntPtr SendMessageTimeout(IntPtr h, uint msg,
        IntPtr wp, IntPtr lp, uint flags, uint timeout, out IntPtr result);
    [DllImport("user32.dll")] static extern bool IsZoomed(IntPtr h);
    static int Send(IntPtr h, uint msg, int wp, int x, int y) {
        IntPtr value;
        if (SendMessageTimeout(h, msg, new IntPtr(wp), new IntPtr((y << 16) | (x & 65535)),
                2, 2000, out value) == IntPtr.Zero) throw new TimeoutException("Window message " + msg);
        return value.ToInt32();
    }
    static int Hit(IntPtr h, int x, int y) { return Send(h, 0x84, 0, x, y); }
    static Rect ClientBounds(IntPtr h) {
        Rect r;
        var p = new Point();
        if (!GetClientRect(h, out r) || !ClientToScreen(h, ref p)) throw new Exception("Missing client geometry");
        return new Rect { Left = p.X, Top = p.Y, Right = p.X + r.Right, Bottom = p.Y + r.Bottom };
    }
    static bool FindButton(IntPtr h, Rect bounds, out Point point) {
        double scale = GetDpiForWindow(h) / 96.0;
        for (int dx = 20; dx <= 140; dx += 8) {
            point = new Point { X = bounds.Right - (int)(dx * scale), Y = bounds.Top + (int)(36 * scale) };
            if (Hit(h, point.X, point.Y) == 9) return true; // HTMAXBUTTON
        }
        point = new Point();
        return false;
    }
    static string Bounds(Rect r) {
        return String.Format("({0},{1}) {2}x{3}", r.Left, r.Top, r.Right - r.Left, r.Bottom - r.Top);
    }
    static bool Presented(string path, Rect client) {
        int w = client.Right - client.Left, h = client.Bottom - client.Top;
        // Portico replaces a complete P6 file atomically after presentation.
        // A changed HWND size alone does not show that the swapchain caught up.
        string header = String.Format("P6\n{0} {1}\n255\n", w, h);
        using (var stream = System.IO.File.Open(path, System.IO.FileMode.Open, System.IO.FileAccess.Read,
                   System.IO.FileShare.ReadWrite | System.IO.FileShare.Delete)) {
            if (stream.Length != header.Length + 3L*w*h) return false;
            foreach (char ch in header) if (stream.ReadByte() != ch) return false;
        }
        return true;
    }
    public static void CheckButtons(IntPtr h, string frame) {
        var old = SetThreadDpiAwarenessContext(new IntPtr(-4));
        try {
            Rect normal;
            Point button;
            var info = new MonitorInfo { Size = Marshal.SizeOf(typeof(MonitorInfo)) };
            if (IsZoomed(h) || !GetWindowRect(h, out normal) ||
                !GetMonitorInfo(MonitorFromWindow(h, 2), ref info) || !FindButton(h, ClientBounds(h), out button))
                throw new Exception("Missing initial window, work area or caption button");
            for (int i = 0; i < 6; i++) {
                bool maximize = i % 2 == 0;
                Rect expected = maximize ? info.Work : normal;
                // Follow the non-client press and captured client release path.
                // Do not change the system pointer or bypass the button with ShowWindow.
                Send(h, 0xA0, 9, button.X, button.Y); // WM_NCMOUSEMOVE
                Send(h, 0xA1, 9, button.X, button.Y); // WM_NCLBUTTONDOWN
                var p = button;
                if (!ScreenToClient(h, ref p)) throw new Exception("Missing client origin");
                Send(h, 0x202, 0, p.X, p.Y); // WM_LBUTTONUP
                var timer = System.Diagnostics.Stopwatch.StartNew();
                while (true) {
                    System.Threading.Thread.Sleep(50);
                    Rect outer;
                    if (!GetWindowRect(h, out outer)) throw new Exception("Window disappeared");
                    // Maximized HWNDs may retain an invisible resize frame outside the work area.
                    Rect client = ClientBounds(h);
                    Rect actual = maximize ? client : outer;
                    if (IsZoomed(h) == maximize && actual.Equals(expected) && FindButton(h, client, out button)
                        && Presented(frame, client)) {
                        Console.WriteLine("Caption step {0}, presented client {1}", i+1, Bounds(client));
                        break;
                    }
                    if (timer.ElapsedMilliseconds >= 6000) throw new Exception(
                        "Caption step " + (i+1) + " expected " + Bounds(expected) + ", client " +
                        Bounds(client) + ", outer " + Bounds(outer) + ", maximized=" + IsZoomed(h));
                }
            }
            if (normal.Left < info.Work.Left || normal.Top < info.Work.Top ||
                normal.Right > info.Work.Right || normal.Bottom > info.Work.Bottom)
                throw new Exception("Initial window exceeds work area: " + Bounds(normal));
        } finally {
            if (old != IntPtr.Zero) SetThreadDpiAwarenessContext(old);
        }
    }
    [DllImport("user32.dll")] static extern bool ScreenToClient(IntPtr h, ref Point p);
    public static string Check(IntPtr h) {
        var old = SetThreadDpiAwarenessContext(new IntPtr(-4));
        try {
            Rect win, client;
            var origin = new Point();
            if (!GetWindowRect(h, out win) || !GetClientRect(h, out client) ||
                !ClientToScreen(h, ref origin)) throw new Exception("Missing window geometry");
            var scale = GetDpiForWindow(h) / 96.0;
            if (scale <= 0 || client.Right < 1 || client.Bottom < 1)
                throw new Exception("Invalid DPI or client area");
            if (origin.Y - win.Top > 4 * scale) throw new Exception("Unexpected native title bar");
            int y = origin.Y + client.Bottom / 2;
            if (Hit(h, origin.X + client.Right / 2, y) != 1) throw new Exception("Non-client content");
            if (Hit(h, origin.X + 1, y) != 10) throw new Exception("Missing left resize edge");
            // Sample the header without depending on exact design token values.
            bool caption = false, maximize = false;
            for (int dy = 16; dy < 56 && !(caption && maximize); dy += 8) {
                for (int dx = 12; dx < client.Right / scale; dx += 10) {
                    int hit = Hit(h, origin.X + client.Right - (int)(dx * scale),
                                  origin.Y + (int)(dy * scale));
                    if (hit == 9) maximize = true;
                    if (hit == 2) caption = true;
                    if (caption && maximize) break;
                }
            }
            if (!caption || !maximize) throw new Exception(
                "Missing caption or maximize hit region. Caption=" + caption + ", maximize=" + maximize);
            return String.Format("Client {0}x{1}, DPI {2}, native title inset {3}, drag/resize/maximize OK",
                client.Right, client.Bottom, GetDpiForWindow(h), origin.Y - win.Top);
        } finally {
            if (old != IntPtr.Zero) SetThreadDpiAwarenessContext(old);
        }
    }
}
'@
}

$root = Join-Path ([IO.Path]::GetTempPath()) ("Wavora window " + [guid]::NewGuid().ToString('N'))
[void](New-Item -ItemType Directory -Path $root)
Write-Output "Sandbox $root"
$start = New-Object Diagnostics.ProcessStartInfo
$start.FileName = $Exe
if ($Media) {
    . "$PSScriptRoot\verify-media.ps1"
    $sample = New-SilentTrack $root
    $start.Arguments = '"' + $sample + '"'
}
$start.WorkingDirectory = $root
$start.UseShellExecute = $false
$start.RedirectStandardError = $true
$vars = $start.EnvironmentVariables
foreach ($key in @($vars.Keys)) {
    if ($key -match '^(GST_|WAVORA_|OPTICS_|PORTICO_)') { $vars.Remove($key) }
}
$vars['PATH'] = "$env:SystemRoot\System32;$env:SystemRoot"
$vars['WAVORA_SANDBOX'] = $root
$vars['GST_REGISTRY_1_0'] = Join-Path $root 'registry.bin'
# Portico reads back the app surface before composition, independent of
# occlusion and the user's desktop. Never capture unrelated windows.
$frame = Join-Path $root 'frame.ppm'
$vars['PORTICO_WINDOW_CAPTURE'] = $frame
$vars['PORTICO_WINDOW_CAPTURE_INTERVAL_MS'] = '1'
if ($Warp) { $vars['OPTICS_GFX_D3D12_WARP'] = '1' }
$player = [Diagnostics.Process]::Start($start)
try {
    $err = $player.StandardError.ReadToEndAsync()
    $deadline = [DateTime]::UtcNow.AddSeconds(45)
    do {
        Start-Sleep -Milliseconds 500
        $player.Refresh()
        if ($player.HasExited) { throw "Exited before window verification ($($player.ExitCode))" }
        $handle = $player.MainWindowHandle
    } while ($handle -eq [IntPtr]::Zero -and [DateTime]::UtcNow -lt $deadline)
    if ($handle -eq [IntPtr]::Zero) { throw 'Window creation timed out' }
    # The application publishes caption hit regions during the first frame.
    $deadline = [DateTime]::UtcNow.AddSeconds(15)
    do {
        Start-Sleep -Milliseconds 500
        try { [WavoraWindowCheck]::Check($handle); break }
        catch { if ([DateTime]::UtcNow -ge $deadline) { throw } }
    } while ($true)
    $deadline = [DateTime]::UtcNow.AddSeconds(15)
    do {
        if (Test-Path -LiteralPath $frame -PathType Leaf) {
            $pixels = [IO.File]::ReadAllBytes($frame)
            $header = [Text.Encoding]::ASCII.GetString($pixels, 0, [Math]::Min(64, $pixels.Length))
            if ($header -match '^P6\s+(\d+)\s+(\d+)\s+255\s') {
                $offset = $Matches[0].Length
                $width = [int]$Matches[1]
                $height = [int]$Matches[2]
                if ($pixels.Length -eq $offset + 3 * $width * $height) {
                    # Reject a uniform clear color or an empty swapchain.
                    $colors = @{}
                    for ($i = $offset; $i + 2 -lt $pixels.Length; $i += 3 * 101) {
                        $colors[([int]$pixels[$i] * 65536 + [int]$pixels[$i+1] * 256 + $pixels[$i+2])] = 1
                        if ($colors.Count -ge 8) { break }
                    }
                    if ($colors.Count -ge 8) { break }
                }
            }
        }
        if ([DateTime]::UtcNow -ge $deadline) { throw 'No nonuniform Portico frame was presented' }
        Start-Sleep -Milliseconds 250
    } while ($true)
    if ($Media) { Test-WavoraMediaSession $sample }
    $snapshot = Join-Path $root 'window.ppm'
    [IO.File]::WriteAllBytes($snapshot, $pixels)
    Write-Output "Verified frame $snapshot"
    [WavoraWindowCheck]::CheckButtons($handle, $frame)
    Write-Output 'Three caption button cycles restored exact window bounds and refreshed hit regions'
    if (!$player.CloseMainWindow() -or !$player.WaitForExit(15000) -or $player.ExitCode -ne 0) {
        throw 'Window did not close cleanly'
    }
    Write-Output 'Maximize, restore and normal close passed'
} finally {
    if (!$player.HasExited) {
        [void]$player.CloseMainWindow()
        if (!$player.WaitForExit(10000)) { $player.Kill() }
    }
    if ($err.Wait(5000) -and $err.Result) {
        [IO.File]::WriteAllText((Join-Path $root 'stderr.log'), $err.Result)
        Write-Output $err.Result
    }
    $player.Dispose()
}
