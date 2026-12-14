# Gera dist\ClaudeAccounts-<versão>.msi  (precisa do WiX Toolset 3: candle.exe/light.exe)
# Uso:  .\installer\build-msi.ps1 [-Wix "C:\caminho\wix3\bin"]
param([string]$Wix = $env:WIX_BIN)
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot -Parent
Set-Location $root
if (-not $Wix) { throw "Informe -Wix <pasta com candle.exe e light.exe> ou defina WIX_BIN." }
$version = (Select-String -Path Cargo.toml -Pattern '^version = "(.+)"').Matches[0].Groups[1].Value
$ErrorActionPreference = "Continue"
cargo build --release
if ($LASTEXITCODE -ne 0) { throw "cargo build falhou" }
$ErrorActionPreference = "Stop"
$t = if ($env:CARGO_TARGET_DIR) { $env:CARGO_TARGET_DIR } else { "target" }
$t = (Resolve-Path $t).Path
$out = Join-Path $root "dist"
New-Item -ItemType Directory -Force $out | Out-Null
$ico = Get-ChildItem "$t\release\build" -Recurse -Filter icon.ico | Sort-Object LastWriteTime | Select-Object -Last 1
& "$Wix\candle.exe" -nologo -arch x64 -ext WixUIExtension -ext WixUtilExtension "-dLicense=$root\installer\license.rtf" "-dVersion=$version" "-dExe=$t\release\claude-accounts.exe" "-dIcon=$($ico.FullName)" -out "$out\app.wixobj" installer\claude-accounts.wxs
if ($LASTEXITCODE -ne 0) { throw "candle falhou" }
& "$Wix\light.exe" -nologo -ext WixUIExtension -ext WixUtilExtension -sice:ICE91 -out "$out\ClaudeAccounts-$version.msi" "$out\app.wixobj"
if ($LASTEXITCODE -ne 0) { throw "light falhou" }
Remove-Item "$out\app.wixobj", "$out\ClaudeAccounts-$version.wixpdb" -ErrorAction SilentlyContinue
Write-Host "OK: $out\ClaudeAccounts-$version.msi"
