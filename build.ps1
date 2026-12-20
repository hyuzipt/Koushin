# Builds the Koushin release executable (dist\Koushin.exe).
#
# Release builds include the statistics key from internal\stats\key_release.go,
# which is NOT in the repository. Without it this script stops, so a release
# can't be published with statistics accidentally switched off.
#
# The script also refreshes the exe's Windows resources (icon, version
# information, manifest) from winres\winres.json with the version in
# config.go, so the file properties always match the release.
#
# Usage:  .\build.ps1            release build (needs the key file)
#         .\build.ps1 -Dev       development build (statistics off)

param([switch]$Dev)

$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot

if (Test-Path "koushin.syso") {
    Write-Host "Delete the old koushin.syso (and koushin.rc): the resources now come from winres\winres.json." -ForegroundColor Red
    exit 1
}

# Version from config.go, e.g. const appVersion = "0.3.4"
$match = Select-String -Path "config.go" -Pattern 'const appVersion = "([0-9.]+)"'
if (-not $match) {
    Write-Host "Couldn't find appVersion in config.go." -ForegroundColor Red
    exit 1
}
$version = $match.Matches[0].Groups[1].Value

# Icon, version information and manifest -> rsrc_windows_amd64.syso
go run github.com/tc-hib/go-winres@v0.3.3 make --in winres\winres.json --out rsrc --arch amd64 --product-version $version --file-version $version
if ($LASTEXITCODE -ne 0) {
    Write-Host "Couldn't generate the Windows resources (go-winres)." -ForegroundColor Red
    exit $LASTEXITCODE
}

# -w drops debug information, which normal Windows programs don't ship
# either. No -s: Go binaries without their symbol table look "packed" to
# antivirus heuristics and get flagged much more often.
$flags = @("-trimpath", "-ldflags=-w -H=windowsgui")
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
$hash = (Get-FileHash dist\Koushin.exe -Algorithm SHA256).Hash.ToLower()
Write-Host "Built dist\Koushin.exe $version ($kind)" -ForegroundColor Green
Write-Host "SHA-256: $hash"
