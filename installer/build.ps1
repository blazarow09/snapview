# Builds the release exe and puts it into target\installer\SnapView-<version>-Setup.exe.
# Needs Inno Setup 6: winget install JRSoftware.InnoSetup
$ErrorActionPreference = 'Stop'
$root = Split-Path $PSScriptRoot
$compiler = "$env:LOCALAPPDATA\Programs\Inno Setup 6\ISCC.exe", "${env:ProgramFiles(x86)}\Inno Setup 6\ISCC.exe" |
    Where-Object { Test-Path $_ } | Select-Object -First 1
if (-not $compiler) { throw 'Inno Setup 6 was not found.' }

Push-Location $root
try {
    cargo build --release --locked
    if ($LASTEXITCODE) { throw 'The build failed.' }
    $metadata = cargo metadata --format-version 1 --no-deps | ConvertFrom-Json
    $version = ($metadata.packages | Where-Object name -eq 'snapview').version
    $exe = Join-Path $metadata.target_directory 'release\snapview.exe'
    & $compiler /Qp "/DVersion=$version" "/DExe=$exe" "$PSScriptRoot\snapview.iss"
    if ($LASTEXITCODE) { throw 'The installer could not be built.' }
    Get-Item "$root\target\installer\SnapView-$version-Setup.exe"
} finally {
    Pop-Location
}
