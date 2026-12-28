# Inspeciona a faixa MonitorDeBarra.Strip dentro de Shell_TrayWnd.
#
# Uso: powershell -ExecutionPolicy Bypass -File scripts/inspect-taskbar.ps1
# Imprime JSON { found, visible, parent_ok, rect, tray_rect, buttons_right, overlaps_batteryhub }.
# Sai com codigo 0 somente se found && visible && parent_ok.
# Nao modifica nada no sistema: so le janelas (Win32 + UI Automation).

$ErrorActionPreference = 'Stop'

Add-Type -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Runtime.InteropServices;
using System.Text;

public static class InspectNative {
    public delegate bool EnumProc(IntPtr hwnd, IntPtr lParam);

    [StructLayout(LayoutKind.Sequential)]
    public struct RECT { public int Left, Top, Right, Bottom; }

    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern IntPtr FindWindow(string cls, string title);
    [DllImport("user32.dll")]
    public static extern bool EnumChildWindows(IntPtr parent, EnumProc callback, IntPtr lParam);
    [DllImport("user32.dll")]
    public static extern bool EnumWindows(EnumProc callback, IntPtr lParam);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetClassName(IntPtr hwnd, StringBuilder buffer, int max);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    public static extern int GetWindowText(IntPtr hwnd, StringBuilder buffer, int max);
    [DllImport("user32.dll")]
    public static extern IntPtr GetParent(IntPtr hwnd);
    [DllImport("user32.dll")]
    public static extern bool IsWindow(IntPtr hwnd);
    [DllImport("user32.dll")]
    public static extern bool IsWindowVisible(IntPtr hwnd);
    [DllImport("user32.dll")]
    public static extern bool GetWindowRect(IntPtr hwnd, out RECT rect);
    [DllImport("user32.dll")]
    public static extern uint GetDpiForWindow(IntPtr hwnd);
    [DllImport("user32.dll")]
    public static extern bool SetProcessDpiAwarenessContext(IntPtr value);

    public static string ClassOf(IntPtr hwnd) {
        var buffer = new StringBuilder(256);
        GetClassName(hwnd, buffer, buffer.Capacity);
        return buffer.ToString();
    }

    public static string TitleOf(IntPtr hwnd) {
        var buffer = new StringBuilder(512);
        GetWindowText(hwnd, buffer, buffer.Capacity);
        return buffer.ToString();
    }

    public static List<IntPtr> Children(IntPtr parent) {
        var list = new List<IntPtr>();
        EnumChildWindows(parent, delegate(IntPtr hwnd, IntPtr lParam) { list.Add(hwnd); return true; }, IntPtr.Zero);
        return list;
    }

    public static List<IntPtr> Tops() {
        var list = new List<IntPtr>();
        EnumWindows(delegate(IntPtr hwnd, IntPtr lParam) { list.Add(hwnd); return true; }, IntPtr.Zero);
        return list;
    }
}
'@

# Coordenadas fisicas (sem virtualizacao de DPI) quando o processo permitir.
try { [void][InspectNative]::SetProcessDpiAwarenessContext([IntPtr](-4)) } catch { }

function Get-RectMap([IntPtr]$hwnd) {
    $r = New-Object InspectNative+RECT
    if (-not [InspectNative]::GetWindowRect($hwnd, [ref]$r)) { return $null }
    return [ordered]@{ left = $r.Left; top = $r.Top; right = $r.Right; bottom = $r.Bottom }
}

function Test-RectOverlap($a, $b) {
    if ($null -eq $a -or $null -eq $b) { return $false }
    return ($a.left -lt $b.right -and $a.right -gt $b.left -and $a.top -lt $b.bottom -and $a.bottom -gt $b.top)
}

$taskbar = [InspectNative]::FindWindow('Shell_TrayWnd', $null)
$taskbarFound = ($taskbar -ne [IntPtr]::Zero) -and [InspectNative]::IsWindow($taskbar)

$strip = [IntPtr]::Zero
$children = @()
if ($taskbarFound) {
    $children = [InspectNative]::Children($taskbar)
    $candidates = @($children | Where-Object {
        ([InspectNative]::ClassOf($_) -eq 'MonitorDeBarra.Strip') -and ([InspectNative]::GetParent($_) -eq $taskbar)
    })
    if ($candidates.Count -gt 0) {
        # Prefere a primeira visivel; senao a primeira encontrada.
        $strip = @($candidates | Where-Object { [InspectNative]::IsWindowVisible($_) })[0]
        if ($null -eq $strip) { $strip = $candidates[0] }
    }
}

$found = ($strip -ne [IntPtr]::Zero) -and [InspectNative]::IsWindow($strip)
$visible = $false
$parentOk = $false
$stripRect = $null
if ($found) {
    $visible = [InspectNative]::IsWindowVisible($strip)
    $parentOk = $taskbarFound -and ([InspectNative]::IsWindow($taskbar)) -and ([InspectNative]::GetParent($strip) -eq $taskbar)
    $stripRect = Get-RectMap $strip
}

