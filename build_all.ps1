$ErrorActionPreference = "Stop"

Write-Host "1/4 Building StreetRacersPlugin.dll (if source exists)..." -ForegroundColor Cyan
if (Test-Path "plugin\StreetRacersPlugin\StreetRacersPlugin.csproj") {
    Push-Location "plugin\StreetRacersPlugin"
    dotnet build -c Release --nologo
    $pcode = $LASTEXITCODE
    Pop-Location
    if ($pcode -eq 0 -and (Test-Path "plugin\StreetRacersPlugin\bin\Release\net8.0\StreetRacersPlugin.dll")) {
        New-Item -ItemType Directory -Force -Path "assets" | Out-Null
        Copy-Item -Force "plugin\StreetRacersPlugin\bin\Release\net8.0\StreetRacersPlugin.dll" "assets\StreetRacersPlugin.dll"
    }
}

Write-Host "2/4 Running Rust tests..." -ForegroundColor Cyan
cargo test
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "3/4 Building AC Server Launcher (release)..." -ForegroundColor Cyan
cargo build --release
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

New-Item -ItemType Directory -Force -Path "dist" | Out-Null
Copy-Item -Force "target\release\ac-server-launcher.exe" "dist\ac-server-launcher.exe"

Write-Host "4/4 Building classic Windows NSIS Setup Wizard..." -ForegroundColor Cyan
$nsis = "C:\Program Files (x86)\NSIS\makensis.exe"
if (-not (Test-Path $nsis)) { $nsis = "makensis.exe" }
& $nsis "installer\AC-Server-Launcher.nsi"
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

Write-Host "`nDone! Output files in dist\:" -ForegroundColor Green
Get-Item "dist\*.exe" | Select-Object Name, LastWriteTime, @{Name='SizeMB';Expression={[math]::Round($_.Length / 1MB, 2)}} | Format-Table -AutoSize
