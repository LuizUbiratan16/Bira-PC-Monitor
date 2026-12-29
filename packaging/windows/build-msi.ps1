# Gera dist\bira-pc-monitor-<versao>-x64.msi e um .zip com o executavel portatil.
# Precisa do Rust, do Build Tools do Visual Studio (C++) e do SDK do .NET.
# Sem acentos neste arquivo: o Windows PowerShell 5.1 le .ps1 sem BOM como ANSI.
$ErrorActionPreference = 'Stop'
Set-Location (Join-Path $PSScriptRoot '..\..')

function Invoke-Step {
    param([string]$Command, [string[]]$Arguments)
    & $Command @Arguments
    if ($LASTEXITCODE -ne 0) { throw "$Command falhou com o codigo $LASTEXITCODE" }
}

$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$target = 'x86_64-pc-windows-msvc'

# Runtime C dentro do executavel: o testador nao precisa instalar o Visual C++ Redistributable.
$env:RUSTFLAGS = '-C target-feature=+crt-static'
Invoke-Step cargo @('build', '--release', '--locked', '-p', 'bira-pc-monitor', '--target', $target)
$exe = (Resolve-Path "target\$target\release\bira-pc-monitor.exe").Path

# WiX 5: as versoes seguintes passaram a ter taxa de manutencao para quem fatura com elas.
if (-not (Test-Path 'target\wix\wix.exe')) {
    Invoke-Step dotnet @('tool', 'install', 'wix', '--version', '5.0.2', '--tool-path', 'target\wix')
}

New-Item -ItemType Directory -Force dist | Out-Null
$msi = "dist\bira-pc-monitor-$version-x64.msi"
Invoke-Step 'target\wix\wix.exe' @(
    'build', 'packaging\windows\bira-pc-monitor.wxs', '-arch', 'x64',
    '-d', "Version=$version", '-d', "Exe=$exe", '-pdbtype', 'none', '-o', $msi)

Compress-Archive -Force -DestinationPath "dist\bira-pc-monitor-$version-windows-x64-portatil.zip" `
    -Path $exe, 'packaging\windows\LEIA-ME.txt'
Write-Host "Pronto: $msi"
