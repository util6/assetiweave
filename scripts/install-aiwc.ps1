# Standalone installer for AssetIWeave CLI (`aiwc.exe`) on Windows.
# Compatible with Windows PowerShell 5.1+ and PowerShell 7+.

Set-StrictMode -Version Latest
$ErrorActionPreference = "Stop"

$DefaultManifestUrl = "https://github.com/util6/assetiweave-releases/releases/latest/download/cli-manifest.json"
$ManifestUrl = if ($env:ASSETIWEAVE_CLI_MANIFEST_URL) { $env:ASSETIWEAVE_CLI_MANIFEST_URL } else { $DefaultManifestUrl }
$InstallDir = if ($env:ASSETIWEAVE_INSTALL_DIR) { $env:ASSETIWEAVE_INSTALL_DIR } else { Join-Path $env:LOCALAPPDATA "AssetIWeave\bin" }
$AppHome = if ($env:ASSETIWEAVE_HOME) { $env:ASSETIWEAVE_HOME } else { Join-Path $env:APPDATA "com.assetiweave.desktop" }
$NoModifyPath = ($env:ASSETIWEAVE_NO_MODIFY_PATH -eq "1")
$TargetTriple = "x86_64-pc-windows-msvc"

function Add-UserPathNative {
  param([Parameter(Mandatory = $true)][string]$Entry)

  $regKey = [Microsoft.Win32.Registry]::CurrentUser.OpenSubKey("Environment", $true)
  if ($null -eq $regKey) {
    throw "Failed to open HKCU\Environment registry key"
  }
  try {
    $rawPath = [string]$regKey.GetValue("Path", "", [Microsoft.Win32.RegistryValueOptions]::DoNotExpandEnvironmentNames)
    $normalizedEntry = $Entry.TrimEnd("\")
    $segments = @($rawPath -split ";" | Where-Object { $_ -and $_.Trim().Length -gt 0 })
    $alreadyPresent = $false
    foreach ($seg in $segments) {
      if ($seg.Trim().TrimEnd("\").ToLowerInvariant() -eq $normalizedEntry.ToLowerInvariant()) {
        $alreadyPresent = $true
        break
      }
    }
    if ($alreadyPresent) {
      return $false
    }
    $newPath = if ($segments.Count -gt 0) { ($segments + $Entry) -join ";" } else { $Entry }
    $regKey.SetValue("Path", $newPath, [Microsoft.Win32.RegistryValueKind]::ExpandString)
  } finally {
    $regKey.Dispose()
  }

  Add-Type -TypeDefinition @"
using System;
using System.Runtime.InteropServices;
public static class AiwEnvBroadcast {
  [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
  public static extern IntPtr SendMessageTimeout(
    IntPtr hWnd, uint Msg, UIntPtr wParam, string lParam,
    uint fuFlags, uint uTimeout, out UIntPtr lpdwResult);
}
"@ -ErrorAction SilentlyContinue | Out-Null

  [UIntPtr]$result = [UIntPtr]::Zero
  [void][AiwEnvBroadcast]::SendMessageTimeout(
    [IntPtr]0xffff, 0x001A, [UIntPtr]::Zero, "Environment", 0x0002, 5000, [ref]$result
  )
  return $true
}

$tempDir = Join-Path ([System.IO.Path]::GetTempPath()) ("aiwc-install-" + [Guid]::NewGuid().ToString("N"))
New-Item -ItemType Directory -Force -Path $tempDir | Out-Null
try {
  $manifest = Invoke-RestMethod -Uri $ManifestUrl -Method Get
  $version = [string]$manifest.version
  $artifact = $manifest.targets.$TargetTriple
  if (-not $version -or $null -eq $artifact) {
    throw "Manifest missing version or target '$TargetTriple'"
  }
  $artifactUrl = [string]$artifact.url
  $expectedSha = ([string]$artifact.sha256).ToLowerInvariant()
  if (-not $artifactUrl -or $expectedSha -notmatch "^[0-9a-f]{64}$") {
    throw "Manifest contains invalid url or sha256 for '$TargetTriple'"
  }

  $zipPath = Join-Path $tempDir "aiwc.zip"
  Invoke-WebRequest -Uri $artifactUrl -OutFile $zipPath -UseBasicParsing
  $actualSha = (Get-FileHash -Path $zipPath -Algorithm SHA256).Hash.ToLowerInvariant()
  if ($actualSha -ne $expectedSha) {
    throw "SHA256 mismatch: expected $expectedSha, got $actualSha"
  }

  Add-Type -AssemblyName System.IO.Compression.FileSystem
  $zip = [System.IO.Compression.ZipFile]::OpenRead($zipPath)
  $stagedBin = $null
  New-Item -ItemType Directory -Force -Path $InstallDir | Out-Null
  try {
    foreach ($entry in $zip.Entries) {
      $fullName = $entry.FullName.Replace("\", "/")
      if ($fullName.StartsWith("/") -or $fullName -match "(^|/)\.\.(/|$)") {
        throw "Unsafe zip entry path rejected: $($entry.FullName)"
      }
      if ($fullName -eq "aiwc.exe" -or $fullName -eq "./aiwc.exe") {
        if ($null -ne $stagedBin) {
          throw "Duplicate aiwc.exe entries found in archive"
        }
        $stagedBin = Join-Path $InstallDir (".aiwc.tmp." + [Guid]::NewGuid().ToString("N") + ".exe")
        [System.IO.Compression.ZipFileExtensions]::ExtractToFile($entry, $stagedBin, $true)
      }
    }
  } finally {
    $zip.Dispose()
  }

  if ($null -eq $stagedBin) {
    throw "Archive does not contain expected aiwc.exe binary"
  }

  $targetBin = Join-Path $InstallDir "aiwc.exe"
  $oldBin = Join-Path $InstallDir "aiwc.exe.old"
  if (Test-Path $oldBin) {
    Remove-Item -Force $oldBin -ErrorAction SilentlyContinue
  }
  $movedOld = $false
  if (Test-Path $targetBin) {
    Move-Item -Path $targetBin -Destination $oldBin -Force
    $movedOld = $true
  }
  try {
    Move-Item -Path $stagedBin -Destination $targetBin -Force
  } catch {
    if ($movedOld -and (Test-Path $oldBin)) {
      Move-Item -Path $oldBin -Destination $targetBin -Force
    }
    throw
  }

  $binarySha = (Get-FileHash -Path $targetBin -Algorithm SHA256).Hash.ToLowerInvariant()
  $pathUpdatedNow = $false
  if (-not $NoModifyPath) {
    $pathUpdatedNow = Add-UserPathNative -Entry $InstallDir
  }

  New-Item -ItemType Directory -Force -Path $AppHome | Out-Null
  $metaPath = Join-Path $AppHome "cli-install-meta.json"
  $pathOnce = $pathUpdatedNow
  if (Test-Path $metaPath) {
    try {
      $existing = Get-Content -Raw -Path $metaPath | ConvertFrom-Json
      if ($existing.path_auto_configured_once -eq $true) {
        $pathOnce = $true
      }
    } catch {
      # Ignore unreadable metadata and overwrite with clean standalone state.
    }
  }
  $metaObj = [ordered]@{
    schema_version = 1
    managed_by = "standalone"
    installed_version = $version
    installed_sha256 = $binarySha
    install_path = $targetBin
    path_auto_configured_once = $pathOnce
    updated_at = (Get-Date).ToUniversalTime().ToString("yyyy-MM-ddTHH:mm:ssZ")
  }
  $tmpMeta = Join-Path $AppHome (".cli-install-meta.tmp." + [Guid]::NewGuid().ToString("N"))
  [System.IO.File]::WriteAllText($tmpMeta, ($metaObj | ConvertTo-Json -Depth 4), [System.Text.UTF8Encoding]::new($false))
  Move-Item -Path $tmpMeta -Destination $metaPath -Force

  Write-Host "Installed AssetIWeave CLI $version to $targetBin"
} finally {
  if (Test-Path $tempDir) {
    Remove-Item -Recurse -Force $tempDir -ErrorAction SilentlyContinue
  }
}
