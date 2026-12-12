# Builds the proctor-guard payload DLL and stages it for the Tauri bundle.
#
#   powershell -File scripts/build-oc-guard.ps1
#   powershell -File scripts/build-oc-guard.ps1 -Profile debug
#
# The staged file is src-tauri/resources/oc_guard.dll. Tauri copies it next to
# the app binary and into the NSIS bundle, so the app can inject it without a
# separate download.

param(
    [ValidateSet('debug', 'release')]
    [string]$Profile = 'release'
)

$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
$crate = Join-Path $root 'src-tauri\proctor-guard'
$destDir = Join-Path $root 'src-tauri\resources'
$dest = Join-Path $destDir 'oc_guard.dll'

Push-Location $crate
try {
    if ($Profile -eq 'release') {
        cmd /c "cargo build --release 2>&1"
    } else {
        cmd /c "cargo build 2>&1"
    }
    if ($LASTEXITCODE -ne 0) {
        throw "cargo build failed with exit code $LASTEXITCODE"
    }
} finally {
    Pop-Location
}

$built = Join-Path $crate "target\$Profile\proctor_guard.dll"
if (-not (Test-Path $built)) {
    throw "payload not found: $built"
}

New-Item -ItemType Directory -Force -Path $destDir | Out-Null
Copy-Item $built $dest -Force

$size = (Get-Item $dest).Length
Write-Host "staged $dest ($size bytes)"
