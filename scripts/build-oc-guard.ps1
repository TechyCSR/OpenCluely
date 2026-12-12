# Builds the proctor-guard payload DLLs and stages them for the Tauri bundle.
#
#   powershell -File scripts/build-oc-guard.ps1
#   powershell -File scripts/build-oc-guard.ps1 -Profile debug
#
# The staged files are src-tauri/resources/oc_guard.dll and, when a 32-bit
# MinGW linker is present, oc_guard_x86.dll. Tauri copies them next to the app
# binary and into the NSIS bundle, so the app can inject them without a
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

$builtCli = Join-Path $crate "target\$Profile\proctor-guard.exe"
if (-not (Test-Path $builtCli)) {
    throw "helper not found: $builtCli"
}
$destCli = Join-Path $destDir 'oc_guard_cli_x64.exe'
Copy-Item $builtCli $destCli -Force

$size = (Get-Item $dest).Length
Write-Host "staged $dest ($size bytes)"
Write-Host "staged $destCli ($((Get-Item $destCli).Length) bytes)"

# The 32-bit payload needs the i686 Rust target and a 32-bit MinGW linker.
$targets = & rustup target list --installed
$hasTarget = $targets -contains 'i686-pc-windows-gnu'
$hasLinker = [bool](Get-Command i686-w64-mingw32-gcc -ErrorAction SilentlyContinue)
if (-not $hasLinker) {
    # WinGet installs the 32-bit WinLibs build under mingw32 but does not add it
    # to PATH.
    $packages = Join-Path $env:LOCALAPPDATA 'Microsoft\WinGet\Packages'
    $candidate = Get-ChildItem $packages -Directory -ErrorAction SilentlyContinue |
        ForEach-Object { Join-Path $_.FullName 'mingw32\bin\i686-w64-mingw32-gcc.exe' } |
        Where-Object { Test-Path $_ } |
        Select-Object -First 1
    if ($candidate) {
        $env:PATH = "$(Split-Path -Parent $candidate);$env:PATH"
        $hasLinker = $true
    }
}
if ($hasTarget -and $hasLinker) {
    Push-Location $crate
    try {
        $profileArg = if ($Profile -eq 'release') { '--release' } else { '' }
        cmd /c "cargo build --target i686-pc-windows-gnu $profileArg 2>&1"
        if ($LASTEXITCODE -ne 0) {
            throw "cargo build for i686 failed with exit code $LASTEXITCODE"
        }
    } finally {
        Pop-Location
    }
    $profileDir = if ($Profile -eq 'release') { 'release' } else { 'debug' }
    $builtX86 = Join-Path $crate "target\i686-pc-windows-gnu\$profileDir\proctor_guard.dll"
    if (-not (Test-Path $builtX86)) {
        throw "32-bit payload not found: $builtX86"
    }
    $destX86 = Join-Path $destDir 'oc_guard_x86.dll'
    Copy-Item $builtX86 $destX86 -Force
    Write-Host "staged $destX86 ($((Get-Item $destX86).Length) bytes)"

    $builtX86Cli = Join-Path $crate "target\i686-pc-windows-gnu\$profileDir\proctor-guard.exe"
    if (-not (Test-Path $builtX86Cli)) {
        throw "32-bit helper not found: $builtX86Cli"
    }
    $destX86Cli = Join-Path $destDir 'oc_guard_cli_x86.exe'
    Copy-Item $builtX86Cli $destX86Cli -Force
    Write-Host "staged $destX86Cli ($((Get-Item $destX86Cli).Length) bytes)"
} else {
    Write-Warning '32-bit payload skipped: need the i686-pc-windows-gnu target and i686-w64-mingw32-gcc.'
}
