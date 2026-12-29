# Build the portable Windows x64 package: dist/tenon-<version>-windows-x64.zip
$ErrorActionPreference = "Stop"
$utf8NoBom = [System.Text.UTF8Encoding]::new($false)
[Console]::OutputEncoding = $utf8NoBom
$OutputEncoding = $utf8NoBom
$root = Split-Path $PSScriptRoot
Set-Location $root

npm --prefix apps/desktop ci
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }
npm --prefix apps/desktop run build
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

if (-not (Test-Path (Join-Path $root "apps/desktop/dist/index.html"))) {
    throw "apps/desktop/dist/index.html is missing after frontend build."
}

cargo build --release --locked -p tenon-desktop -p tenon-cli
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$cargoToml = [IO.File]::ReadAllText((Join-Path $root "Cargo.toml"), $utf8NoBom)
if ($cargoToml -match '(?ms)^\[workspace\.package\].*?^\s*version\s*=\s*"([^"]+)"') {
    $version = $Matches[1]
} else {
    throw "Could not read workspace.package.version from Cargo.toml."
}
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
