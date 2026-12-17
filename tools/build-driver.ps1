[CmdletBinding()]
param(
  [ValidateSet('Debug', 'Release')]
  [string]$Configuration = 'Release'
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$toolRoot = Join-Path $projectRoot '.toolchain'
$vsRoot = Join-Path $toolRoot 'vs-buildtools'
$msvcRoot = Get-ChildItem -LiteralPath (Join-Path $vsRoot 'VC\Tools\MSVC') -Directory | Sort-Object Name -Descending | Select-Object -First 1
$kitRoot = 'C:\Program Files (x86)\Windows Kits\10'
$kitVersion = Get-ChildItem -LiteralPath (Join-Path $kitRoot 'Include') -Directory | Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'km\ntddk.h') } | Sort-Object Name -Descending | Select-Object -First 1
if (-not $msvcRoot) { throw 'The project-local Visual C++ build tools were not found.' }
if (-not $kitVersion) { throw 'The Windows Driver Kit headers were not found.' }

$compiler = Join-Path $msvcRoot.FullName 'bin\Hostx64\x64\cl.exe'
$linker = Join-Path $msvcRoot.FullName 'bin\Hostx64\x64\link.exe'
$source = Join-Path $projectRoot 'driver\PulseNet'
$output = Join-Path $projectRoot "driver\build\x64\$Configuration"
$object = Join-Path $output 'obj'
New-Item -ItemType Directory -Force -Path $object | Out-Null

$includes = @(
  (Join-Path $msvcRoot.FullName 'include'),
  (Join-Path $kitVersion.FullName 'km'),
  (Join-Path $kitVersion.FullName 'shared'),
  (Join-Path $kitVersion.FullName 'ucrt')
)
$compileArgs = @('/nologo', '/c', '/kernel', '/W4', '/WX', '/wd4201', '/wd4324', '/GS', '/Gy', '/Zc:wchar_t', '/Zc:inline', '/D_AMD64_', '/DAMD64', '/DNDIS_SUPPORT_NDIS6=1', '/DNTDDI_VERSION=0x0A000000', '/D_WIN32_WINNT=0x0A00')
if ($Configuration -eq 'Release') { $compileArgs += @('/O2', '/Ob2') } else { $compileArgs += @('/Od', '/Zi') }
foreach ($include in $includes) { $compileArgs += "/I$include" }

Push-Location $object
try {
  & $compiler @compileArgs (Join-Path $source 'Driver.c') (Join-Path $source 'Wfp.c')
  if ($LASTEXITCODE -ne 0) { throw "PulseNet compilation failed with exit code $LASTEXITCODE." }

  $library = Join-Path $kitRoot "Lib\$($kitVersion.Name)\km\x64"
  $userLibrary = Join-Path $kitRoot "Lib\$($kitVersion.Name)\um\x64"
  $linkArgs = @('/nologo', '/driver', '/subsystem:native', '/entry:DriverEntry', '/incremental:no', '/nodefaultlib', '/machine:x64', '/version:0.9', '/debug:full', '/opt:ref', '/opt:icf', "/out:$output\PulseNet.sys", "/pdb:$output\PulseNet.pdb", "/libpath:$library", "/libpath:$userLibrary", 'Driver.obj', 'Wfp.obj', 'ntoskrnl.lib', 'hal.lib', 'wmilib.lib', 'fwpkclnt.lib', 'Wdmsec.lib', 'BufferOverflowFastFailK.lib', 'Uuid.lib')
  & $linker @linkArgs
  if ($LASTEXITCODE -ne 0) { throw "PulseNet link failed with exit code $LASTEXITCODE." }
}
finally { Pop-Location }

Copy-Item -LiteralPath (Join-Path $source 'PulseNet.inf') -Destination (Join-Path $output 'PulseNet.inf') -Force
Write-Host "PulseNet development output: $output"
Write-Warning 'This local build is unsigned and must not be included in a public Pulse release.'

