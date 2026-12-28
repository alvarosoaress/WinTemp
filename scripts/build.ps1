# Build oficial do Monitor de Barra: confere fxc.exe, roda fmt, clippy, testes e
# compila o workspace em release. Para no primeiro passo que falhar.
#
# Uso: powershell -ExecutionPolicy Bypass -File scripts/build.ps1
# Se fxc.exe nao estiver no PATH, o script procura no Windows Kits 10 (x64) e
# exporta GPUI_FXC_PATH para os processos do cargo. Para apontar manualmente:
#   $env:GPUI_FXC_PATH = 'C:\caminho\para\fxc.exe'

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

function Write-Step([string]$message) {
    Write-Host ""
    Write-Host "==> $message"
}

function Find-Fxc {
    if ($env:GPUI_FXC_PATH) {
        if (Test-Path -LiteralPath $env:GPUI_FXC_PATH -PathType Leaf) {
            return $env:GPUI_FXC_PATH
        }
        throw "GPUI_FXC_PATH aponta para um arquivo inexistente: $env:GPUI_FXC_PATH. Ajuste a variavel para o caminho completo do fxc.exe do Windows SDK."
    }

    $command = Get-Command fxc.exe -ErrorAction SilentlyContinue | Select-Object -First 1
    if ($command) { return $command.Source }

    $binRoots = New-Object System.Collections.Generic.List[string]
    if (${env:ProgramFiles(x86)}) {
        $binRoots.Add((Join-Path ${env:ProgramFiles(x86)} 'Windows Kits\10\bin'))
    }
    if ($env:ProgramFiles) {
        $binRoots.Add((Join-Path $env:ProgramFiles 'Windows Kits\10\bin'))
    }
    if ($env:WindowsSdkDir) {
        $binRoots.Add((Join-Path $env:WindowsSdkDir 'bin'))
    }

    $candidates = New-Object System.Collections.Generic.List[object]
    foreach ($binRoot in ($binRoots | Select-Object -Unique)) {
        if (-not (Test-Path -LiteralPath $binRoot)) { continue }
        foreach ($versionDir in (Get-ChildItem -LiteralPath $binRoot -Directory -ErrorAction SilentlyContinue)) {
            $fxc = Join-Path $versionDir.FullName 'x64\fxc.exe'
            if (Test-Path -LiteralPath $fxc -PathType Leaf) {
                $parsed = $null
                $sortKey = if ([version]::TryParse($versionDir.Name, [ref]$parsed)) { $parsed } else { [version]'0.0' }
                $candidates.Add([pscustomobject]@{ Path = $fxc; Version = $sortKey })
            }
        }
    }

    if ($candidates.Count -eq 0) {
        throw @"
fxc.exe nao encontrado no PATH nem no Windows Kits 10 (x64).
O build release do painel GPUI exige o Windows SDK com fxc.exe (Direct3D shader compiler).
Instale o Windows SDK ou defina GPUI_FXC_PATH com o caminho completo do fxc.exe, por exemplo:
  `$env:GPUI_FXC_PATH = 'C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64\fxc.exe'
Depois rode de novo: powershell -ExecutionPolicy Bypass -File scripts/build.ps1
"@
    }

    return ($candidates | Sort-Object -Property Version -Descending | Select-Object -First 1).Path
}

function Invoke-CargoStep([string]$label, [string[]]$arguments) {
    Write-Step $label
    & cargo @arguments
    if ($LASTEXITCODE -ne 0) {
        Write-Host "[FAIL] $label (exit code $LASTEXITCODE)" -ForegroundColor Red
        exit 1
    }
    Write-Host "[PASS] $label"
}

try {
    Write-Step 'Verificando fxc.exe (Windows SDK / GPUI_FXC_PATH)'
    $fxc = Find-Fxc
    if (-not $env:GPUI_FXC_PATH) {
        $env:GPUI_FXC_PATH = $fxc
    }
    Write-Host "[PASS] fxc.exe: $fxc"
    Write-Host "     GPUI_FXC_PATH=$env:GPUI_FXC_PATH"

    Invoke-CargoStep 'cargo fmt --all -- --check' @('fmt', '--all', '--', '--check')
    Invoke-CargoStep 'cargo clippy --workspace --all-targets -- -D warnings' @('clippy', '--workspace', '--all-targets', '--', '-D', 'warnings')
    Invoke-CargoStep 'cargo test --workspace' @('test', '--workspace')
    Invoke-CargoStep 'cargo build --release --workspace' @('build', '--release', '--workspace')

    Write-Host ""
    Write-Host 'BUILD PASS: fmt, clippy, testes e release concluidos.'
    foreach ($exe in @('monitor-de-barra.exe', 'monitor-de-barra-ui.exe', 'monitor-cputemp.exe')) {
        $path = Join-Path $root "target\release\$exe"
        if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
            Write-Host "[FAIL] executavel ausente: $path" -ForegroundColor Red
            exit 1
        }
        Write-Host ("  {0}  {1:N0} bytes" -f $exe, (Get-Item -LiteralPath $path).Length)
    }
    exit 0
}
catch {
    Write-Host "[FAIL] $($_.Exception.Message)" -ForegroundColor Red
    exit 1
}
