# Build the portable Windows x64 package: dist/tenon-<version>-windows-x64.zip
$ErrorActionPreference = "Stop"
$root = Split-Path $PSScriptRoot
Set-Location $root

npm --prefix apps/desktop ci
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
npm --prefix apps/desktop run build
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

cargo build --release --locked -p tenon-desktop -p tenon-cli
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$version = (cargo metadata --no-deps --format-version 1 | ConvertFrom-Json).packages |
    Where-Object name -eq "tenon-desktop" | Select-Object -ExpandProperty version
$name = "tenon-$version-windows-x64"
$package = Join-Path $root "dist/$name"
if (Test-Path $package) { Remove-Item $package -Recurse -Force }
New-Item $package -ItemType Directory | Out-Null

Copy-Item target/release/tenon-desktop.exe, target/release/tenon.exe $package
Copy-Item skills, themes $package -Recurse
Copy-Item docs/user-guide.md $package

$zip = "$package.zip"
Compress-Archive $package $zip -Force
$hash = (Get-FileHash $zip -Algorithm SHA256).Hash.ToLower()
Set-Content "$zip.sha256" "$hash  $name.zip" -Encoding ascii
Write-Output $zip
