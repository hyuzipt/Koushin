# Builds the Koushin release executable (dist\Koushin.exe).
#
# Release builds include the statistics key from internal\stats\key_release.go,
# which is NOT in the repository. Without it this script stops, so a release
# can't be published with statistics accidentally switched off.
#
# Usage:  .\build.ps1            release build (needs the key file)
#         .\build.ps1 -Dev       development build (statistics off)

param([switch]$Dev)

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

$flags = @("-trimpath", "-ldflags=-s -w -H=windowsgui")
if (-not $Dev) {
    $key = "internal\stats\key_release.go"
    if (-not (Test-Path $key)) {
        Write-Host "Missing $key" -ForegroundColor Red
        Write-Host "Copy internal\stats\key_release.go.example to key_release.go and paste your key into it."
        Write-Host "(Use .\build.ps1 -Dev for a build without statistics.)"
        exit 1
    }
    if (Select-String -Path $key -Pattern "PASTE-YOUR" -Quiet) {
        Write-Host "$key still has the placeholder; paste your real key into it." -ForegroundColor Red
        exit 1
    }
    $flags += "-tags=release"
}

New-Item -ItemType Directory -Force dist | Out-Null
$env:GOOS = "windows"; $env:GOARCH = "amd64"
go build @flags -o dist\Koushin.exe .
if ($LASTEXITCODE -ne 0) { exit $LASTEXITCODE }

$kind = if ($Dev) { "development build (statistics off)" } else { "release build" }
Write-Host "Built dist\Koushin.exe ($kind)" -ForegroundColor Green
