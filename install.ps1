<#
.SYNOPSIS
    Downloads, SHA-256 verifies, and installs the latest TExplorer release for Windows (x64).

.DESCRIPTION
    Fetches the latest release metadata from GitHub (Textic/TExplorer), downloads the Windows
    installer (or portable binary with -Portable) alongside SHA256SUMS.txt, verifies the
    SHA-256 digest before executing anything, and launches the installer.

.EXAMPLE
    irm https://raw.githubusercontent.com/Textic/TExplorer/main/install.ps1 | iex

.EXAMPLE
    & ([scriptblock]::Create((irm https://raw.githubusercontent.com/Textic/TExplorer/main/install.ps1))) -Silent

.EXAMPLE
    & ([scriptblock]::Create((irm https://raw.githubusercontent.com/Textic/TExplorer/main/install.ps1))) -Portable
#>
[CmdletBinding()]
param(
    [switch]$Silent,
    [switch]$Portable,
    [string]$Version,
    [string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'TExplorer'),
    [switch]$VerifyOnly
)

& {
    Set-StrictMode -Version Latest
    $ErrorActionPreference = 'Stop'

    function Write-Info([string]$Message) {
        Write-Host "[TExplorer] $Message" -ForegroundColor Cyan
    }

    function Write-Ok([string]$Message) {
        Write-Host "[TExplorer] $Message" -ForegroundColor Green
    }

    if ($env:OS -ne 'Windows_NT') {
        throw 'TExplorer is currently supported on Windows 10/11 (x64) only.'
    }
    if (-not [Environment]::Is64BitOperatingSystem) {
        throw 'TExplorer requires 64-bit Windows (x64).'
    }

    # Ensure TLS 1.2+ on Windows PowerShell 5.1
    try {
        [Net.ServicePointManager]::SecurityProtocol = [Net.ServicePointManager]::SecurityProtocol -bor [Net.SecurityProtocolType]::Tls12
    } catch {
        # Ignore on runtimes where ServicePointManager is managed automatically
    }

    $repo = 'Textic/TExplorer'
    $headers = @{
        'User-Agent' = 'TExplorer-Installer'
        'Accept'     = 'application/vnd.github+json'
    }

    $apiUrl = if ($Version) {
        $tag = if ($Version.StartsWith('v')) { $Version } else { "v$Version" }
        "https://api.github.com/repos/$repo/releases/tags/$tag"
    } else {
        "https://api.github.com/repos/$repo/releases/latest"
    }

    Write-Info "Checking GitHub Releases ($repo)..."
    $release = Invoke-RestMethod -Uri $apiUrl -Headers $headers -UseBasicParsing
    $tagName = [string]$release.tag_name
    if (-not $tagName) {
        throw 'Could not determine release tag from GitHub API response.'
    }

    $assetPattern = if ($Portable) {
        '^texplorer-.*-windows-x86_64\.exe$'
    } else {
        '^texplorer-.*-windows-x86_64-setup\.exe$'
    }

    $targetAsset = $release.assets | Where-Object { $_.name -match $assetPattern } | Select-Object -First 1
    if (-not $targetAsset) {
        throw "Could not find matching release asset ($assetPattern) in $tagName."
    }

    $checksumAsset = $release.assets | Where-Object { $_.name -eq 'SHA256SUMS.txt' } | Select-Object -First 1
    if (-not $checksumAsset) {
        throw "Release $tagName is missing SHA256SUMS.txt; aborting for safety."
    }

    $tempDir = Join-Path ([IO.Path]::GetTempPath()) ("texplorer-install-" + [Guid]::NewGuid().ToString('N'))
    New-Item -ItemType Directory -Path $tempDir -Force | Out-Null

    try {
        $assetName = [string]$targetAsset.name
        $assetPath = Join-Path $tempDir $assetName
        $sumsPath  = Join-Path $tempDir 'SHA256SUMS.txt'

        Write-Info "Downloading $assetName ($tagName)..."
        $prevProgress = $ProgressPreference
        try {
            $ProgressPreference = 'SilentlyContinue'
            Invoke-WebRequest -Uri $checksumAsset.browser_download_url -OutFile $sumsPath -Headers $headers -UseBasicParsing
            Invoke-WebRequest -Uri $targetAsset.browser_download_url -OutFile $assetPath -Headers $headers -UseBasicParsing
        } finally {
            $ProgressPreference = $prevProgress
        }

        Write-Info 'Verifying SHA-256 checksum against SHA256SUMS.txt...'
        $expectedHash = $null
        foreach ($line in (Get-Content -LiteralPath $sumsPath)) {
            $trimmed = $line.Trim()
            if (-not $trimmed) { continue }
            if ($trimmed -match '^([0-9a-fA-F]{64})\s+\*?(.+)$') {
                $hashCandidate = $Matches[1].ToLowerInvariant()
                $fileCandidate = $Matches[2].Trim()
                if ($fileCandidate -eq $assetName) {
                    $expectedHash = $hashCandidate
                    break
                }
            }
        }

        if (-not $expectedHash) {
            throw "SHA256SUMS.txt does not contain an entry for $assetName; aborting."
        }

        $actualHash = (Get-FileHash -LiteralPath $assetPath -Algorithm SHA256).Hash.ToLowerInvariant()
        if ($actualHash -ne $expectedHash) {
            throw "SHA-256 mismatch for $assetName!`n  Expected: $expectedHash`n  Actual:   $actualHash"
        }

        Write-Ok "SHA-256 verified ($actualHash)."

        if ($VerifyOnly) {
            Write-Ok "VerifyOnly complete for $assetName ($tagName)."
            return
        }

        if ($Portable) {
            New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
            $destExe = Join-Path $InstallDir 'texplorer.exe'
            Copy-Item -LiteralPath $assetPath -Destination $destExe -Force
            Write-Ok "Portable TExplorer $tagName installed to: $destExe"
            return
        }

        if ($Silent) {
            Write-Info "Running silent installer for TExplorer $tagName..."
            $proc = Start-Process -FilePath $assetPath -ArgumentList '/SILENT', '/CLOSEAPPLICATIONS', '/NORESTART', '/RELAUNCH' -Wait -PassThru
        } else {
            Write-Info "Launching TExplorer $tagName installer..."
            $proc = Start-Process -FilePath $assetPath -Wait -PassThru
        }

        if ($null -ne $proc -and $proc.ExitCode -ne 0) {
            throw "Installer exited with code $($proc.ExitCode)."
        }

        Write-Ok "TExplorer $tagName installation finished."
    } finally {
        if (Test-Path -LiteralPath $tempDir) {
            Remove-Item -LiteralPath $tempDir -Recurse -Force -ErrorAction SilentlyContinue
        }
    }
}
