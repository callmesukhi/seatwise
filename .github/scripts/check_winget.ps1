# Only for the disposable Windows runner. Do not install or register App Installer.
$ErrorActionPreference = 'Stop'
$version = winget --version
Write-Host "Runner WinGet: $version"
if ($LASTEXITCODE -ne 0 -or $version -notmatch '^v(\d+\.\d+\.\d+)$') {
    throw "Expected a stable WinGet client"
}
if ([version]$Matches[1] -ge [version]'1.28.0') { return }

$temp = New-Item -ItemType Directory -Path (Join-Path $env:RUNNER_TEMP 'seatwise-validator')
$bundle = Join-Path $temp 'installer.msixbundle'
$url = 'https://github.com/microsoft/winget-cli/releases/download/v1.30.320/Microsoft.DesktopAppInstaller_8wekyb3d8bbwe.msixbundle'
Invoke-WebRequest -Uri $url -OutFile $bundle -TimeoutSec 120
if ((Get-FileHash $bundle -Algorithm SHA256).Hash -ne 'b2e5161a4e767b18965712a709ddb1b9c01e277a315deb0e125637fa2e627a3c') {
    throw "Unexpected WinGet bundle digest"
}

$package = Join-Path $temp 'validator.msix'
$zip = [IO.Compression.ZipFile]::OpenRead($bundle)
try {
    $x64 = @($zip.Entries | Where-Object { $_.Name -match '_x64\.(msix|appx)$' })
    if ($x64.Count -ne 1) { throw "Expected one x64 package" }
    [IO.Compression.ZipFileExtensions]::ExtractToFile($x64[0], $package)
} finally {
    $zip.Dispose()
}
$root = Join-Path $temp 'client'
[IO.Compression.ZipFile]::ExtractToDirectory($package, $root)
$exe = @(Get-ChildItem $root -Recurse -File -Filter 'winget.exe')
if ($exe.Count -ne 1) { throw "Expected one WinGet executable" }
$env:SEATWISE_TEST_WINGET = $exe[0].FullName
