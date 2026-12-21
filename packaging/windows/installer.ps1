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

    $Version = (Select-String -Path (Join-Path $Root 'Cargo.toml') -Pattern '^version\s*=\s*"([^"]+)"' |
        Select-Object -First 1).Matches[0].Groups[1].Value
    if (-not $Version) {
        throw 'Could not read the workspace version from Cargo.toml'
    }

    $Iscc = (Get-Command iscc.exe -ErrorAction SilentlyContinue).Source
    if (-not $Iscc) {
        $Iscc = @(
            "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe",
            "$env:ProgramFiles\Inno Setup 6\ISCC.exe",
            "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe"
        ) | Where-Object { Test-Path $_ } | Select-Object -First 1
    }
    if (-not $Iscc) {
        throw 'Inno Setup 6 is required. Install it with: winget install JRSoftware.InnoSetup'
    }

    & $Iscc /Qp "/DAppVersion=$Version" "/DSourceExe=$Binary" "/DOutputDir=$env:CARGO_TARGET_DIR" `
        (Join-Path $PSScriptRoot 'TokenPiggy.iss')
    if ($LASTEXITCODE -ne 0) {
        throw "Inno Setup failed with exit code $LASTEXITCODE"
    }
    Write-Output "Built $(Join-Path $env:CARGO_TARGET_DIR 'TokenPiggy-Windows-x64-Setup.exe')"
} finally {
    $env:CARGO_TARGET_DIR = $OldTargetDir
    Pop-Location
}
