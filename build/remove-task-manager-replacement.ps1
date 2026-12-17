$key = 'Registry::HKEY_LOCAL_MACHINE\SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe'
$value = (Get-ItemProperty -LiteralPath $key -ErrorAction SilentlyContinue).Debugger
if ([string]$value -like '*--task-manager-replacement*') {
  Remove-ItemProperty -LiteralPath $key -Name 'Debugger' -Force -ErrorAction SilentlyContinue
}
