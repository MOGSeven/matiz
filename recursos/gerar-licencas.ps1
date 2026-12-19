# Gera recursos\licencas\componentes.txt a partir do cargo metadata e das licencas que vem em cada pacote.
# Rodar de novo quando o Cargo.lock mudar (o empacotar.ps1 ja faz isso). Precisa do ambiente.ps1 carregado.
$ErrorActionPreference = 'Stop'
$codigo = Split-Path $PSScriptRoot
$utf8 = New-Object Text.UTF8Encoding($false)
$alvo = ((rustc -vV) | Where-Object { $_ -like 'host:*' }) -replace 'host:\s*', ''

# So o que entra nos executaveis: dependencias normais, sem as de compilacao e de teste.
$usados = @(cargo tree --manifest-path "$codigo\Cargo.toml" --offline --workspace --exclude matiz-ferramenta -e normal --target $alvo --prefix none --format '{p}') |
    ForEach-Object { ($_ -split ' ')[0..1] -join ' ' } | Where-Object { $_ -notlike 'matiz-*' -and $_ } | Sort-Object -Unique
if ($LASTEXITCODE) { throw 'cargo tree falhou' }
[Console]::OutputEncoding = $utf8
$meta = (cargo metadata --manifest-path "$codigo\Cargo.toml" --format-version 1 --offline --filter-platform $alvo) -join '' | ConvertFrom-Json
$pacotes = $meta.packages | Where-Object { $_.source -and ($usados -contains "$($_.name) v$($_.version)") } | Sort-Object name, version
if (-not $pacotes) { throw 'nenhum pacote encontrado' }

$textos = [ordered]@{}
function Add-Licenca([string]$Quem, [string]$Arquivo) {
    $t = [IO.File]::ReadAllText($Arquivo).Replace("`r`n", "`n").Trim()
    if (-not $textos.Contains($t)) { $textos[$t] = New-Object Collections.ArrayList }
    if (-not $textos[$t].Contains($Quem)) { [void]$textos[$t].Add($Quem) }
}

$lista = foreach ($p in $pacotes) {
    $pasta = Split-Path $p.manifest_path
    $quem = "$($p.name) $($p.version)"
    $arquivos = @(Get-ChildItem $pasta -File | Where-Object { $_.Name -match '^(LICEN[CS]E|COPYING|COPYRIGHT|UNLICENSE|NOTICE)' -and $_.Name -notmatch 'GPL' })
    if ($p.name -eq 'epaint_default_fonts') { $arquivos += @(Get-ChildItem "$pasta\fonts" -Filter *.txt | Where-Object { $_.Name -ne 'egui-icons.txt' }) }
    foreach ($a in $arquivos) { Add-Licenca $quem $a.FullName }
    "{0,-32} {1}" -f $quem, $p.license
    if (-not $arquivos) { "{0,-32} autores: {1}; {2}" -f '', (($p.authors -join ', ') -replace '\s*<[^>]*>', ''), $p.repository }
}

$s = New-Object Text.StringBuilder
[void]$s.AppendLine('COMPONENTES DE TERCEIROS USADOS NO MATIZ').AppendLine()
[void]$s.AppendLine('Os programas do Matiz incluem as bibliotecas abaixo, a biblioteca padrao do Rust (MIT ou Apache-2.0) e o')
[void]$s.AppendLine('suporte de execucao do LLVM/mingw-w64. Onde ha mais de uma licenca a escolher, o Matiz usa MIT quando disponivel.').AppendLine()
$lista | ForEach-Object { [void]$s.AppendLine($_) }
$llvm = "$(Split-Path $codigo)\ferramentas\mingw\LICENSE.TXT"
if (Test-Path $llvm) { Add-Licenca 'LLVM (compiler-rt, libunwind)' $llvm }
foreach ($t in $textos.Keys) {
    [void]$s.AppendLine().AppendLine('=' * 100).AppendLine('Aplica-se a: ' + ($textos[$t] -join ', ')).AppendLine('=' * 100).AppendLine().AppendLine($t)
}
[IO.File]::WriteAllText("$PSScriptRoot\licencas\componentes.txt", $s.ToString().Replace("`r`n", "`n").Replace("`n", "`r`n"), $utf8)
"licencas: $(@($pacotes).Count) componentes, $($textos.Count) textos"