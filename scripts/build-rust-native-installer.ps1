param(
    [switch]$SkipBuild
)

# Builds V<version>\SiR-Task-Manager-Setup-<version>.exe and latest.yml.
# Attach both files to the GitHub release; the in-app updater reads latest.yml.

$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path

if (-not $SkipBuild) {
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File (Join-Path $PSScriptRoot 'build-rust-native.ps1')
    if ($LASTEXITCODE -ne 0) {
        throw "Native build failed with exit code $LASTEXITCODE."
    }
}

$manifest = Get-Content (Join-Path $repoRoot 'rust-native\Cargo.toml') -Raw
if ($manifest -notmatch '(?m)^version\s*=\s*"([^"]+)"') {
    throw 'Could not read the package version from rust-native\Cargo.toml.'
}
$version = $Matches[1]
$numeric = ($version -split '[-+]')[0]
$parts = @($numeric.Split('.') | ForEach-Object { [int]$_ })
while ($parts.Count -lt 4) { $parts += 0 }
$viVersion = ($parts[0..3] -join '.')

$makensis = (Get-Command makensis.exe -ErrorAction SilentlyContinue).Source
if (-not $makensis) {
    $candidates = @(
        (Join-Path $env:LOCALAPPDATA 'tauri\NSIS-3.13\makensis.exe'),
        (Join-Path ${env:ProgramFiles(x86)} 'NSIS\makensis.exe'),
        (Join-Path $env:ProgramFiles 'NSIS\makensis.exe')
    )
    $makensis = $candidates | Where-Object { $_ -and (Test-Path -LiteralPath $_) } | Select-Object -First 1
}
if (-not $makensis) {
    throw 'makensis.exe was not found. Install NSIS 3 (https://nsis.sourceforge.io).'
}

$sourceDirectory = Join-Path $repoRoot 'rust-native\target\release'
foreach ($required in @(
    'sir-task-manager.exe',
    'network-engine\PulseNetworkEngine.exe',
    'network-engine\WinDivert.dll',
    'network-engine\WinDivert64.sys',
    'network-engine\WinDivert-LICENSE.txt'
)) {
    if (-not (Test-Path -LiteralPath (Join-Path $sourceDirectory $required))) {
        throw "Missing build output: $required"
    }
}

$outputDirectory = Join-Path $repoRoot "V$version"
New-Item -ItemType Directory -Force -Path $outputDirectory | Out-Null
$outputFile = Join-Path $outputDirectory "SiR-Task-Manager-Setup-$version.exe"

& $makensis /V2 /INPUTCHARSET UTF8 `
    "/DVERSION=$version" `
    "/DVIVERSION=$viVersion" `
    "/DSRCDIR=$sourceDirectory" `
    "/DROOTDIR=$repoRoot" `
    "/DOUTFILE=$outputFile" `
    (Join-Path $repoRoot 'installer\sir-task-manager.nsi')
if ($LASTEXITCODE -ne 0) {
    throw "makensis failed with exit code $LASTEXITCODE."
}

$hash = (Get-FileHash -Algorithm SHA256 -LiteralPath $outputFile).Hash
Write-Host "Built $outputFile"
Write-Host "SHA-256 $hash"

# latest.yml in electron-builder's format, so the in-app updater can find,
# size-check and SHA-512-verify this installer.
$sha512 = [System.Security.Cryptography.SHA512]::Create()
$stream = [System.IO.File]::OpenRead($outputFile)
try { $sha512Base64 = [Convert]::ToBase64String($sha512.ComputeHash($stream)) } finally { $stream.Dispose(); $sha512.Dispose() }
$installerName = Split-Path -Leaf $outputFile
$installerSize = (Get-Item -LiteralPath $outputFile).Length
$releaseDate = (Get-Date).ToUniversalTime().ToString("yyyy-MM-dd'T'HH:mm:ss.fff'Z'")
$latestYml = @"
version: $version
files:
  - url: $installerName
    sha512: $sha512Base64
    size: $installerSize
path: $installerName
sha512: $sha512Base64
releaseDate: '$releaseDate'
"@
[System.IO.File]::WriteAllText((Join-Path $outputDirectory 'latest.yml'), $latestYml.Replace("`r`n", "`n") + "`n", (New-Object System.Text.UTF8Encoding $false))
Write-Host "Wrote $(Join-Path $outputDirectory 'latest.yml')"
