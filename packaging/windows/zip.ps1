$ErrorActionPreference = 'Stop'
$Root = (Resolve-Path (Join-Path $PSScriptRoot '../..')).Path
$Target = 'x86_64-pc-windows-msvc'
Push-Location $Root
$OldTargetDir = $env:CARGO_TARGET_DIR
try {
    $env:CARGO_TARGET_DIR = Join-Path $Root 'target'
    cargo build --locked --release -p tokenpiggy-app --target $Target
    if ($LASTEXITCODE -ne 0) {
        throw "Cargo build failed with exit code $LASTEXITCODE"
    }
    $Binary = Join-Path $env:CARGO_TARGET_DIR "$Target/release/tokenpiggy.exe"
    $Archive = Join-Path $env:CARGO_TARGET_DIR 'TokenPiggy-Windows-x64.zip'
    Compress-Archive -LiteralPath $Binary -DestinationPath $Archive -Force
    Write-Output "Built $Archive"
} finally {
    $env:CARGO_TARGET_DIR = $OldTargetDir
    Pop-Location
}
