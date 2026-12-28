# Coleta os textos de licença dos crates de terceiros do grafo de build do Windows
# (x86_64-pc-windows-msvc, dependências normais e de build realmente resolvidas,
# incluindo proc-macros; sem dev-dependencies) e regenera a pasta licenses/ do
# repositório e do pacote.
#
# Uso: powershell -ExecutionPolicy Bypass -File scripts/collect-licenses.ps1
#
# Saída:
#   licenses\INDEX.md               — índice crate/versão/licença/arquivos
#   licenses\Apache-2.0.txt, MIT.txt, BSD-2-Clause.txt, ... — textos canônicos completos
#   licenses\crates\<nome>-<versão>\<arquivos de licença originais do crate>
#   licenses\crates\<nome>-<versão>\NOTICE.txt (quando o pacote do crate não traz arquivo)
#
# Requer `cargo metadata` e o cache de crates do cargo (o build já baixou o grafo).

$ErrorActionPreference = 'Stop'
try {
    [Console]::OutputEncoding = New-Object System.Text.UTF8Encoding($false)
} catch { }
$OutputEncoding = New-Object System.Text.UTF8Encoding($false)

$root = Split-Path -Parent $PSScriptRoot
Set-Location -LiteralPath $root
$target = 'x86_64-pc-windows-msvc'
$licensesDir = Join-Path $root 'licenses'
$cratesDir = Join-Path $licensesDir 'crates'
$utf8 = New-Object System.Text.UTF8Encoding($false)

function Write-Utf8([string]$path, [string]$text) {
    [System.IO.File]::WriteAllText($path, $text, $utf8)
}

$metaText = (& cargo metadata --format-version 1 --filter-platform $target 2>$null) -join "`n"
if ($LASTEXITCODE -ne 0 -or [string]::IsNullOrWhiteSpace($metaText)) {
    throw "cargo metadata falhou para $target"
}
$meta = $metaText | ConvertFrom-Json

# O grafo real (features resolvidas, deps normais e de build, sem dev, só Windows) vem
# do `cargo tree`; o `cargo metadata` sem features incluiria dependências opcionais que
# não entram nos executáveis.
$treeLines = @(& cargo tree --workspace --target $target --edges normal,build --prefix none 2>$null)
if ($LASTEXITCODE -ne 0) { throw "cargo tree falhou para $target" }
$pkgByKey = @{}
foreach ($p in $meta.packages) {
    $key = "{0}@{1}" -f $p.name, $p.version
    $pkgByKey[$key] = $p
}
$cratesByKey = @{}
foreach ($line in $treeLines) {
    if ($line -match '^(\S+) v(\S+)') {
        $name = $Matches[1]
        $version = $Matches[2]
        $key = "$name@$version"
        if ($cratesByKey.ContainsKey($key)) { continue }
        if (-not $pkgByKey.ContainsKey($key)) { throw "crate $key do cargo tree não está no cargo metadata" }
        $pkg = $pkgByKey[$key]
        if ($null -eq $pkg.source) { continue }
        $cratesByKey[$key] = $pkg
    }
}
$crates = @($cratesByKey.Values | Sort-Object name, version)
if ($crates.Count -eq 0) { throw "nenhum crate de terceiros encontrado no cargo tree" }

if (Test-Path -LiteralPath $licensesDir) {
    Remove-Item -LiteralPath $licensesDir -Recurse -Force
}
New-Item -ItemType Directory -Force -Path $cratesDir | Out-Null

# Textos canônicos completos. Os templates curtos ficam embutidos; os textos longos
# (Apache-2.0, CC0-1.0, BSL-1.0, Unicode-3.0, Unlicense) são copiados de um crate do
# grafo que os redistribui no pacote.
$canonical = @{}
$canonical['MIT.txt'] = @'
MIT License

Copyright (c) <year> <copyright holders>

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so, subject to the following conditions:

The above copyright notice and this permission notice shall be included in all
copies or substantial portions of the Software.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
'@
$canonical['BSD-2-Clause.txt'] = @'
BSD 2-Clause License

Copyright (c) <year>, <copyright holder>
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
'@
$canonical['BSD-3-Clause.txt'] = @'
BSD 3-Clause License

Copyright (c) <year>, <copyright holder>
All rights reserved.

Redistribution and use in source and binary forms, with or without
modification, are permitted provided that the following conditions are met:

1. Redistributions of source code must retain the above copyright notice, this
   list of conditions and the following disclaimer.

2. Redistributions in binary form must reproduce the above copyright notice,
   this list of conditions and the following disclaimer in the documentation
   and/or other materials provided with the distribution.

3. Neither the name of the copyright holder nor the names of its
   contributors may be used to endorse or promote products derived from
   this software without specific prior written permission.

THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS"
AND ANY EXPRESS OR IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE
IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE
DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR CONTRIBUTORS BE LIABLE
FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL
DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR
SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER
CAUSED AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY,
OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE
OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
'@
$canonical['ISC.txt'] = @'
ISC License

