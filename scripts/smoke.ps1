# Smoke test seguro do build release: usa dados falsos (MONITOR_DE_BARRA_FAKE=1) e
# pasta de config temporaria. Nunca abre UAC, nunca chama winget/SCM, nunca altera
# o registro real e nunca reinicia o Explorer.
#
# Uso: powershell -ExecutionPolicy Bypass -File scripts/smoke.ps1
# Requer build release (scripts/build.ps1) e nenhuma instancia do app em execucao.
# Sai com codigo 0 somente se todos os checks passarem.

param(
    [ValidateRange(3, 60)]
    [int]$StripTimeoutSeconds = 12,

    [ValidateRange(3, 60)]
    [int]$PanelTimeoutSeconds = 20
)

$ErrorActionPreference = 'Stop'

Add-Type @'
using System;
using System.Runtime.InteropServices;

public static class MonitorSmokeNative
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
$uiExe = Join-Path $releaseDir 'monitor-de-barra-ui.exe'
$inspectScript = Join-Path $root 'scripts\inspect-taskbar.ps1'

$coreProcessName = 'monitor-de-barra'
$uiProcessName = 'monitor-de-barra-ui'
$controlClass = 'MonitorDeBarra.Control'
$wmClose = 0x0010
$mb = 1MB

$checks = New-Object System.Collections.Generic.List[object]
$fatal = $null
$core = $null
$corePid = $null
$uiProcessesToClean = New-Object System.Collections.Generic.List[int]
$tempDir = $null
$previousFake = $env:MONITOR_DE_BARRA_FAKE
$previousConfigDir = $env:MONITOR_DE_BARRA_CONFIG_DIR

function Add-Check([string]$name, [bool]$ok, [string]$detail) {
    $checks.Add([pscustomobject]@{ Name = $name; Ok = $ok; Detail = $detail })
    if ($ok) {
        Write-Host ("[PASS] {0} - {1}" -f $name, $detail) -ForegroundColor Green
    } else {
        Write-Host ("[FAIL] {0} - {1}" -f $name, $detail) -ForegroundColor Red
    }
}

function Get-UiProcesses {
    @(Get-Process -Name $uiProcessName -ErrorAction SilentlyContinue)
}

function Get-CoreAlive {
    if (-not $corePid) { return $false }
    return [bool](Get-Process -Id $corePid -ErrorAction SilentlyContinue)
}

function Get-CorePrivateMb {
    $proc = Get-Process -Id $corePid -ErrorAction SilentlyContinue
    if (-not $proc) { return $null }
    $proc.Refresh()
    return [math]::Round($proc.PrivateMemorySize64 / $mb, 3)
}

function Wait-ControlWindow([double]$timeoutSeconds) {
    $deadline = [DateTime]::UtcNow.AddSeconds($timeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        $hwnd = [MonitorSmokeNative]::FindWindowW($controlClass, [IntPtr]::Zero)
        if ($hwnd -ne [IntPtr]::Zero) { return $hwnd }
        Start-Sleep -Milliseconds 100
    }
    return [IntPtr]::Zero
}

function Wait-UiWindow([double]$timeoutSeconds) {
    $deadline = [DateTime]::UtcNow.AddSeconds($timeoutSeconds)
    while ([DateTime]::UtcNow -lt $deadline) {
        foreach ($candidate in (Get-UiProcesses)) {
            $handle = $candidate.MainWindowHandle
            if ($handle -ne [IntPtr]::Zero -and [MonitorSmokeNative]::IsWindowVisible($handle)) {
                return $candidate
            }
        }
        Start-Sleep -Milliseconds 40
    }
    return $null
}

function Wait-UiGone([int[]]$pids, [double]$timeoutSeconds) {
    $watch = [System.Diagnostics.Stopwatch]::StartNew()
    while ($watch.Elapsed.TotalSeconds -lt $timeoutSeconds) {
        $alive = 0
        foreach ($id in $pids) {
            if (Get-Process -Id $id -ErrorAction SilentlyContinue) { $alive++ }
        }
        if ($alive -eq 0) { return $watch.Elapsed.TotalMilliseconds }
        Start-Sleep -Milliseconds 15
    }
    return -1.0
}

function Close-Panel([System.Diagnostics.Process]$ui) {
    $closed = $false
    try { $closed = $ui.CloseMainWindow() } catch { $closed = $false }
    if (-not $closed) {
        $ui.Refresh()
        $hwnd = $ui.MainWindowHandle
        if ($hwnd -ne [IntPtr]::Zero) {
            $closed = [MonitorSmokeNative]::PostMessageW($hwnd, $wmClose, [IntPtr]::Zero, [IntPtr]::Zero)
        }
    }
    return [bool]$closed
}

