[CmdletBinding()]
param(
  [ValidateSet('Debug', 'Release')]
  [string]$Configuration = 'Release'
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$vsRoot = Join-Path $projectRoot '.toolchain\vs-buildtools'
$msvcRoot = Get-ChildItem -LiteralPath (Join-Path $vsRoot 'VC\Tools\MSVC') -Directory |
  Sort-Object Name -Descending | Select-Object -First 1
if (-not $msvcRoot) { throw 'The project-local Visual C++ build tools were not found.' }

$compiler = Join-Path $msvcRoot.FullName 'bin\Hostx64\x64\cl.exe'
$windowsKitsRoot = 'C:\Program Files (x86)\Windows Kits\10'
$windowsSdk = Get-ChildItem -LiteralPath (Join-Path $windowsKitsRoot 'Include') -Directory |
  Where-Object { $_.Name -match '^\d+\.\d+\.\d+\.\d+$' } |
  Sort-Object Name -Descending | Select-Object -First 1
if (-not $windowsSdk) { throw 'A Windows 10/11 SDK installation was not found.' }

$msvcInclude = Join-Path $msvcRoot.FullName 'include'
$sdkInclude = Join-Path $windowsSdk.FullName 'um'
$sdkSharedInclude = Join-Path $windowsSdk.FullName 'shared'
$sdkUcrtInclude = Join-Path $windowsSdk.FullName 'ucrt'
$sdkLibRoot = Join-Path (Join-Path $windowsKitsRoot 'Lib') $windowsSdk.Name
$sdkUmLib = Join-Path $sdkLibRoot 'um\x64'
$sdkUcrtLib = Join-Path $sdkLibRoot 'ucrt\x64'
$msvcLib = Join-Path $msvcRoot.FullName 'lib\x64'
$source = Join-Path $projectRoot 'native\network-engine\PulseNetworkEngine.cpp'
$vendor = Join-Path $projectRoot 'vendor\WinDivert'
$output = Join-Path $projectRoot "native\network-engine\build\x64\$Configuration"
New-Item -ItemType Directory -Force -Path $output | Out-Null

$arguments = @(
  '/nologo', '/EHsc', '/std:c++17', '/W4', '/WX', '/DUNICODE', '/D_UNICODE', '/MD',
  "/I$msvcInclude", "/I$sdkInclude", "/I$sdkSharedInclude", "/I$sdkUcrtInclude",
  "/I$(Join-Path $vendor 'include')"
)
if ($Configuration -eq 'Release') { $arguments += @('/O2', '/GL') }
$arguments += @(
  $source, "/Fe:$(Join-Path $output 'PulseNetworkEngine.exe')",
  '/link', "/libpath:$(Join-Path $vendor 'x64')", "/libpath:$msvcLib",
  "/libpath:$sdkUmLib", "/libpath:$sdkUcrtLib", 'WinDivert.lib', 'Ws2_32.lib', 'Iphlpapi.lib', 'Advapi32.lib'
)
if ($Configuration -eq 'Release') { $arguments += '/LTCG' }

& $compiler @arguments
if ($LASTEXITCODE -ne 0) { throw "Pulse Network Engine build failed with exit code $LASTEXITCODE." }
Copy-Item -LiteralPath (Join-Path $vendor 'x64\WinDivert.dll') -Destination $output -Force
Copy-Item -LiteralPath (Join-Path $vendor 'x64\WinDivert64.sys') -Destination $output -Force
Copy-Item -LiteralPath (Join-Path $vendor 'LICENSE') -Destination (Join-Path $output 'WinDivert-LICENSE.txt') -Force
Write-Host "Pulse Network Engine output: $output"
