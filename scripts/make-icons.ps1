# Gera assets/app-icon.png e assets/app.ico (32x32) com System.Drawing se não existirem.
# Sem dependências externas; rode de qualquer diretório.

param()

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing
Add-Type -Namespace MonitorDeBarra -Name NativeIcon -MemberDefinition @'
[System.Runtime.InteropServices.DllImport("user32.dll")]
public static extern bool DestroyIcon(System.IntPtr hIcon);
'@

$root = Split-Path -Parent $PSScriptRoot
$assets = Join-Path $root 'assets'
New-Item -ItemType Directory -Force -Path $assets | Out-Null

$pngPath = Join-Path $assets 'app-icon.png'
$icoPath = Join-Path $assets 'app.ico'

function New-MonitorIconBitmap {
    $bmp = New-Object System.Drawing.Bitmap 32, 32, ([System.Drawing.Imaging.PixelFormat]::Format32bppArgb)
    $graphics = [System.Drawing.Graphics]::FromImage($bmp)
    $graphics.SmoothingMode = [System.Drawing.Drawing2D.SmoothingMode]::AntiAlias
    $graphics.Clear([System.Drawing.Color]::Transparent)

    $background = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 15, 108, 189))
    $path = New-Object System.Drawing.Drawing2D.GraphicsPath
    $radius = 7
    $diameter = $radius * 2
    $max = 31
    $path.AddArc(1, 1, $diameter, $diameter, 180, 90)
    $path.AddArc($max - $diameter, 1, $diameter, $diameter, 270, 90)
    $path.AddArc($max - $diameter, $max - $diameter, $diameter, $diameter, 0, 90)
    $path.AddArc(1, $max - $diameter, $diameter, $diameter, 90, 90)
    $path.CloseFigure()
    $graphics.FillPath($background, $path)

    $white = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::White)
    $stem = New-Object System.Drawing.Pen ([System.Drawing.Color]::White), 3.2
    $stem.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
    $stem.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
    $graphics.DrawLine($stem, 16, 7, 16, 20)
    $graphics.FillEllipse($white, 10.5, 16, 11, 11)

    $red = New-Object System.Drawing.SolidBrush ([System.Drawing.Color]::FromArgb(255, 196, 43, 28))
    $mercury = New-Object System.Drawing.Pen ([System.Drawing.Color]::FromArgb(255, 196, 43, 28)), 2
    $mercury.StartCap = [System.Drawing.Drawing2D.LineCap]::Round
    $mercury.EndCap = [System.Drawing.Drawing2D.LineCap]::Round
    $graphics.DrawLine($mercury, 16, 14, 16, 21)
    $graphics.FillEllipse($red, 13, 18.5, 6, 6)

    $stem.Dispose()
    $mercury.Dispose()
    $white.Dispose()
    $red.Dispose()
    $background.Dispose()
    $path.Dispose()
    $graphics.Dispose()
    return $bmp
}

if (-not (Test-Path $pngPath)) {
    $bmp = New-MonitorIconBitmap
    try {
        $bmp.Save($pngPath, [System.Drawing.Imaging.ImageFormat]::Png)
    } finally {
        $bmp.Dispose()
    }
    Write-Host "Gerado $pngPath"
} else {
    Write-Host "Mantido $pngPath"
}

if (-not (Test-Path $icoPath)) {
    $bmp = New-MonitorIconBitmap
    try {
        $hicon = $bmp.GetHicon()
        try {
            $icon = [System.Drawing.Icon]::FromHandle($hicon)
            try {
                $stream = [System.IO.File]::Create($icoPath)
                try {
                    $icon.Save($stream)
                } finally {
                    $stream.Dispose()
                }
            } finally {
                $icon.Dispose()
            }
        } finally {
            [MonitorDeBarra.NativeIcon]::DestroyIcon($hicon) | Out-Null
        }
    } finally {
        $bmp.Dispose()
    }
    Write-Host "Gerado $icoPath"
} else {
    Write-Host "Mantido $icoPath"
}