function Invoke-OpenPanel([string]$label) {
    $trigger = Start-Process -FilePath $coreExe -WorkingDirectory $releaseDir -PassThru
    $ui = Wait-UiWindow $PanelTimeoutSeconds
    if (-not $trigger.HasExited) { $null = $trigger.WaitForExit(3000) }
    if (-not $trigger.HasExited) { try { $trigger.Kill() } catch { } }
    if ($null -eq $ui) {
        Add-Check "$label - painel abriu" $false "nenhum $uiProcessName com janela visivel em $PanelTimeoutSeconds s"
        return $null
    }
    $ui.Refresh()
    $uiProcessesToClean.Add($ui.Id)
    Add-Check "$label - painel abriu" $true ("pid={0} hwnd=0x{1:X}" -f $ui.Id, [int64]$ui.MainWindowHandle)
    $allUi = Get-UiProcesses
    Add-Check "$label - um unico processo de painel" ($allUi.Count -eq 1) ("processos {0}={1}" -f $uiProcessName, $allUi.Count)
    return $ui
}

function Invoke-Inspect([double]$timeoutSeconds) {
    $deadline = [DateTime]::UtcNow.AddSeconds($timeoutSeconds)
    $lastOutput = ''
    $lastCode = -1
    while ($true) {
        $previous = $ErrorActionPreference
        $ErrorActionPreference = 'Continue'
        try {
            $output = & powershell -NoProfile -ExecutionPolicy Bypass -File $inspectScript 2>&1
            $lastCode = $LASTEXITCODE
        } finally {
            $ErrorActionPreference = $previous
        }
        $lastOutput = (@($output) | ForEach-Object { $_.ToString() }) -join "`n"
        if ($lastCode -eq 0) {
            return [pscustomobject]@{ ExitCode = $lastCode; Json = $lastOutput }
        }
        if ([DateTime]::UtcNow -ge $deadline) { break }
        Start-Sleep -Milliseconds 400
    }
    return [pscustomobject]@{ ExitCode = $lastCode; Json = $lastOutput }
}

