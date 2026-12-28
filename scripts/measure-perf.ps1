# Mede o consumo do processo principal e do painel GPUI em release.
# Devolve um unico objeto JSON no stdout. Requer build release em target\release e
# nenhuma instancia anterior do Monitor de Barra em execucao.
#
# Uso: powershell -ExecutionPolicy Bypass -File scripts/measure-perf.ps1 [-Seconds 20] [-OpenAttempts 5] [-Fake] [-ConfigDir <pasta>]
#   -Fake       usa MONITOR_DE_BARRA_FAKE=1 (provedores falsos, sem rede)
#   -ConfigDir  usa uma pasta de configuracao isolada via MONITOR_DE_BARRA_CONFIG_DIR
# Sem -ConfigDir, vale o ambiente atual (por padrao %LOCALAPPDATA%\MonitorDeBarra).

param(
    [ValidateRange(4, 600)]
    [int]$Seconds = 20,

    [ValidateRange(1, 50)]
    [int]$OpenAttempts = 5,

    [switch]$Fake,

    [string]$ConfigDir = ''
)

$ErrorActionPreference = 'Stop'

Add-Type @'
using System;
using System.Runtime.InteropServices;

public static class MonitorPerfNative
{
    [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "FindWindowW", ExactSpelling = true, SetLastError = true)]
    public static extern IntPtr FindWindowW(string lpClassName, IntPtr lpWindowName);

    [DllImport("user32.dll", EntryPoint = "PostMessageW", ExactSpelling = true, SetLastError = true)]
    public static extern bool PostMessageW(IntPtr hWnd, uint msg, IntPtr wParam, IntPtr lParam);

    [DllImport("user32.dll", EntryPoint = "IsWindowVisible", ExactSpelling = true)]
    public static extern bool IsWindowVisible(IntPtr hWnd);
}
'@

$root = Split-Path -Parent $PSScriptRoot
$releaseDir = Join-Path $root 'target\release'
$coreExe = Join-Path $releaseDir 'monitor-de-barra.exe'
$uiProcessName = 'monitor-de-barra-ui'
$coreProcessName = 'monitor-de-barra'
$controlClass = 'MonitorDeBarra.Control'
$wmClose = 0x0010
$mb = 1MB

if (-not (Test-Path -LiteralPath $coreExe)) {
    throw "Executável não encontrado: $coreExe. Rode cargo build --release -p monitor-de-barra -p monitor-de-barra-ui."
}
if (Get-Process -Name $coreProcessName -ErrorAction SilentlyContinue) {
    throw "Já existe monitor-de-barra.exe em execução. Feche-o antes de medir."
}

function Get-UiProcesses {
    @(Get-Process -Name $uiProcessName -ErrorAction SilentlyContinue)
}

function Get-Mean([System.Collections.Generic.List[double]] $values) {
    if ($values.Count -eq 0) { return 0.0 }
    $sum = 0.0
    foreach ($value in $values) { $sum += $value }
    return $sum / $values.Count
}

function Get-RefreshRateHz {
    try {
        $adapter = Get-CimInstance -ClassName Win32_VideoController -ErrorAction Stop |
            Where-Object { $_.CurrentRefreshRate -gt 0 } |
            Sort-Object -Property CurrentRefreshRate -Descending |
            Select-Object -First 1
        if ($adapter) { return [int]$adapter.CurrentRefreshRate }
    } catch {
        return $null
    }
    return $null
}

$previousFake = $env:MONITOR_DE_BARRA_FAKE
$previousConfigDir = $env:MONITOR_DE_BARRA_CONFIG_DIR
if ($Fake) { $env:MONITOR_DE_BARRA_FAKE = '1' }
if ($ConfigDir) {
    $resolvedConfigDir = [System.IO.Path]::GetFullPath($ConfigDir)
    New-Item -ItemType Directory -Force -Path $resolvedConfigDir | Out-Null
    $env:MONITOR_DE_BARRA_CONFIG_DIR = $resolvedConfigDir
}

$script:corePid = $null
$result = [ordered]@{}

