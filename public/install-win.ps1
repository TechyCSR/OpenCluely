$ErrorActionPreference = 'Stop'
$ProgressPreference = 'SilentlyContinue'

function Install-OpenCluely {
  $repo = 'TechyCSR/OpenCluely'
  $requestedTag = $env:OPENCLUELY_VERSION

  function Write-Step([string]$msg) { Write-Host "==> $msg" -ForegroundColor Cyan }
  function Write-Ok([string]$msg)   { Write-Host "[OK] $msg" -ForegroundColor Green }
  function Write-Warn([string]$msg) { Write-Host "[!] $msg" -ForegroundColor Yellow }

  if ([System.Environment]::OSVersion.Platform -ne [System.PlatformID]::Win32NT) {
    throw "This installer is for Windows only. On macOS, run: curl -fsSL https://opencluely.techycsr.dev/install-mac.sh | bash"
  }
  if (-not [System.Environment]::Is64BitOperatingSystem) {
    throw "OpenCluely V2 requires 64-bit Windows 10 or Windows 11."
  }

  try {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12 -bor [Net.SecurityProtocolType]::Tls13
  } catch {
    [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
  }

  $headers = @{
    Accept       = 'application/vnd.github+json'
    'User-Agent' = 'OpenCluely-Windows-Installer'
  }

  if ($requestedTag -and $requestedTag.Trim()) {
    $tag = $requestedTag.Trim()
    if (-not $tag.StartsWith('v')) { $tag = "v$tag" }
    Write-Step "Fetching release metadata for $tag..."
    $rel = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/tags/$tag" -Headers $headers
  } else {
    Write-Step "Finding latest OpenCluely release from GitHub..."
    $rel = Invoke-RestMethod -Uri "https://api.github.com/repos/$repo/releases/latest" -Headers $headers
  }

  if (-not $rel -or -not $rel.assets) {
    throw "Could not load release assets from GitHub."
  }

  $exeAsset = $rel.assets | Where-Object {
    $_.name -match '\.exe$' -and $_.name -notmatch 'blockmap|\.sig$'
  } | Select-Object -First 1

  if (-not $exeAsset) {
    throw "No Windows setup .exe found in release $($rel.tag_name)."
  }

  $sumsAsset = $rel.assets | Where-Object { $_.name -eq 'SHA256SUMS.txt' } | Select-Object -First 1
  $tmpDir = Join-Path ([System.IO.Path]::GetTempPath()) ("opencluely-install-" + [Guid]::NewGuid().ToString('N'))
  New-Item -ItemType Directory -Force -Path $tmpDir | Out-Null

  try {
    $exePath = Join-Path $tmpDir $exeAsset.name
    Write-Step "Downloading $($exeAsset.name) ($($rel.tag_name))..."
    Invoke-WebRequest -Uri $exeAsset.browser_download_url -OutFile $exePath -Headers @{ 'User-Agent' = 'OpenCluely-Windows-Installer' } -UseBasicParsing

    if ($sumsAsset) {
      $sumsPath = Join-Path $tmpDir 'SHA256SUMS.txt'
      try {
        Invoke-WebRequest -Uri $sumsAsset.browser_download_url -OutFile $sumsPath -Headers @{ 'User-Agent' = 'OpenCluely-Windows-Installer' } -UseBasicParsing
        $expectedLine = Get-Content $sumsPath | Where-Object { $_.Trim() -match ('\s+' + [regex]::Escape($exeAsset.name) + '$') } | Select-Object -First 1
        if ($expectedLine -and $expectedLine -match '^\s*([a-fA-F0-9]{64})\s+') {
          $expectedSha = $Matches[1].ToLowerInvariant()
          $actualSha = (Get-FileHash -Path $exePath -Algorithm SHA256).Hash.ToLowerInvariant()
          if ($actualSha -ne $expectedSha) {
            throw "SHA-256 verification failed for $($exeAsset.name) (expected $expectedSha, got $actualSha)."
          }
          Write-Ok "Verified SHA-256 checksum ($actualSha)"
        }
      } catch {
        if ($_.Exception.Message -match 'SHA-256 verification failed') { throw }
        Write-Warn "Skipped optional checksum verification: $($_.Exception.Message)"
      }
    }

    Unblock-File -Path $exePath -ErrorAction SilentlyContinue

    Write-Step "Stopping any running OpenCluely instance..."
    Get-Process -Name 'opencluely' -ErrorAction SilentlyContinue | Stop-Process -Force -ErrorAction SilentlyContinue
    Start-Sleep -Milliseconds 700

    Write-Step "Running silent installer ($($exeAsset.name))..."
    $proc = Start-Process -FilePath $exePath -ArgumentList '/S' -Wait -PassThru
    if ($proc.ExitCode -ne 0) {
      throw "Installer exited with code $($proc.ExitCode)."
    }

    $candidates = @(
      (Join-Path $env:LOCALAPPDATA 'OpenCluely\opencluely.exe'),
      (Join-Path ${env:ProgramFiles} 'OpenCluely\opencluely.exe'),
      (Join-Path ${env:ProgramFiles(x86)} 'OpenCluely\opencluely.exe')
    )
    $installedExe = $candidates | Where-Object { $_ -and (Test-Path $_) } | Select-Object -First 1

    if (-not $installedExe) {
      $uninst = Get-ItemProperty 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*', 'HKLM:\Software\Microsoft\Windows\CurrentVersion\Uninstall\*' -ErrorAction SilentlyContinue |
        Where-Object { $_.DisplayName -match 'OpenCluely' -and $_.InstallLocation } | Select-Object -First 1
      if ($uninst) {
        $probe = Join-Path $uninst.InstallLocation 'opencluely.exe'
        if (Test-Path $probe) { $installedExe = $probe }
      }
    }

    Write-Ok "Installed OpenCluely ($($rel.tag_name))"

    $running = Get-Process -Name 'opencluely' -ErrorAction SilentlyContinue
    if (-not $running -and $installedExe) {
      Write-Step "Launching OpenCluely..."
      Start-Process -FilePath $installedExe
    }

    Write-Host ""
    Write-Ok "OpenCluely is ready!"
    Write-Host "  Shortcuts: Ctrl+Shift+V (Show/Hide) | Alt+R (Voice) | Ctrl+Shift+S (Snap)"
    Write-Host "  Updates: OpenCluely checks for signed updates automatically in the background."
    Write-Host ""
  } finally {
    Remove-Item -Path $tmpDir -Recurse -Force -ErrorAction SilentlyContinue
  }
}

Install-OpenCluely