$trayRect = $null
if ($taskbarFound) {
    $tray = @($children | Where-Object { [InspectNative]::ClassOf($_) -eq 'TrayNotifyWnd' })[0]
    if ($null -ne $tray -and $tray -ne [IntPtr]::Zero) { $trayRect = Get-RectMap $tray }
}

# buttons_right: borda direita (x de tela) do ultimo botao da barra antes da bandeja, via UIA.
$trayLeft = $null
if ($null -ne $trayRect) { $trayLeft = $trayRect.left }
$buttonsRight = $null
try {
    Add-Type -AssemblyName UIAutomationClient | Out-Null
    Add-Type -AssemblyName UIAutomationTypes | Out-Null
    if ($taskbarFound) {
        $root = [System.Windows.Automation.AutomationElement]::FromHandle($taskbar)
        $elements = $root.FindAll(
            [System.Windows.Automation.TreeScope]::Descendants,
            [System.Windows.Automation.Condition]::TrueCondition
        )
        $parsed = New-Object System.Collections.ArrayList
        for ($i = 0; $i -lt $elements.Count; $i++) {
            $e = $elements.Item($i)
            try {
                $rect = $e.Current.BoundingRectangle
                if ([double]::IsInfinity($rect.Left) -or [double]::IsNaN($rect.Width) -or $rect.Width -le 0 -or $rect.Height -le 0) { continue }
                $id = $e.Current.AutomationId
                $cls = $e.Current.ClassName
                $name = $e.Current.Name
                $type = $e.Current.ControlType.ProgrammaticName
                [void]$parsed.Add([pscustomobject]@{
                    left = [int]$rect.Left; right = [int]$rect.Right; top = [int]$rect.Top; bottom = [int]$rect.Bottom
                    id = $id; cls = $cls; name = $name; type = $type
                })
            } catch { }
        }
        # Mesma regra do probe: bandeja por marcador forte (SystemTrayIcon/TrayNotifyWnd), fraco ou
        # primeiro botao na regiao direita (>= 80% da largura da barra).
        $trayCandidates = @($parsed | Where-Object {
            ($_.id -eq 'SystemTrayIcon') -or ($_.cls -eq 'TrayNotifyWnd') -or ($_.cls -like 'SystemTray.*') -or ($_.id -eq 'NotifyItemIcon')
        })
        if ($trayCandidates.Count -gt 0 -and $null -eq $trayLeft) {
            $trayLeft = ($trayCandidates | Measure-Object -Property left -Minimum).Minimum
        }
        if ($null -eq $trayLeft) {
            # Bandeja ausente: usa a borda esquerda do TrayNotifyWnd se existir; senao desiste.
            $trayLeft = $null
        }
        if ($null -ne $trayLeft) {
            $buttons = @($parsed | Where-Object {
                ($_.type -eq 'ControlType.Button') -and
                ($_.right -le $trayLeft) -and
                ($_.left -lt $trayLeft) -and
                ($_.id -ne 'StartButton') -and
                ($_.name -ne 'StartButton') -and
                ($_.id -ne 'WidgetsButton') -and
                ($_.name -ne 'WidgetsButton') -and
                ($_.name -ne 'Widgets') -and
                ($_.cls -notin @('MonitorDeBarra.Strip', 'MonitorDeBarra.Tip'))
            })
            if ($buttons.Count -gt 0) {
                $buttonsRight = ($buttons | Measure-Object -Property right -Maximum).Maximum
            }
        }
    }
} catch {
    $buttonsRight = $null
}

# overlaps_batteryhub: alguma janela do BatteryHub (classe ou titulo com "battery") cruza a faixa.
$overlapsBatteryhub = $false
if ($found -and $null -ne $stripRect) {
    $all = New-Object System.Collections.ArrayList
    if ($taskbarFound) { foreach ($h in $children) { [void]$all.Add($h) } }
    foreach ($h in [InspectNative]::Tops()) { [void]$all.Add($h) }
    foreach ($h in ($all | Select-Object -Unique)) {
        if ($h -eq $strip) { continue }
        if (-not [InspectNative]::IsWindowVisible($h)) { continue }
        $cls = [InspectNative]::ClassOf($h)
        $title = [InspectNative]::TitleOf($h)
        if (($cls -notmatch 'battery') -and ($title -notmatch 'battery')) { continue }
        $r = Get-RectMap $h
        if (Test-RectOverlap $stripRect $r) { $overlapsBatteryhub = $true; break }
    }
}

$result = [ordered]@{
    found = [bool]$found
    visible = [bool]$visible
    parent_ok = [bool]$parentOk
    rect = $stripRect
    tray_rect = $trayRect
    buttons_right = $buttonsRight
    overlaps_batteryhub = [bool]$overlapsBatteryhub
}
$result | ConvertTo-Json -Compress -Depth 4

if ($found -and $visible -and $parentOk) { exit 0 } else { exit 1 }
