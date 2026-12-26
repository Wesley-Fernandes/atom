$ErrorActionPreference = "Stop"
$RepoRoot = Split-Path -Parent $PSScriptRoot

Push-Location $RepoRoot
try {
    Write-Host "1/3 Compilando atom.exe (release)..." -ForegroundColor Cyan
    cargo build --release -p atom_cli
    if ($LASTEXITCODE -ne 0) { throw "Falha ao compilar atom_cli" }

    Write-Host "2/3 Compilando instalador standalone (atom-setup-x64.exe)..." -ForegroundColor Cyan
    Push-Location (Join-Path $RepoRoot "installer")
    try {
        cargo build --release
        if ($LASTEXITCODE -ne 0) { throw "Falha ao compilar installer" }
    } finally {
        Pop-Location
    }

    $DistDir = Join-Path $RepoRoot "dist"
    New-Item -ItemType Directory -Force -Path $DistDir | Out-Null
    $OutExe = Join-Path $DistDir "atom-setup-x64.exe"
    Copy-Item -Force (Join-Path $RepoRoot "installer\target\release\atom_setup.exe") $OutExe

    $SizeMB = [Math]::Round((Get-Item $OutExe).Length / 1MB, 2)
    Write-Host "3/3 Instalador pronto para download: $OutExe ($SizeMB MB)" -ForegroundColor Green
} finally {
    Pop-Location
}
