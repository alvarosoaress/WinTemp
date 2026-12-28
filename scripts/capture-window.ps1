param(
    [Parameter(Mandatory = $true)]
    [string]$Output,
    [string]$Title = "Monitor de Barra",
    [int]$MinWidth = 400,
    [int]$MinHeight = 300,
    [int]$DelayMs = 350,
    [switch]$ForceRegion
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName System.Drawing
Add-Type @"
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class WindowCaptureNative {
    public delegate bool EnumWindowsProc(IntPtr hWnd, IntPtr lParam);

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    [DllImport("user32.dll")] public static extern bool EnumWindows(EnumWindowsProc lpEnumFunc, IntPtr lParam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern int GetWindowTextW(IntPtr hWnd, StringBuilder text, int count);
    [DllImport("user32.dll")] public static extern int GetWindowTextLengthW(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr hWnd, out RECT rect);
    [DllImport("user32.dll")] public static extern bool PrintWindow(IntPtr hWnd, IntPtr hdc, uint flags);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern bool ShowWindow(IntPtr hWnd, int cmd);
    [DllImport("user32.dll")] public static extern bool BringWindowToTop(IntPtr hWnd);
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("dwmapi.dll")] public static extern int DwmGetWindowAttribute(IntPtr hwnd, int attr, out RECT rect, int size);

    public static IntPtr FindWindow(string title, int minWidth, int minHeight) {
        IntPtr best = IntPtr.Zero;
        long bestArea = 0;
        EnumWindows((hWnd, lParam) => {
            if (!IsWindowVisible(hWnd)) return true;
            int len = GetWindowTextLengthW(hWnd);
            if (len == 0) return true;
            var sb = new StringBuilder(len + 1);
            GetWindowTextW(hWnd, sb, sb.Capacity);
            if (sb.ToString() != title) return true;
            RECT rect;
            if (!GetWindowRect(hWnd, out rect)) return true;
            int w = rect.Right - rect.Left;
            int h = rect.Bottom - rect.Top;
            if (w < minWidth || h < minHeight) return true;
            long area = (long)w * h;
            if (area > bestArea) { bestArea = area; best = hWnd; }
            return true;
        }, IntPtr.Zero);
        return best;
    }

    public static RECT GetBounds(IntPtr hWnd) {
        RECT rect;
        if (DwmGetWindowAttribute(hWnd, 9, out rect, Marshal.SizeOf(typeof(RECT))) != 0) {
            GetWindowRect(hWnd, out rect);
        }
        return rect;
    }
}
"@

function Get-PixelVariance([System.Drawing.Bitmap]$bitmap, [int]$step = 12) {
    $first = $null
    $different = 0
    $nonBlack = 0
    $samples = 0
    for ($y = 0; $y -lt $bitmap.Height; $y += $step) {
        for ($x = 0; $x -lt $bitmap.Width; $x += $step) {
            $c = $bitmap.GetPixel($x, $y)
            $samples++
            if ($c.R -gt 4 -or $c.G -gt 4 -or $c.B -gt 4) { $nonBlack++ }
            if ($null -eq $first) { $first = $c } elseif ($c.ToArgb() -ne $first.ToArgb()) { $different++ }
        }
    }
    if ($samples -eq 0) { return 0.0 }
    return @{ Different = $different / $samples; NonBlack = $nonBlack / $samples }
}

$hwnd = [WindowCaptureNative]::FindWindow($Title, $MinWidth, $MinHeight)
if ($hwnd -eq [IntPtr]::Zero) {
    Write-Error "Janela '$Title' não encontrada."
    exit 1
}

$outPath = [System.IO.Path]::GetFullPath($Output)
$outDir = [System.IO.Path]::GetDirectoryName($outPath)
if ($outDir -and -not (Test-Path $outDir)) { New-Item -ItemType Directory -Force -Path $outDir | Out-Null }

$preRect = [WindowCaptureNative]::GetBounds($hwnd)
[WindowCaptureNative]::ShowWindow($hwnd, 9) | Out-Null
[WindowCaptureNative]::BringWindowToTop($hwnd) | Out-Null
[WindowCaptureNative]::SetForegroundWindow($hwnd) | Out-Null
# Move o ponteiro para fora da janela para não deixar hover acidental na captura.
[WindowCaptureNative]::SetCursorPos([Math]::Max(0, $preRect.Left - 24), [Math]::Max(0, $preRect.Top - 24)) | Out-Null
Start-Sleep -Milliseconds $DelayMs

$rect = [WindowCaptureNative]::GetBounds($hwnd)
$width = [Math]::Max(1, $rect.Right - $rect.Left)
$height = [Math]::Max(1, $rect.Bottom - $rect.Top)

$method = "PrintWindow"
$bitmap = $null

if (-not $ForceRegion) {
    $bitmap = New-Object System.Drawing.Bitmap($width, $height, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $hdc = $graphics.GetHdc()
    $ok = [WindowCaptureNative]::PrintWindow($hwnd, $hdc, 2)
    $graphics.ReleaseHdc($hdc)
    $graphics.Dispose()
    $stats = Get-PixelVariance $bitmap
    if (-not $ok -or $stats.NonBlack -lt 0.15 -or $stats.Different -lt 0.01) {
        $bitmap.Dispose()
        $bitmap = $null
    }
}

if ($null -eq $bitmap) {
    $method = "Region"
    # Garante a janela em primeiro plano antes de copiar a região visível.
    [WindowCaptureNative]::ShowWindow($hwnd, 9) | Out-Null
    [WindowCaptureNative]::SetForegroundWindow($hwnd) | Out-Null
    Start-Sleep -Milliseconds 250
    $rect = [WindowCaptureNative]::GetBounds($hwnd)
    $width = [Math]::Max(1, $rect.Right - $rect.Left)
    $height = [Math]::Max(1, $rect.Bottom - $rect.Top)
    $bitmap = New-Object System.Drawing.Bitmap($width, $height, [System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $graphics = [System.Drawing.Graphics]::FromImage($bitmap)
    $graphics.CopyFromScreen($rect.Left, $rect.Top, 0, 0, (New-Object System.Drawing.Size($width, $height)), [System.Drawing.CopyPixelOperation]::SourceCopy)
    $graphics.Dispose()
}

$bitmap.Save($outPath, [System.Drawing.Imaging.ImageFormat]::Png)
$bitmap.Dispose()
Write-Output "Capturado ($method) ${width}x${height}: $outPath"
