# 用合成样本打开 Tenon，并把客户区设为指定的逻辑尺寸。不使用已有设置，也不修改 fixtures。
param(
    [int]$Width = 1280,
    [int]$Height = 800,
    [string]$App = "target/release/tenon-desktop.exe",
    # 写入隔离设置文件的内容，例如 'tree_visible = false'。
    [string]$Settings = ""
)

$ErrorActionPreference = "Stop"
$app = (Resolve-Path (Join-Path (Split-Path $PSScriptRoot) $App)).Path
$root = Join-Path $env:TEMP "tenon-sample"
if (Test-Path $root) { Remove-Item $root -Recurse -Force }
$null = New-Item (Join-Path $root "data") -ItemType Directory
Copy-Item (Join-Path (Split-Path $PSScriptRoot) "fixtures/experience") (Join-Path $root "vault") -Recurse
[IO.File]::WriteAllText((Join-Path $root "data/settings.toml"), $Settings)
$env:TENON_DATA_DIR = Join-Path $root "data"

Add-Type @"
using System;
using System.Runtime.InteropServices;
public static class SampleWindow {
    [StructLayout(LayoutKind.Sequential)] public struct Rect { public int L, T, R, B; }
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr value);
    [DllImport("user32.dll")] static extern uint GetDpiForWindow(IntPtr window);
    [DllImport("user32.dll")] static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] static extern bool GetClientRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] static extern bool SetWindowPos(IntPtr window, IntPtr after, int x, int y, int w, int h, uint flags);
    public static string Resize(IntPtr window, int width, int height) {
        SetProcessDpiAwarenessContext(new IntPtr(-4));
        uint dpi = GetDpiForWindow(window);
        Rect outer, client;
        GetWindowRect(window, out outer);
        GetClientRect(window, out client);
        SetWindowPos(window, IntPtr.Zero, 0, 0,
            (int)(width * dpi / 96) + (outer.R - outer.L) - client.R,
            (int)(height * dpi / 96) + (outer.B - outer.T) - client.B, 0x4);
        SetForegroundWindow(window);
        GetClientRect(window, out client);
        return string.Format("client={0}x{1} dpi={2}", client.R * 96 / dpi, client.B * 96 / dpi, dpi);
    }
}
"@

$process = Start-Process $app -ArgumentList "`"$(Join-Path $root 'vault')`"" -PassThru
while (-not $process.MainWindowHandle -and -not $process.HasExited) { Start-Sleep -Milliseconds 100; $process.Refresh() }
Start-Sleep -Seconds 1
[SampleWindow]::Resize($process.MainWindowHandle, $Width, $Height)
