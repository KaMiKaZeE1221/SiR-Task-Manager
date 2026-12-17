[CmdletBinding()]
param(
  [ValidateSet('Debug', 'Release')]
  [string]$Configuration = 'Release',
  [string]$CertificateThumbprint = '',
  [string]$TimestampUrl = 'http://timestamp.digicert.com'
)

$ErrorActionPreference = 'Stop'
$projectRoot = Split-Path -Parent $PSScriptRoot
$kitRoot = 'C:\Program Files (x86)\Windows Kits\10'
$kitBin = Get-ChildItem -LiteralPath (Join-Path $kitRoot 'bin') -Directory |
  Where-Object { Test-Path -LiteralPath (Join-Path $_.FullName 'x86\Inf2Cat.exe') } |
  Sort-Object Name -Descending |
  Select-Object -First 1
if (-not $kitBin) { throw 'Windows Driver Kit signing tools were not found.' }

$inf2Cat = Join-Path $kitBin.FullName 'x86\Inf2Cat.exe'
$signTool = Join-Path $kitBin.FullName 'x64\signtool.exe'
$buildScript = Join-Path $PSScriptRoot 'build-driver.ps1'
& $buildScript -Configuration $Configuration

$buildOutput = Join-Path $projectRoot "driver\build\x64\$Configuration"
$submissionRoot = Join-Path $projectRoot 'driver\submission'
$staging = Join-Path $submissionRoot 'PulseNet'
New-Item -ItemType Directory -Force -Path $staging | Out-Null

foreach ($name in @('PulseNet.sys', 'PulseNet.inf', 'PulseNet.pdb', 'PulseNet.cat')) {
  $existing = Join-Path $staging $name
  if (Test-Path -LiteralPath $existing) { Remove-Item -LiteralPath $existing -Force }
}
Copy-Item -LiteralPath (Join-Path $buildOutput 'PulseNet.sys') -Destination $staging
Copy-Item -LiteralPath (Join-Path $buildOutput 'PulseNet.inf') -Destination $staging
Copy-Item -LiteralPath (Join-Path $buildOutput 'PulseNet.pdb') -Destination $staging

& $inf2Cat "/driver:$staging" '/os:10_X64,10_GE_X64' '/verbose'
if ($LASTEXITCODE -ne 0) { throw "Inf2Cat failed with exit code $LASTEXITCODE." }

$cabName = 'PulseNet-0.9.0-attestation.cab'
$cabPath = Join-Path $submissionRoot $cabName
$ddfPath = Join-Path $submissionRoot 'PulseNet.ddf'
if (Test-Path -LiteralPath $cabPath) { Remove-Item -LiteralPath $cabPath -Force }

$ddf = @(
  '.OPTION EXPLICIT',
  '.Set CabinetFileCountThreshold=0',
  '.Set FolderFileCountThreshold=0',
  '.Set FolderSizeThreshold=0',
  '.Set MaxCabinetSize=0',
  '.Set MaxDiskFileCount=0',
  '.Set MaxDiskSize=0',
  '.Set CompressionType=MSZIP',
  '.Set Cabinet=on',
  '.Set Compress=on',
  ".Set CabinetNameTemplate=$cabName",
  ".Set DiskDirectoryTemplate=$submissionRoot",
  '.Set DestinationDir=PulseNet',
  "`"$(Join-Path $staging 'PulseNet.inf')`"",
  "`"$(Join-Path $staging 'PulseNet.sys')`"",
  "`"$(Join-Path $staging 'PulseNet.pdb')`"",
  "`"$(Join-Path $staging 'PulseNet.cat')`""
)
Set-Content -LiteralPath $ddfPath -Value $ddf -Encoding Ascii

& "$env:SystemRoot\System32\makecab.exe" /F $ddfPath
if ($LASTEXITCODE -ne 0) { throw "MakeCab failed with exit code $LASTEXITCODE." }
if (-not (Test-Path -LiteralPath $cabPath)) { throw 'MakeCab did not create the expected submission CAB.' }

if ($CertificateThumbprint) {
  & $signTool sign /sha1 $CertificateThumbprint /fd SHA256 /tr $TimestampUrl /td SHA256 /v $cabPath
  if ($LASTEXITCODE -ne 0) { throw "SignTool failed with exit code $LASTEXITCODE." }
  & $signTool verify /pa /v $cabPath
  if ($LASTEXITCODE -ne 0) { throw "CAB signature verification failed with exit code $LASTEXITCODE." }
  Write-Host "Signed Partner Center submission: $cabPath"
} else {
  Write-Host "Unsigned Partner Center submission prepared: $cabPath"
  Write-Warning 'The CAB still needs an approved certificate signature before Partner Center submission.'
}

