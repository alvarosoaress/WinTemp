# Monta o pacote portatil do Monitor de Barra:
#   dist\stage\  (conteudo extraido)
#   dist\monitor-de-barra-v<versao>-win-x64.zip
#
# Uso: powershell -ExecutionPolicy Bypass -File scripts/package.ps1
# Requer o build release (rode scripts/build.ps1 antes). O zip inclui os tres
# executaveis lado a lado, a pasta pawnio\, a pasta licenses\ (textos de licenca
# dos crates de terceiros; gere com scripts/collect-licenses.ps1 se preciso) e os
# documentos/licencas. A pasta dist\stage\ e mantida para inspecao.

$ErrorActionPreference = 'Stop'

Add-Type -AssemblyName System.IO.Compression
Add-Type -AssemblyName System.IO.Compression.FileSystem

$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root

function Fail([string]$message) {
    Write-Host "[FAIL] $message" -ForegroundColor Red
    exit 1
}

$appCargo = Get-Content -LiteralPath (Join-Path $root 'crates\app\Cargo.toml') -Raw
if ($appCargo -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    Fail 'nao foi possivel ler a versao em crates\app\Cargo.toml'
}
$version = $Matches[1]

$releaseDir = Join-Path $root 'target\release'
$distDir = Join-Path $root 'dist'
$stageDir = Join-Path $distDir 'stage'
$zipPath = Join-Path $distDir ("monitor-de-barra-v{0}-win-x64.zip" -f $version)

$required = @(
    @{ Stage = 'monitor-de-barra.exe'; Source = Join-Path $releaseDir 'monitor-de-barra.exe'; Kind = 'executavel release (Win32 nativo)' },
    @{ Stage = 'monitor-de-barra-ui.exe'; Source = Join-Path $releaseDir 'monitor-de-barra-ui.exe'; Kind = 'executavel release (painel GPUI)' },
    @{ Stage = 'monitor-cputemp.exe'; Source = Join-Path $releaseDir 'monitor-cputemp.exe'; Kind = 'executavel release (auxiliar de CPU)' },
    @{ Stage = 'pawnio\AMDFamily17.bin'; Source = Join-Path $root 'helper\pawnio\AMDFamily17.bin'; Kind = 'modulo PawnIO AMD' },
    @{ Stage = 'pawnio\IntelMSR.bin'; Source = Join-Path $root 'helper\pawnio\IntelMSR.bin'; Kind = 'modulo PawnIO Intel' },
    @{ Stage = 'pawnio\COPYING'; Source = Join-Path $root 'helper\pawnio\COPYING'; Kind = 'licenca LGPL-2.1 dos modulos' },
    @{ Stage = 'pawnio\NOTICE.md'; Source = Join-Path $root 'helper\pawnio\NOTICE.md'; Kind = 'aviso de origem dos modulos' },
    @{ Stage = 'README.md'; Source = Join-Path $root 'README.md'; Kind = 'documentacao' },
    @{ Stage = 'LICENSE'; Source = Join-Path $root 'LICENSE'; Kind = 'licenca MIT do codigo proprio' },
    @{ Stage = 'THIRD-PARTY-NOTICES.md'; Source = Join-Path $root 'THIRD-PARTY-NOTICES.md'; Kind = 'avisos de terceiros' },
    @{ Stage = 'docs\UNINSTALL.md'; Source = Join-Path $root 'docs\UNINSTALL.md'; Kind = 'remocao manual' },
    @{ Stage = 'docs\PRIVACY.md'; Source = Join-Path $root 'docs\PRIVACY.md'; Kind = 'privacidade' },
    @{ Stage = 'docs\ARCHITECTURE.md'; Source = Join-Path $root 'docs\ARCHITECTURE.md'; Kind = 'arquitetura' },
    @{ Stage = 'docs\TESTING.md'; Source = Join-Path $root 'docs\TESTING.md'; Kind = 'testes e pendencias' },
    @{ Stage = 'docs\PERF.md'; Source = Join-Path $root 'docs\PERF.md'; Kind = 'desempenho medido' },
    @{ Stage = 'docs\screenshots\strip.png'; Source = Join-Path $root 'docs\screenshots\strip.png'; Kind = 'captura real da faixa' },
    @{ Stage = 'docs\screenshots\panel-light.png'; Source = Join-Path $root 'docs\screenshots\panel-light.png'; Kind = 'captura do painel (tema claro)' },
    @{ Stage = 'docs\screenshots\panel-dark.png'; Source = Join-Path $root 'docs\screenshots\panel-dark.png'; Kind = 'captura do painel (tema escuro)' },
    @{ Stage = 'docs\screenshots\climate.png'; Source = Join-Path $root 'docs\screenshots\climate.png'; Kind = 'captura da aba Clima' },
    @{ Stage = 'docs\screenshots\system.png'; Source = Join-Path $root 'docs\screenshots\system.png'; Kind = 'captura da aba Sistema' }
)