Copyright (c) <year>, <copyright holder>

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted, provided that the above
copyright notice and this permission notice appear in all copies.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.
'@
$canonical['Zlib.txt'] = @'
zlib License

Copyright (c) <year> <copyright holder>

This software is provided 'as-is', without any express or implied warranty. In
no event will the authors be held liable for any damages arising from the use
of this software.

Permission is granted to anyone to use this software for any purpose,
including commercial applications, and to alter it and redistribute it freely,
subject to the following restrictions:

1. The origin of this software must not be misrepresented; you must not claim
   that you wrote the original software. If you use this software in a product,
   an acknowledgment in the product documentation would be appreciated but is
   not required.

2. Altered source versions must be plainly marked as such, and must not be
   misrepresented as being the original software.

3. This notice may not be removed or altered from any source distribution.
'@
$canonical['0BSD.txt'] = @'
BSD Zero Clause License (0BSD)

Copyright (C) <year> <copyright holder>

Permission to use, copy, modify, and/or distribute this software for any
purpose with or without fee is hereby granted.

THE SOFTWARE IS PROVIDED "AS IS" AND THE AUTHOR DISCLAIMS ALL WARRANTIES WITH
REGARD TO THIS SOFTWARE INCLUDING ALL IMPLIED WARRANTIES OF MERCHANTABILITY
AND FITNESS. IN NO EVENT SHALL THE AUTHOR BE LIABLE FOR ANY SPECIAL, DIRECT,
INDIRECT, OR CONSEQUENTIAL DAMAGES OR ANY DAMAGES WHATSOEVER RESULTING FROM
LOSS OF USE, DATA OR PROFITS, WHETHER IN AN ACTION OF CONTRACT, NEGLIGENCE OR
OTHER TORTIOUS ACTION, ARISING OUT OF OR IN CONNECTION WITH THE USE OR
PERFORMANCE OF THIS SOFTWARE.
'@
$canonical['MIT-0.txt'] = @'
MIT No Attribution (MIT-0)

Copyright (c) <year> <copyright holder>

Permission is hereby granted, free of charge, to any person obtaining a copy
of this software and associated documentation files (the "Software"), to deal
in the Software without restriction, including without limitation the rights
to use, copy, modify, merge, publish, distribute, sublicense, and/or sell
copies of the Software, and to permit persons to whom the Software is
furnished to do so.

THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR
IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY,
FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE
AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER
LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM,
OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE
SOFTWARE.
'@

function Get-CrateFile([string]$name, [string]$version, [string]$fileName) {
    $pkg = $crates | Where-Object { $_.name -eq $name -and $_.version -eq $version } | Select-Object -First 1
    if ($null -eq $pkg) { throw "crate $name $version não está no grafo $target" }
    $dir = Split-Path -Parent $pkg.manifest_path
    $path = Join-Path $dir $fileName
    if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
        throw "arquivo $fileName ausente em $name $version ($dir)"
    }
    return $path
}

$copiedCanonical = [ordered]@{
    'Apache-2.0.txt' = Get-CrateFile 'gpui' '0.3.0' 'LICENSE-APACHE'
    'CC0-1.0.txt' = Get-CrateFile 'dunce' '1.0.5' 'LICENSE'
    'BSL-1.0.txt' = Get-CrateFile 'ryu' '1.0.23' 'LICENSE-BOOST'
    'Unicode-3.0.txt' = Get-CrateFile 'icu_normalizer' '2.4.0' 'LICENSE'
    'Unlicense.txt' = Get-CrateFile 'aho-corasick' '1.1.5' 'UNLICENSE'
}
foreach ($entry in $canonical.GetEnumerator()) {
    Write-Utf8 (Join-Path $licensesDir $entry.Key) ($entry.Value.TrimStart("`r", "`n") + "`n")
}
foreach ($entry in $copiedCanonical.GetEnumerator()) {
    Copy-Item -LiteralPath $entry.Value -Destination (Join-Path $licensesDir $entry.Key) -Force
}

$licenseFilePattern = '^(licen[cs]e|copying|notice|copyright|unlicense|authors|patents)'
$indexRows = New-Object System.Collections.Generic.List[string]
$missingRows = New-Object System.Collections.Generic.List[string]
$filesTotal = 0
$bytesTotal = 0
$expressionCounts = @{}

