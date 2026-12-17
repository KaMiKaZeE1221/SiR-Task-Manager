param([Parameter(Mandatory = $true)][string]$InstallDir)

# Run elevated by the uninstaller. Removes only what this install created.
$exe = Join-Path $InstallDir 'sir-task-manager.exe'

# Task Manager replacement (Image File Execution Options debugger) pointing at this copy.
$key = 'Registry::HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe'
$value = [string](Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue).Debugger
if ($value -like '*--task-manager-replacement*' -and $value -like "*$exe*") {
  Remove-ItemProperty -LiteralPath $key -Name 'Debugger' -Force -ErrorAction SilentlyContinue
}

# WinDivert driver service loaded from this install folder.
$driverPath = Join-Path $InstallDir 'network-engine\WinDivert64.sys'
$driver = Get-CimInstance Win32_SystemDriver -Filter "Name='WinDivert'" -ErrorAction SilentlyContinue
if ($driver -and ([string]$driver.PathName).EndsWith($driverPath, [StringComparison]::OrdinalIgnoreCase)) {
  & sc.exe stop WinDivert | Out-Null
  Start-Sleep -Milliseconds 500
  & sc.exe delete WinDivert | Out-Null
}

# Scheduled task that starts the packet engine without a prompt.
Unregister-ScheduledTask -TaskPath '\SiR Task Manager\' -TaskName 'Network Engine' -Confirm:$false -ErrorAction SilentlyContinue
try {
  $service = New-Object -ComObject 'Schedule.Service'
  $service.Connect()
  $folder = $service.GetFolder('\SiR Task Manager')
  if ($folder.GetTasks(1).Count -eq 0) { $service.GetFolder('\').DeleteFolder('SiR Task Manager', 0) }
} catch { }