# Licencas de terceiros: entradas obrigatorias + todo o restante de licenses\.
$requiredLicenseStages = [ordered]@{
    'licenses\INDEX.md' = 'indice de licencas de terceiros'
    'licenses\Apache-2.0.txt' = 'texto canonico Apache-2.0'
    'licenses\MIT.txt' = 'texto canonico MIT'
    'licenses\BSD-2-Clause.txt' = 'texto canonico BSD-2-Clause'
    'licenses\BSD-3-Clause.txt' = 'texto canonico BSD-3-Clause'
    'licenses\ISC.txt' = 'texto canonico ISC'
    'licenses\Zlib.txt' = 'texto canonico Zlib'
    'licenses\Unicode-3.0.txt' = 'texto canonico Unicode-3.0'
    'licenses\crates\gpui-0.3.0\LICENSE-APACHE' = 'licenca Apache-2.0 do GPUI'
    'licenses\crates\gpui_platform-0.3.0\LICENSE-APACHE' = 'licenca Apache-2.0 do gpui_platform'
}
foreach ($stage in $requiredLicenseStages.Keys) {
    $required += @{ Stage = $stage; Source = (Join-Path $root $stage); Kind = $requiredLicenseStages[$stage] }
}
$licensesRoot = Join-Path $root 'licenses'
if (Test-Path -LiteralPath $licensesRoot -PathType Container) {
    $already = @($required | ForEach-Object { $_.Stage })
    foreach ($file in (Get-ChildItem -LiteralPath $licensesRoot -Recurse -File | Sort-Object FullName)) {
        $relative = $file.FullName.Substring($licensesRoot.Length).TrimStart('\')
        $stage = 'licenses\' + $relative
        if ($already -notcontains $stage) {
            $required += @{ Stage = $stage; Source = $file.FullName; Kind = 'licenca de terceiro' }
        }
    }
}

Write-Host "==> Conferindo arquivos obrigatorios (versao $version)"
$missing = New-Object System.Collections.Generic.List[string]
foreach ($item in $required) {
    if (-not (Test-Path -LiteralPath $item.Source -PathType Leaf)) {
        $missing.Add("$($item.Stage) <- $($item.Source) ($($item.Kind))")
    }
}
if ($missing.Count -gt 0) {
    foreach ($line in $missing) { Write-Host "  ausente: $line" -ForegroundColor Red }
    Fail 'arquivos obrigatorios ausentes. Rode scripts/build.ps1 e confira README/LICENSE/THIRD-PARTY-NOTICES/docs.'
}

Write-Host '==> Preparando dist\stage'
if (Test-Path -LiteralPath $stageDir) {
    Remove-Item -LiteralPath $stageDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path (Join-Path $stageDir 'pawnio') | Out-Null
if (-not (Test-Path -LiteralPath $distDir)) {
    New-Item -ItemType Directory -Force -Path $distDir | Out-Null
}
if (Test-Path -LiteralPath $zipPath) {
    Remove-Item -LiteralPath $zipPath -Force
}

foreach ($item in $required) {
    $destination = Join-Path $stageDir $item.Stage
    $parent = Split-Path -Parent $destination
    if (-not (Test-Path -LiteralPath $parent)) {
        New-Item -ItemType Directory -Force -Path $parent | Out-Null
    }
    Copy-Item -LiteralPath $item.Source -Destination $destination -Force
}

Write-Host '==> Conferindo stage'
foreach ($item in $required) {
    $staged = Join-Path $stageDir $item.Stage
    if (-not (Test-Path -LiteralPath $staged -PathType Leaf)) {
        Fail "arquivo ausente no stage: $($item.Stage)"
    }
    if ((Get-Item -LiteralPath $staged).Length -le 0) {
        Fail "arquivo vazio no stage: $($item.Stage)"
    }
}
foreach ($exe in @('monitor-de-barra.exe', 'monitor-de-barra-ui.exe', 'monitor-cputemp.exe')) {
    $exePath = Join-Path $stageDir $exe
    $bytes = [System.IO.File]::ReadAllBytes($exePath)
    if ($bytes.Length -lt 2 -or $bytes[0] -ne 0x4D -or $bytes[1] -ne 0x5A) {
        Fail "$exe nao parece um executavel PE valido (MZ ausente)"
    }
}

Write-Host '==> Gerando zip'
# Cria as entradas manualmente com separador '/' (o CreateFromDirectory do .NET
# Framework no Windows PowerShell 5.1 grava '\' nos nomes).
$archive = [System.IO.Compression.ZipFile]::Open($zipPath, [System.IO.Compression.ZipArchiveMode]::Create)
try {
    foreach ($item in ($required | Sort-Object { $_.Stage.Replace('\', '/') })) {
        $staged = Join-Path $stageDir $item.Stage
        $entryName = $item.Stage.Replace('\', '/')
        [void][System.IO.Compression.ZipFileExtensions]::CreateEntryFromFile(
            $archive,
            $staged,
            $entryName,
            [System.IO.Compression.CompressionLevel]::Optimal)
    }
}
finally {
    $archive.Dispose()
}

Write-Host '==> Conferindo conteudo do zip'
$zip = [System.IO.Compression.ZipFile]::OpenRead($zipPath)
try {
    $entries = @($zip.Entries | Sort-Object -Property FullName)
    foreach ($entry in $entries) {
        if ($entry.FullName.StartsWith('licenses/')) { continue }
        Write-Host ("  {0,-40} {1,12:N0} bytes" -f $entry.FullName, $entry.Length)
    }
    $licenseEntries = @($entries | Where-Object { $_.FullName.StartsWith('licenses/') })
    $licenseBytes = ($licenseEntries | Measure-Object -Property Length -Sum).Sum
    Write-Host ("  {0,-40} {1,12:N0} bytes ({2} arquivos)" -f 'licenses/...', $licenseBytes, $licenseEntries.Count)

    $expected = @($required | ForEach-Object { $_.Stage.Replace('\', '/') } | Sort-Object)
    $actual = @($entries | ForEach-Object { $_.FullName } | Sort-Object)
    $missingInZip = @($expected | Where-Object { $actual -notcontains $_ })
    $extraInZip = @($actual | Where-Object { $expected -notcontains $_ })
    if ($missingInZip.Count -gt 0) {
        Fail ("itens obrigatorios ausentes no zip: " + ($missingInZip -join ', '))
    }
    if ($extraInZip.Count -gt 0) {
        Fail ("itens inesperados no zip: " + ($extraInZip -join ', '))
    }
    foreach ($name in @('monitor-de-barra.exe', 'monitor-de-barra-ui.exe', 'monitor-cputemp.exe')) {
        if ($actual -notcontains $name) { Fail "executavel fora da raiz do zip: $name" }
        $entry = $entries | Where-Object { $_.FullName -eq $name } | Select-Object -First 1
        if ($entry.Length -le 0) { Fail "executavel vazio no zip: $name" }
    }
    if (@($actual | Where-Object { $_ -match '\\' }).Count -gt 0) {
        Fail 'zip contem separadores invertidos (\) nos nomes das entradas'
    }
}
finally {
    $zip.Dispose()
}

$zipInfo = Get-Item -LiteralPath $zipPath
$hash = (Get-FileHash -LiteralPath $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
Write-Host ""
Write-Host "PACKAGE PASS: $($zipInfo.FullName)"
Write-Host ("  tamanho: {0:N0} bytes" -f $zipInfo.Length)
Write-Host "  entradas: $($entries.Count)"
Write-Host "  sha256: $hash"
exit 0
