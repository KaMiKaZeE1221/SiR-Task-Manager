!macro customUnInstall
  ${ifNot} ${isUpdated}
    SetRegView 64
    ReadRegStr $0 HKLM "SOFTWARE\Microsoft\Windows NT\CurrentVersion\Image File Execution Options\taskmgr.exe" "Debugger"
    StrCmp $0 "" taskManagerCleanupDone
    File /oname=$PLUGINSDIR\pulse-task-manager-cleanup.ps1 "${BUILD_RESOURCES_DIR}\remove-task-manager-replacement.ps1"
    ExecShellWait "runas" "$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" '-NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File "$PLUGINSDIR\pulse-task-manager-cleanup.ps1"' SW_HIDE $0
    taskManagerCleanupDone:
  ${endIf}
!macroend