try {
    foreach ($exe in @($coreExe, $uiExe, $inspectScript)) {
        if (-not (Test-Path -LiteralPath $exe -PathType Leaf)) {
            throw "arquivo obrigatorio ausente: $exe (rode scripts/build.ps1)"
        }
    }
    if (Get-Process -Name $coreProcessName -ErrorAction SilentlyContinue) {
        throw "ja existe $coreProcessName em execucao; feche-o antes do smoke"
    }
    if ((Get-UiProcesses).Count -gt 0) {
        throw "ja existe $uiProcessName em execucao; feche-o antes do smoke"
    }

    $tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("mdb-smoke-" + [guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Force -Path $tempDir | Out-Null
    $env:MONITOR_DE_BARRA_FAKE = '1'
    $env:MONITOR_DE_BARRA_CONFIG_DIR = $tempDir
    Write-Host "Smoke: FAKE=1, config temporaria em $tempDir"

    # 1) Inicio --hidden.
    $core = Start-Process -FilePath $coreExe -ArgumentList '--hidden' -WorkingDirectory $releaseDir -PassThru
    $corePid = $core.Id
    $control = Wait-ControlWindow 6
    if ($control -eq [IntPtr]::Zero) {
        throw "janela de controle $controlClass nao apareceu em 6 s"
    }
    Start-Sleep -Milliseconds 500
    $coreAfterStart = Get-CorePrivateMb
    Add-Check 'inicio --hidden' (Get-CoreAlive) ("pid={0} privados={1} MB" -f $corePid, $coreAfterStart)

    # 2) Faixa visivel como filha de Shell_TrayWnd em modo fake.
    $inspect = Invoke-Inspect $StripTimeoutSeconds
    if ($inspect.ExitCode -eq 0) {
        try {
            $strip = $inspect.Json | ConvertFrom-Json
            $stripOk = ($strip.found -eq $true) -and ($strip.visible -eq $true) -and ($strip.parent_ok -eq $true)
        } catch {
            $stripOk = $false
            $strip = $null
        }
        $rectText = if ($strip -and $strip.rect) { "rect=$($strip.rect.left),$($strip.rect.top)..$($strip.rect.right),$($strip.rect.bottom)" } else { 'rect=?' }
        Add-Check 'faixa filha de Shell_TrayWnd (inspect-taskbar.ps1)' $stripOk ("exit=0 {0} overlaps_batteryhub={1}" -f $rectText, $strip.overlaps_batteryhub)
    } else {
        Add-Check 'faixa filha de Shell_TrayWnd (inspect-taskbar.ps1)' $false ("exit={0} saida={1}" -f $inspect.ExitCode, $inspect.Json)
    }

    # 3) Nenhum processo de painel em repouso.
    Start-Sleep -Milliseconds 400
    $idleUi = (Get-UiProcesses).Count
    Add-Check 'zero monitor-de-barra-ui.exe em repouso' ($idleUi -eq 0) ("processos=$idleUi")

    # 4) Abrir o painel pela segunda instancia e fechar via CloseMainWindow/WM_CLOSE.
    $beforeOpenMb = Get-CorePrivateMb
    $ui1 = Invoke-OpenPanel 'abertura 1'
    if ($ui1) {
        $ui1Pid = $ui1.Id
        $closed = Close-Panel $ui1
        $goneMs = Wait-UiGone @($ui1Pid) 3.0
        $leftUi = (Get-UiProcesses).Count
        Add-Check 'fechar painel: UI some em <= 3 s' (($goneMs -ge 0) -and ($goneMs -le 3000)) ("fechar={0} sumiu_em={1} ms" -f $closed, [math]::Round($goneMs, 1))
        Add-Check 'fechar painel: nenhum UI remanescente' ($leftUi -eq 0) ("processos=$leftUi")
        Add-Check 'fechar painel: nucleo continua vivo' (Get-CoreAlive) ("pid=$corePid")
        Start-Sleep -Milliseconds 500
        $afterCloseMb = Get-CorePrivateMb
        $closeMemoryOk = ($afterCloseMb -ne $null) -and ($beforeOpenMb -ne $null) -and ($afterCloseMb -le ($beforeOpenMb + 2.0))
        Add-Check 'fechar painel: nucleo de volta ao patamar (delta <= 2 MB)' $closeMemoryOk ("antes={0} MB depois={1} MB" -f $beforeOpenMb, $afterCloseMb)
    } else {
        Add-Check 'fechar painel: UI some em <= 3 s' $false 'painel nao abriu'
        Add-Check 'fechar painel: nenhum UI remanescente' $false 'painel nao abriu'
        Add-Check 'fechar painel: nucleo continua vivo' $false 'painel nao abriu'
        Add-Check 'fechar painel: nucleo de volta ao patamar (delta <= 2 MB)' $false 'painel nao abriu'
    }

    # 5) Matar o principal com o painel aberto: o job object leva a UI junto.
    $ui2 = Invoke-OpenPanel 'abertura 2'
    if ($ui2) {
        $ui2Pid = $ui2.Id
        Stop-Process -Id $corePid -Force
        $coreGone = $false
        $deadline = [DateTime]::UtcNow.AddSeconds(3)
        while ([DateTime]::UtcNow -lt $deadline) {
            if (-not (Get-Process -Id $corePid -ErrorAction SilentlyContinue)) { $coreGone = $true; break }
            Start-Sleep -Milliseconds 20
        }
        $uiGoneMs = Wait-UiGone @($ui2Pid) 3.0
        $leftUi = (Get-UiProcesses).Count
        Add-Check 'matar principal: nucleo encerrado' $coreGone ("pid=$corePid")
        Add-Check 'matar principal: UI some em <= 3 s (job object)' (($uiGoneMs -ge 0) -and ($uiGoneMs -le 3000)) ("sumiu_em={0} ms" -f [math]::Round($uiGoneMs, 1))
        $orphanCheck = ($leftUi -eq 0) -and (-not (Get-Process -Name $coreProcessName -ErrorAction SilentlyContinue))
        Add-Check 'matar principal: nenhum processo orfao' $orphanCheck ("ui=$leftUi nucleo={0}" -f ([bool](Get-Process -Name $coreProcessName -ErrorAction SilentlyContinue)))
        $core = $null
        $corePid = $null
    } else {
        Add-Check 'matar principal: nucleo encerrado' $false 'painel nao abriu'
        Add-Check 'matar principal: UI some em <= 3 s (job object)' $false 'painel nao abriu'
        Add-Check 'matar principal: nenhum processo orfao' $false 'painel nao abriu'
    }

    # 6) Reiniciar, abrir o painel e fechar o principal graciosamente (WM_CLOSE).
    $core = Start-Process -FilePath $coreExe -ArgumentList '--hidden' -WorkingDirectory $releaseDir -PassThru
    $corePid = $core.Id
    $control = Wait-ControlWindow 6
    if ($control -eq [IntPtr]::Zero) {
        throw "janela de controle nao apareceu no reinicio"
    }
    Start-Sleep -Milliseconds 500
    Add-Check 'reinicio --hidden' (Get-CoreAlive) ("pid=$corePid")
    $ui3 = Invoke-OpenPanel 'abertura 3 (reinicio)'
    if ($ui3) {
        $ui3Pid = $ui3.Id
        $posted = [MonitorSmokeNative]::PostMessageW($control, $wmClose, [IntPtr]::Zero, [IntPtr]::Zero)
        $exitWatch = [System.Diagnostics.Stopwatch]::StartNew()
        $exited = $false
        while ($exitWatch.Elapsed.TotalSeconds -lt 5.0) {
            if (-not (Get-Process -Id $corePid -ErrorAction SilentlyContinue)) { $exited = $true; break }
            Start-Sleep -Milliseconds 30
        }
        $uiGoneMs = Wait-UiGone @($ui3Pid) 3.0
        $leftover = (Get-UiProcesses).Count + @(Get-Process -Name $coreProcessName -ErrorAction SilentlyContinue).Count
        Add-Check 'fechar principal graciosamente (WM_CLOSE)' ($exited -and ($posted -eq $true)) ("postado={0} saiu={1} em {2} ms" -f $posted, $exited, [math]::Round($exitWatch.Elapsed.TotalMilliseconds, 1))
        Add-Check 'fechar principal graciosamente: UI some em <= 3 s' (($uiGoneMs -ge 0) -and ($uiGoneMs -le 3000)) ("sumiu_em={0} ms" -f [math]::Round($uiGoneMs, 1))
        Add-Check 'fechar principal graciosamente: sem processos remanescentes' ($leftover -eq 0) ("restantes=$leftover")
        $core = $null
        $corePid = $null
    } else {
        Add-Check 'fechar principal graciosamente (WM_CLOSE)' $false 'painel nao abriu'
        Add-Check 'fechar principal graciosamente: UI some em <= 3 s' $false 'painel nao abriu'
        Add-Check 'fechar principal graciosamente: sem processos remanescentes' $false 'painel nao abriu'
    }
}
catch {
    $fatal = $_.Exception.Message
    Add-Check 'execucao do smoke' $false $fatal
}
finally {
    if ($corePid) {
        $proc = Get-Process -Id $corePid -ErrorAction SilentlyContinue
        if ($proc) {
            $control = [MonitorSmokeNative]::FindWindowW($controlClass, [IntPtr]::Zero)
            if ($control -ne [IntPtr]::Zero) {
                [MonitorSmokeNative]::PostMessageW($control, $wmClose, [IntPtr]::Zero, [IntPtr]::Zero) | Out-Null
                $null = $proc.WaitForExit(2000)
            }
            if (-not $proc.HasExited) { try { $proc.Kill() } catch { } }
        }
    }
    foreach ($id in $uiProcessesToClean) {
        $uiProc = Get-Process -Id $id -ErrorAction SilentlyContinue
        if ($uiProc) { try { $uiProc.Kill() } catch { } }
    }
    # Limpeza final: qualquer UI remanescente (o smoke so roda com zero no inicio).
    Get-UiProcesses | ForEach-Object { try { $_.Kill() } catch { } }
    Start-Sleep -Milliseconds 200
    if ($tempDir -and (Test-Path -LiteralPath $tempDir)) {
        try { Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction Stop } catch {
            Start-Sleep -Milliseconds 300
            try { Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue } catch { }
        }
    }
    $env:MONITOR_DE_BARRA_FAKE = $previousFake
    $env:MONITOR_DE_BARRA_CONFIG_DIR = $previousConfigDir
}

$failed = @($checks | Where-Object { -not $_.Ok })
$passed = @($checks | Where-Object { $_.Ok })
Write-Host ""
Write-Host ("SMOKE SUMMARY: {0} passed, {1} failed, {2} total" -f $passed.Count, $failed.Count, $checks.Count)
if ($failed.Count -gt 0) {
    foreach ($item in $failed) { Write-Host ("  [FAIL] {0} - {1}" -f $item.Name, $item.Detail) -ForegroundColor Red }
    Write-Host 'SMOKE RESULT: FAIL' -ForegroundColor Red
    exit 1
}
Write-Host 'SMOKE RESULT: PASS' -ForegroundColor Green
exit 0
