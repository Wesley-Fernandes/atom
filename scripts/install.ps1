<#
.SYNOPSIS
    Compila e instala o `atom.exe` no Windows para rodar `atom arquivo.ts` de qualquer pasta.
#>
param(
    [string]$InstallDir = "$env:USERPROFILE\.atom\bin"
)

$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot

Write-Host "Compilando atom_cli em modo release..." -ForegroundColor Cyan
Push-Location $RepoRoot
try {
    cargo build --release -p atom_cli
    if ($LASTEXITCODE -ne 0) {
        throw "Falha ao compilar atom_cli."
    }
} finally {
    Pop-Location
}

$ExeSource = Join-Path $RepoRoot "target\release\atom.exe"
if (-not (Test-Path $ExeSource)) {
    throw "Binario nao encontrado em $ExeSource"
}

New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
$ExeDest = Join-Path $InstallDir "atom.exe"
Copy-Item -Force $ExeSource $ExeDest
Write-Host "Instalado em: $ExeDest" -ForegroundColor Green

# Adiciona $InstallDir ao PATH do usuario (persistente), se ainda nao estiver
$UserPath = [Environment]::GetEnvironmentVariable("Path", "User")
$PathEntries = @()
if ($UserPath) {
    $PathEntries = $UserPath -split ';' | Where-Object { $_ -ne "" }
}
if ($PathEntries -notcontains $InstallDir) {
    $NewPath = ($PathEntries + $InstallDir) -join ';'
    [Environment]::SetEnvironmentVariable("Path", $NewPath, "User")
    $env:PATH = "$env:PATH;$InstallDir"
    Write-Host "Adicionado ao PATH do usuario: $InstallDir" -ForegroundColor Green
    Write-Host "Abra um novo terminal para usar 'atom' em qualquer pasta." -ForegroundColor Yellow
} else {
    Write-Host "PATH do usuario ja contem $InstallDir" -ForegroundColor DarkGray
}

Write-Host "Teste rapido: atom -p '10 + 32'" -ForegroundColor Cyan
& $ExeDest -p "10 + 32"
