# Compila tudo em release e monta C:\Matiz\desenvolvimento\entrega\InstalarMatiz.exe.
# Uso: .\empacotar.ps1 [-Alvo pasta-de-compilacao] [-Saida caminho.exe]
#   -Programas <pasta>  usa Matiz.exe e MatizServico.exe ja prontos de outra pasta (so para testar o empacotamento)
param([string]$Alvo = 'principal', [string]$Saida = '', [string]$Programas = '')
$ErrorActionPreference = 'Stop'
. "$PSScriptRoot\ambiente.ps1" -Alvo $Alvo
# A versao de teste nao pede administrador e nunca pode ir para a entrega.
Remove-Item Env:MATIZ_SEM_ADMIN -ErrorAction SilentlyContinue
# O Rust grava nos executaveis o caminho das pastas de quem compila, que pode ter o nome da pessoa. Aqui ele e trocado.
$cargo = if ($env:CARGO_HOME) { $env:CARGO_HOME } else { "$env:USERPROFILE\.cargo" }
$rustup = if ($env:RUSTUP_HOME) { $env:RUSTUP_HOME } else { "$env:USERPROFILE\.rustup" }
$env:CARGO_ENCODED_RUSTFLAGS = @('-Ctarget-feature=+crt-static', "--remap-path-prefix=$cargo=cargo", "--remap-path-prefix=$rustup=rustup",
    "--remap-path-prefix=$env:CARGO_TARGET_DIR=compilacao", "--remap-path-prefix=$PSScriptRoot=matiz") -join [char]0x1f

function Invoke-Passo([string]$Titulo, [scriptblock]$Comando) {
    Write-Host "== $Titulo"
    # Em Windows PowerShell, mensagens de progresso do cargo em stderr nao podem virar excecao.
    $antes = $ErrorActionPreference; $script:ErrorActionPreference = 'Continue'
    & $Comando
    $codigo = $LASTEXITCODE; $script:ErrorActionPreference = $antes
    if ($codigo) { throw "$Titulo falhou (codigo $codigo)" }
}

$manifesto = "$PSScriptRoot\Cargo.toml"
$recursos = "$PSScriptRoot\recursos"
$binarios = "$env:CARGO_TARGET_DIR\release"
if (-not $Saida) { $Saida = "$(Split-Path $PSScriptRoot)\entrega\InstalarMatiz.exe" }
New-Item -ItemType Directory -Force (Split-Path $Saida) | Out-Null

Invoke-Passo 'Ferramenta' { cargo build --release --locked --manifest-path $manifesto -p matiz-ferramenta }
$ferramenta = "$binarios\matiz-ferramenta.exe"
if (-not (Test-Path "$recursos\matiz.ico")) { Invoke-Passo 'Icone' { & $ferramenta icone "$recursos\matiz.ico" } }
$pacotes = @('-p', 'matiz-instalador')
if (-not $Programas) { $pacotes += '-p', 'matiz-app', '-p', 'matiz-servico'; $Programas = $binarios }
Invoke-Passo 'Programas' { cargo build --release --locked --manifest-path $manifesto $pacotes }
Invoke-Passo 'Licencas' { & "$recursos\gerar-licencas.ps1" }

$instalador = "$binarios\InstalarMatiz.exe"
$texto = [Text.Encoding]::ASCII.GetString([IO.File]::ReadAllBytes($instalador))
if (-not $texto.Contains('level="requireAdministrator"')) { throw 'O InstalarMatiz.exe compilado nao pede administrador.' }

Invoke-Passo 'Instalador' {
    & $ferramenta empacotar $instalador $Saida `
        "Matiz.exe=$Programas\Matiz.exe" "MatizServico.exe=$Programas\MatizServico.exe" `
        "modulos/SmbusPIIX4.bin=$recursos\modulos\SmbusPIIX4.bin" "modulos/SmbusI801.bin=$recursos\modulos\SmbusI801.bin" `
        "licencas/=$recursos\licencas" "licencas/Matiz-GPL-3.txt=$PSScriptRoot\LICENSE" "LEIA-ME.txt=$recursos\LEIA-ME.txt"
}