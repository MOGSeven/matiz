# Prepara esta janela do PowerShell para compilar o Matiz.
# Uso: . .\ambiente.ps1 [-Alvo nome]   (Alvo separa a pasta de compilacao)
# Se existir uma pasta `ferramentas` ao lado do codigo, usa o Rust portatil dela; senao, o Rust instalado no PC.
param([string]$Alvo = 'principal')
$base = Split-Path $PSScriptRoot
if (Test-Path "$base\ferramentas\cargo") {
    $env:RUSTUP_HOME = "$base\ferramentas\rustup"
    $env:CARGO_HOME = "$base\ferramentas\cargo"
    if ($env:PATH -notlike "$base\ferramentas*") { $env:PATH = "$base\ferramentas\cargo\bin;$base\ferramentas\mingw\bin;$env:PATH" }
}
$env:CARGO_TARGET_DIR = "$base\compilacao\$Alvo"