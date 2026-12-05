# Compila Simple Matrix y arma el instalador dist\SimpleMatrix-Setup.exe.
# La versión sale de Cargo.toml ([workspace.package] version).
#   .\build.ps1                 compila todo
#   .\build.ps1 -SoloVersion    solo muestra la versión
param([switch]$SoloVersion)
$ErrorActionPreference = 'Stop'
$root = $PSScriptRoot

$m = Select-String -Path (Join-Path $root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' | Select-Object -First 1
if (-not $m) { throw 'No encontré la versión en Cargo.toml' }
$version = $m.Matches[0].Groups[1].Value
if ($SoloVersion) { return $version }

Write-Host "Simple Matrix $version"
Push-Location $root
try {
    cargo build --release
    if ($LASTEXITCODE -ne 0) { throw 'Falló cargo build' }

    $iscc = @(
        (Get-Command ISCC.exe -ErrorAction SilentlyContinue).Source,
        "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
        "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
        "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
    ) | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1
    if (-not $iscc) { throw 'No encontré Inno Setup 6 (ISCC.exe)' }

    & $iscc /Q "/DAppVer=$version" (Join-Path $root 'installer\simplematrix.iss')
    if ($LASTEXITCODE -ne 0) { throw 'Falló Inno Setup' }
    Write-Host "Listo: dist\SimpleMatrix-Setup.exe ($version)"
}
finally { Pop-Location }
