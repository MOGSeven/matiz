# Gera e assina uma versao para publicar. O resultado fica em ..\entrega\v<versao>: os dois arquivos vao juntos na
# mesma Release do GitHub, com a tag v<versao>. Este script nao envia nada.
# Antes: mude `version` no Cargo.toml e escreva NOVIDADES.txt, uma frase por linha.
param([string]$Chave = '')
$ErrorActionPreference = 'Stop'
$base = Split-Path $PSScriptRoot
if (-not $Chave) { $Chave = "$base\chave\matiz.dpapi" }
$versao = [regex]::Match([IO.File]::ReadAllText("$PSScriptRoot\Cargo.toml"), '(?m)^version = "(\d+\.\d+\.\d+)"').Groups[1].Value
if (-not $versao) { throw 'Nao achei a versao no Cargo.toml.' }
$destino = "$base\entrega\v$versao"
if (Test-Path "$destino\atualizacao.txt") { throw "$destino ja foi preparada. Uma versao publicada nunca muda: aumente o numero." }
New-Item -ItemType Directory -Force $destino | Out-Null
& "$PSScriptRoot\empacotar.ps1" -Saida "$destino\InstalarMatiz.exe"
$ferramenta = "$base\compilacao\principal\release\matiz-ferramenta.exe"
& $ferramenta assinar $Chave "$destino\InstalarMatiz.exe" $versao "$PSScriptRoot\NOVIDADES.txt" "$destino\atualizacao.txt"
if ($LASTEXITCODE) { throw 'A assinatura falhou.' }
"Pronto em $destino. Publique os dois arquivos na mesma Release, com a tag v$versao."