try {
    $core = Start-Process -FilePath $coreExe -ArgumentList '--hidden' -WorkingDirectory $releaseDir -PassThru
    $script:corePid = $core.Id
    Start-Sleep -Milliseconds 1500
    $core.Refresh()
    if ($core.HasExited) { throw 'O processo principal saiu durante a inicialização.' }

    # 1) Núcleo em repouso, sem painel.
    $corePrivate = New-Object 'System.Collections.Generic.List[double]'
    $coreWorkingSet = New-Object 'System.Collections.Generic.List[double]'
    $corePrivatePeak = 0.0
    $coreWorkingSetPeak = 0.0
    $uiProcessesIdleMax = 0
    $coreCpuStart = $core.TotalProcessorTime.TotalSeconds
    $idleWatch = [System.Diagnostics.Stopwatch]::StartNew()
    while ($idleWatch.Elapsed.TotalSeconds -lt $Seconds) {
        Start-Sleep -Milliseconds 500
        $core.Refresh()
        $privateSample = $core.PrivateMemorySize64 / $mb
        $workingSetSample = $core.WorkingSet64 / $mb
        $corePrivate.Add($privateSample)
        $coreWorkingSet.Add($workingSetSample)
        if ($privateSample -gt $corePrivatePeak) { $corePrivatePeak = $privateSample }
        if ($workingSetSample -gt $coreWorkingSetPeak) { $coreWorkingSetPeak = $workingSetSample }
        $idleUi = (Get-UiProcesses).Count
        if ($idleUi -gt $uiProcessesIdleMax) { $uiProcessesIdleMax = $idleUi }
    }
    $coreCpuEnd = $core.TotalProcessorTime.TotalSeconds
    $idleElapsed = $idleWatch.Elapsed.TotalSeconds
    $result.core_private_mb_idle = [math]::Round((Get-Mean $corePrivate), 3)
    $result.core_working_set_mb_idle = [math]::Round((Get-Mean $coreWorkingSet), 3)
    $result.core_private_mb_idle_peak = [math]::Round($corePrivatePeak, 3)
    $result.core_working_set_mb_idle_peak = [math]::Round($coreWorkingSetPeak, 3)
    $result.core_cpu_percent_idle = [math]::Round((($coreCpuEnd - $coreCpuStart) / $idleElapsed) * 100.0, 4)
    $result.ui_processes_idle = $uiProcessesIdleMax

    # 2) Abertura, painel ocioso e fechamento.
    $openTimes = New-Object 'System.Collections.Generic.List[double]'
    $closeTimes = New-Object 'System.Collections.Generic.List[double]'
    $uiPrivate = 0.0
    $uiWorkingSet = 0.0
    $uiPrivatePeak = 0.0
    $uiWorkingSetPeak = 0.0
    $uiCpuPercent = 0.0
    $uiOpenIdleSeconds = [math]::Min(5.0, [math]::Max(2.0, $Seconds / 4.0))

    for ($attempt = 1; $attempt -le $OpenAttempts; $attempt++) {
        Start-Sleep -Milliseconds 250
        if ((Get-UiProcesses).Count -ne 0) {
            throw "Há $uiProcessName em execução antes da tentativa $attempt."
        }
        $knownUiPids = @(Get-UiProcesses | ForEach-Object { $_.Id })

        $openWatch = [System.Diagnostics.Stopwatch]::StartNew()
        $trigger = Start-Process -FilePath $coreExe -WorkingDirectory $releaseDir -PassThru
        $deadline = [DateTime]::UtcNow.AddSeconds(10)
        $uiProc = $null
        $uiHwnd = [IntPtr]::Zero
        while ([DateTime]::UtcNow -lt $deadline) {
            $candidate = Get-Process -Name $uiProcessName -ErrorAction SilentlyContinue |
                Where-Object { $knownUiPids -notcontains $_.Id } |
                Select-Object -First 1
            if ($candidate) {
                $handle = $candidate.MainWindowHandle
                if ($handle -ne [IntPtr]::Zero -and [MonitorPerfNative]::IsWindowVisible($handle)) {
                    $uiProc = $candidate
                    $uiHwnd = $handle
                    break
                }
            }
            Start-Sleep -Milliseconds 5
        }
        $openWatch.Stop()
        if (-not $uiProc) {
            throw "O painel não abriu na tentativa $attempt."
        }
        $openTimes.Add([math]::Round($openWatch.Elapsed.TotalMilliseconds, 1))

        if (-not $trigger.HasExited) { $null = $trigger.WaitForExit(2000) }
        if (-not $trigger.HasExited) { $trigger.Kill() }

        if ($attempt -eq 1) {
            # Deixa o primeiro quadro e o handshake assentarem antes de medir o painel ocioso.
            Start-Sleep -Milliseconds 1000
            $uiPrivateSamples = New-Object 'System.Collections.Generic.List[double]'
            $uiWorkingSetSamples = New-Object 'System.Collections.Generic.List[double]'
            $uiCpuStart = (Get-Process -Id $uiProc.Id).TotalProcessorTime.TotalSeconds
            $uiWatch = [System.Diagnostics.Stopwatch]::StartNew()
            while ($uiWatch.Elapsed.TotalSeconds -lt $uiOpenIdleSeconds) {
                Start-Sleep -Milliseconds 500
                $currentUi = Get-Process -Id $uiProc.Id
                $uiPrivateSample = $currentUi.PrivateMemorySize64 / $mb
                $uiWorkingSetSample = $currentUi.WorkingSet64 / $mb
                $uiPrivateSamples.Add($uiPrivateSample)
                $uiWorkingSetSamples.Add($uiWorkingSetSample)
                if ($uiPrivateSample -gt $uiPrivatePeak) { $uiPrivatePeak = $uiPrivateSample }
                if ($uiWorkingSetSample -gt $uiWorkingSetPeak) { $uiWorkingSetPeak = $uiWorkingSetSample }
            }
            $uiCpuEnd = (Get-Process -Id $uiProc.Id).TotalProcessorTime.TotalSeconds
            $uiElapsed = $uiWatch.Elapsed.TotalSeconds
            $uiPrivate = [math]::Round((Get-Mean $uiPrivateSamples), 3)
            $uiWorkingSet = [math]::Round((Get-Mean $uiWorkingSetSamples), 3)
            $uiCpuPercent = [math]::Round((($uiCpuEnd - $uiCpuStart) / $uiElapsed) * 100.0, 4)
        }

        # 3) Fechar a última janela do painel e medir até o processo sumir.
        $uiProc.Refresh()
        $closeHandle = $uiProc.MainWindowHandle
        if ($closeHandle -eq [IntPtr]::Zero) { $closeHandle = $uiHwnd }
        $uiPid = $uiProc.Id
        $closeWatch = [System.Diagnostics.Stopwatch]::StartNew()
        $posted = [MonitorPerfNative]::PostMessageW($closeHandle, $wmClose, [IntPtr]::Zero, [IntPtr]::Zero)
        if (-not $posted) {
            throw "Falha ao enviar WM_CLOSE ao painel na tentativa $attempt."
        }
        $closeDeadline = [DateTime]::UtcNow.AddSeconds(5)
        while ([DateTime]::UtcNow -lt $closeDeadline) {
            if (-not (Get-Process -Id $uiPid -ErrorAction SilentlyContinue)) { break }
            Start-Sleep -Milliseconds 5
        }
        $closeWatch.Stop()
        $leftover = Get-Process -Id $uiPid -ErrorAction SilentlyContinue
        if ($leftover) {
            $leftover.Kill()
            $closeTimes.Add(5000.0)
        } else {
            $closeTimes.Add([math]::Round($closeWatch.Elapsed.TotalMilliseconds, 1))
        }
        Start-Sleep -Milliseconds 100

        $core.Refresh()
        if ($core.HasExited) {
            throw "O processo principal morreu depois de fechar o painel na tentativa $attempt."
        }
    }

    Start-Sleep -Milliseconds 500
    $afterPrivate = New-Object 'System.Collections.Generic.List[double]'
    for ($sample = 0; $sample -lt 3; $sample++) {
        Start-Sleep -Milliseconds 200
        $core.Refresh()
        $afterPrivate.Add($core.PrivateMemorySize64 / $mb)
    }

    $sortedOpen = @($openTimes.ToArray() | Sort-Object)
    $p95Index = [math]::Ceiling(0.95 * $sortedOpen.Count) - 1
    if ($p95Index -lt 0) { $p95Index = 0 }

    $result.panel_open_ms = @($openTimes.ToArray())
    $result.panel_open_p95_ms = [math]::Round($sortedOpen[$p95Index], 1)
    $result.ui_private_mb_open = $uiPrivate
    $result.ui_working_set_mb_open = $uiWorkingSet
    $result.ui_private_mb_open_peak = [math]::Round($uiPrivatePeak, 3)
    $result.ui_working_set_mb_open_peak = [math]::Round($uiWorkingSetPeak, 3)
    $result.ui_cpu_percent_open_idle = $uiCpuPercent
    $result.panel_close_ms_max = [math]::Round(($closeTimes | Measure-Object -Maximum).Maximum, 1)
    $result.ui_processes_after_close = (Get-UiProcesses).Count
    $result.core_private_mb_after_close = [math]::Round((Get-Mean $afterPrivate), 3)
    $refreshHz = Get-RefreshRateHz
    $result.monitor_refresh_hz = $refreshHz
    if ($refreshHz -and $refreshHz -gt 0) {
        $result.ui_cpu_percent_open_idle_60hz = [math]::Round($uiCpuPercent * 60.0 / $refreshHz, 4)
    } else {
        $result.ui_cpu_percent_open_idle_60hz = $null
    }
    $result.fake_mode = ($env:MONITOR_DE_BARRA_FAKE -eq '1')
    $result.config_dir = $env:MONITOR_DE_BARRA_CONFIG_DIR
    $result.captured_at = (Get-Date).ToString('o')
}
finally {
    if ($script:corePid) {
        $core = Get-Process -Id $script:corePid -ErrorAction SilentlyContinue
        if ($core) {
            $control = [MonitorPerfNative]::FindWindowW($controlClass, [IntPtr]::Zero)
            if ($control -ne [IntPtr]::Zero) {
                [MonitorPerfNative]::PostMessageW($control, $wmClose, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
                $null = $core.WaitForExit(3000)
            }
            if (-not $core.HasExited) {
                try { $core.Kill() } catch { }
            }
        }
    }
    Get-UiProcesses | ForEach-Object {
        try { $_.Kill() } catch { }
    }
    $env:MONITOR_DE_BARRA_FAKE = $previousFake
    $env:MONITOR_DE_BARRA_CONFIG_DIR = $previousConfigDir
}

$result | ConvertTo-Json -Depth 4