foreach ($pkg in $crates) {
    $dir = Split-Path -Parent $pkg.manifest_path
    $dest = Join-Path $cratesDir ("{0}-{1}" -f $pkg.name, $pkg.version)
    New-Item -ItemType Directory -Force -Path $dest | Out-Null
    $files = @()
    foreach ($file in (Get-ChildItem -LiteralPath $dir -File | Sort-Object Name)) {
        if ($file.Name -notmatch $licenseFilePattern) { continue }
        Copy-Item -LiteralPath $file.FullName -Destination (Join-Path $dest $file.Name) -Force
        $files += $file.Name
        $filesTotal++
        $bytesTotal += $file.Length
    }
    $licenseExpr = if ([string]::IsNullOrWhiteSpace($pkg.license)) { '(sem campo license)' } else { $pkg.license }
    $authors = ''
    if ($null -ne $pkg.authors) { $authors = (@($pkg.authors) -join '; ') }
    $repository = if ($null -ne $pkg.repository) { $pkg.repository } else { '' }
    if ($files.Count -eq 0) {
        $notice = @"
Crate: $($pkg.name) $($pkg.version)
License (SPDX): $licenseExpr
Authors: $authors
Repository: $repository
Homepage: $($pkg.homepage)

O pacote publicado deste crate não inclui arquivo de licença separado.
Aplicam-se os textos canônicos completos em licenses/ (por exemplo
licenses/MIT.txt e licenses/Apache-2.0.txt), conforme a expressão SPDX acima.
"@
        Write-Utf8 (Join-Path $dest 'NOTICE.txt') ($notice.Replace("`r`n", "`n") + "`n")
        $files = @('NOTICE.txt')
        $missingRows.Add("- ``$($pkg.name) $($pkg.version)`` — $licenseExpr — $authors — $repository")
    }
    if ($expressionCounts.ContainsKey($licenseExpr)) {
        $expressionCounts[$licenseExpr]++
    } else {
        $expressionCounts[$licenseExpr] = 1
    }
    $fileList = (@($files) | ForEach-Object { $_ }) -join ', '
    $indexRows.Add(("| ``{0}`` | {1} | {2} | {3} |" -f $pkg.name, $pkg.version, $licenseExpr, $fileList))
}

$index = New-Object System.Text.StringBuilder
[void]$index.AppendLine('# Licenças de terceiros — índice')
[void]$index.AppendLine('')
[void]$index.AppendLine("Gerado por ``scripts/collect-licenses.ps1`` a partir de ``cargo tree --workspace --target $target --edges normal,build`` e ``cargo metadata``.")
[void]$index.AppendLine('')
[void]$index.AppendLine("Crates de terceiros no grafo de build do Windows (dependências normais e de build, incluindo proc-macros): **$($crates.Count)**.")
[void]$index.AppendLine("Arquivos de licença/aviso copiados dos pacotes do cargo: **$filesTotal**.")
[void]$index.AppendLine('')
[void]$index.AppendLine('## Textos canônicos completos')
[void]$index.AppendLine('')
[void]$index.AppendLine('- `Apache-2.0.txt` — Apache License 2.0')
[void]$index.AppendLine('- `MIT.txt` — MIT License (template; o copyright de cada crate está no arquivo do crate)')
[void]$index.AppendLine('- `BSD-2-Clause.txt`, `BSD-3-Clause.txt`, `ISC.txt`, `Zlib.txt`, `BSL-1.0.txt`, `0BSD.txt`, `MIT-0.txt`, `CC0-1.0.txt`, `Unlicense.txt`, `Unicode-3.0.txt`')
[void]$index.AppendLine('')
[void]$index.AppendLine('## Expressões SPDX no grafo')
[void]$index.AppendLine('')
[void]$index.AppendLine('| Expressão | Crates |')
[void]$index.AppendLine('|---|---:|')
foreach ($entry in ($expressionCounts.GetEnumerator() | Sort-Object @{ Expression = 'Value'; Descending = $true }, @{ Expression = 'Key'; Descending = $false })) {
    [void]$index.AppendLine(("| {0} | {1} |" -f $entry.Key, $entry.Value))
}
[void]$index.AppendLine('')
[void]$index.AppendLine('## Crates sem arquivo de licença no pacote publicado')
[void]$index.AppendLine('')
if ($missingRows.Count -eq 0) {
    [void]$index.AppendLine('Nenhum.')
} else {
    foreach ($row in $missingRows) { [void]$index.AppendLine($row) }
    [void]$index.AppendLine('')
    [void]$index.AppendLine('Para esses crates, `crates/<nome>-<versão>/NOTICE.txt` registra autores, repositório e expressão SPDX; os textos canônicos ficam na raiz de `licenses/`.')
}
[void]$index.AppendLine('')
[void]$index.AppendLine('## Crates')
[void]$index.AppendLine('')
[void]$index.AppendLine('| Crate | Versão | Licença (SPDX) | Arquivos em `licenses/crates/<crate>-<versão>/` |')
[void]$index.AppendLine('|---|---|---|---|')
foreach ($row in $indexRows) { [void]$index.AppendLine($row) }
Write-Utf8 (Join-Path $licensesDir 'INDEX.md') $index.ToString()

Write-Host ("LICENSES OK: {0} crates, {1} arquivos copiados, {2:N0} bytes" -f $crates.Count, $filesTotal, $bytesTotal)
