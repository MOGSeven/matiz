# Copia de seguranca da chave que assina as atualizacoes, em um arquivo protegido por senha, e a volta dela.
# Uso: .\copiar-chave.ps1 -Copia D:\matiz-chave.cofre            (guarda)
#      .\copiar-chave.ps1 -Copia D:\matiz-chave.cofre -Restaurar (traz para este PC; nunca substitui uma chave existente)
# Formato: "MATIZ-CHAVE1" | sal (16) | IV (16) | AES-256-CBC da chave | HMAC-SHA256 de tudo o que vem antes.
# As chaves do AES e do HMAC (32 + 32 bytes) saem da senha por PBKDF2-HMAC-SHA256 com 1.000.000 de rodadas.
param([Parameter(Mandatory)][string]$Copia, [switch]$Restaurar, [string]$Chave = '', [Security.SecureString]$Senha)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Security
if (-not $Chave) { $Chave = "$(Split-Path $PSScriptRoot)\chave\matiz.dpapi" }
$Copia = $ExecutionContext.SessionState.Path.GetUnresolvedProviderPathFromPSPath($Copia)
$publicaEsperada = ([IO.File]::ReadAllText("$PSScriptRoot\recursos\chave-publica.txt")).Trim()
$marca = [Text.Encoding]::ASCII.GetBytes('MATIZ-CHAVE1')

function Get-Publica([byte[]]$Blob) { -join ($Blob[8..71] | ForEach-Object { $_.ToString('x2') }) }
function Get-Texto([Security.SecureString]$S) { (New-Object Net.NetworkCredential('', $S)).Password }
function Get-Chaves([Security.SecureString]$S, [byte[]]$Sal) {
    $k = New-Object Security.Cryptography.Rfc2898DeriveBytes -ArgumentList (Get-Texto $S), $Sal, 1000000, ([Security.Cryptography.HashAlgorithmName]::SHA256)
    try { , $k.GetBytes(64) } finally { $k.Dispose() }
}
function Get-Selo([byte[]]$Chaves, [byte[]]$Dados) {
    $h = New-Object Security.Cryptography.HMACSHA256 -ArgumentList (, [byte[]]$Chaves[32..63])
    try { , $h.ComputeHash($Dados) } finally { $h.Dispose() }
}
function New-Aes([byte[]]$Chaves, [byte[]]$Iv) {
    $a = [Security.Cryptography.Aes]::Create()
    $a.Mode = 'CBC'; $a.Padding = 'PKCS7'; $a.KeySize = 256; $a.Key = [byte[]]$Chaves[0..31]; $a.IV = $Iv
    $a
}
function Protect-Copia([byte[]]$Blob, [Security.SecureString]$S) {
    $sal = New-Object byte[] 16; $iv = New-Object byte[] 16
    $sorteio = [Security.Cryptography.RandomNumberGenerator]::Create()
    $sorteio.GetBytes($sal); $sorteio.GetBytes($iv); $sorteio.Dispose()
    $chaves = Get-Chaves $S $sal
    $aes = New-Aes $chaves $iv
    try { $cifrado = $aes.CreateEncryptor().TransformFinalBlock($Blob, 0, $Blob.Length) } finally { $aes.Dispose() }
    [byte[]]$corpo = $marca + $sal + $iv + $cifrado
    , [byte[]]($corpo + (Get-Selo $chaves $corpo))
}
function Open-Copia([string]$Caminho, [Security.SecureString]$S) {
    $d = [IO.File]::ReadAllBytes($Caminho)
    if ($d.Length -ne 188 -or [Text.Encoding]::ASCII.GetString($d, 0, 12) -cne 'MATIZ-CHAVE1') { throw 'Este arquivo nao e uma copia da chave do Matiz.' }
    $chaves = Get-Chaves $S ([byte[]]$d[12..27])
    # O selo e conferido antes de decifrar: senha errada e arquivo alterado param aqui.
    $selo = Get-Selo $chaves ([byte[]]$d[0..155])
    if ([Convert]::ToBase64String($selo) -cne [Convert]::ToBase64String($d, 156, 32)) { throw 'Senha errada ou arquivo danificado.' }
    $aes = New-Aes $chaves ([byte[]]$d[28..43])
    try { , $aes.CreateDecryptor().TransformFinalBlock($d, 44, 112) } finally { $aes.Dispose() }
}

if ($Restaurar) {
    if (Test-Path $Chave) { throw "$Chave ja existe; nada foi alterado." }
    if (-not (Test-Path $Copia)) { throw "Nao achei a copia em $Copia." }
} else {
    if (-not (Test-Path $Chave)) { throw "Nao achei a chave em $Chave." }
    if (Test-Path $Copia) { throw "$Copia ja existe; escolha outro nome." }
}
if (-not $Senha) {
    $Senha = Read-Host 'Senha da copia (16 caracteres ou mais; nada aparece enquanto voce digita)' -AsSecureString
    if (-not $Restaurar) {
        if ($Senha.Length -lt 16) { throw 'Use uma senha com 16 caracteres ou mais.' }
        if ((Get-Texto $Senha) -cne (Get-Texto (Read-Host 'Repita a senha' -AsSecureString))) { throw 'As senhas sao diferentes.' }
    }
}
if ($Senha.Length -lt 16) { throw 'Use uma senha com 16 caracteres ou mais.' }

if ($Restaurar) {
    $blob = Open-Copia $Copia $Senha
    if ((Get-Publica $blob) -cne $publicaEsperada) { throw 'Esta copia nao e da chave usada pelo Matiz.' }
    New-Item -ItemType Directory -Force (Split-Path $Chave) | Out-Null
    [IO.File]::WriteAllBytes($Chave, [Security.Cryptography.ProtectedData]::Protect($blob, $null, 'CurrentUser'))
    "Chave restaurada em $Chave."
} else {
    $blob = [Security.Cryptography.ProtectedData]::Unprotect([IO.File]::ReadAllBytes($Chave), $null, 'CurrentUser')
    if ($blob.Length -ne 104 -or (Get-Publica $blob) -cne $publicaEsperada) { throw 'Esta chave nao e a usada pelo Matiz; nada foi copiado.' }
    New-Item -ItemType Directory -Force (Split-Path $Copia) | Out-Null
    [IO.File]::WriteAllBytes($Copia, (Protect-Copia $blob $Senha))
    # So vale como copia se abrir de novo e trouxer a mesma chave.
    try { $volta = Open-Copia $Copia $Senha } catch { $volta = @(0) }
    if ([Convert]::ToBase64String($volta) -cne [Convert]::ToBase64String($blob)) { Remove-Item $Copia; throw 'A copia nao conferiu e foi apagada.' }
    "Copia conferida em $Copia. Guarde-a fora deste PC; sem a senha, ela nao abre."
}
