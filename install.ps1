# Installs the latest TokenPiggy release for the current Windows user.
#   irm https://raw.githubusercontent.com/haerang34/TokenPiggy/main/install.ps1 | iex
$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

$Url = 'https://github.com/haerang34/TokenPiggy/releases/latest/download/TokenPiggy-Windows-x64-Setup.exe'
$Setup = Join-Path ([IO.Path]::GetTempPath()) 'TokenPiggy-Setup.exe'

try {
    Write-Output 'Downloading TokenPiggy...'
    Invoke-WebRequest -Uri $Url -OutFile $Setup -UseBasicParsing

    Write-Output 'Installing...'
    $Process = Start-Process -FilePath $Setup -Wait -PassThru `
        -ArgumentList '/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/CURRENTUSER'
    if ($Process.ExitCode -ne 0) {
        throw "TokenPiggy setup failed with exit code $($Process.ExitCode)"
    }
} finally {
    Remove-Item -LiteralPath $Setup -Force -ErrorAction SilentlyContinue
}

$App = Join-Path $env:LOCALAPPDATA 'Programs\TokenPiggy\tokenpiggy.exe'
Write-Output "Installed $App"
if (Test-Path $App) {
    Start-Process -FilePath $App
}
