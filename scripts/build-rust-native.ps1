param(
    [switch]$Debug
)

# Builds the native SiR Task Manager and copies the WinDivert network engine beside it,
# so bandwidth caps work from the build folder exactly as they do once installed.

$ErrorActionPreference = 'Stop'
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot '..')).Path
$manifest = Join-Path $repoRoot 'rust-native\Cargo.toml'
$engineSource = Join-Path $repoRoot 'native\network-engine\build\x64\Release'
$engineFiles = @('PulseNetworkEngine.exe', 'WinDivert.dll', 'WinDivert64.sys', 'WinDivert-LICENSE.txt')
# SHA-256 of the official signed WinDivert 2.2.2 x64 driver; the app checks the same hash.
$winDivertSha256 = '8DA085332782708D8767BCACE5327A6EC7283C17CFB85E40B03CD2323A90DDC2'

foreach ($file in $engineFiles) {
    if (-not (Test-Path -LiteralPath (Join-Path $engineSource $file))) {
        throw "Missing network engine file: native\network-engine\build\x64\Release\$file"
    }
}
$driverHash = (Get-FileHash -Algorithm SHA256 -LiteralPath (Join-Path $engineSource 'WinDivert64.sys')).Hash
if ($driverHash -ne $winDivertSha256) {
    throw "WinDivert64.sys is not the official signed WinDivert 2.2.2 driver (SHA-256 $driverHash)."
}

$cargoArguments = @('build', '--manifest-path', $manifest)
if (-not $Debug) {
    $cargoArguments += '--release'
}
& cargo @cargoArguments
if ($LASTEXITCODE -ne 0) {
    throw "Native Rust build failed with exit code $LASTEXITCODE."
}

$profile = if ($Debug) { 'debug' } else { 'release' }
$outputDirectory = Join-Path $repoRoot "rust-native\target\$profile"
$engineOutput = Join-Path $outputDirectory 'network-engine'
New-Item -ItemType Directory -Force -Path $engineOutput | Out-Null
foreach ($file in $engineFiles) {
    Copy-Item -LiteralPath (Join-Path $engineSource $file) -Destination $engineOutput -Force
}

$executable = Join-Path $outputDirectory 'sir-task-manager.exe'
Write-Host "Built $executable"
Write-Host "Copied the WinDivert network engine to $engineOutput"
