; SiR Task Manager installer (NSIS 3, Unicode).
; Built by scripts/build-rust-native-installer.ps1, which passes:
;   /DVERSION=1.0.0 /DVIVERSION=1.0.0.0 /DSRCDIR=<release dir> /DROOTDIR=<repo root> /DOUTFILE=<setup.exe>

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma

!include "MUI2.nsh"
!include "x64.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!define APPNAME "SiR Task Manager"
!define EXENAME "sir-task-manager.exe"
!define ENGINENAME "PulseNetworkEngine.exe"
!define PUBLISHER "SiR_KaMiKaZeE"
!define UNINSTKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SiRTaskManager"
!define APPKEY "Software\SiR Task Manager"
!define RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${APPNAME}"
OutFile "${OUTFILE}"
InstallDir "$PROGRAMFILES64\${APPNAME}"
InstallDirRegKey HKLM "${APPKEY}" "InstallDir"
RequestExecutionLevel admin
BrandingText "${APPNAME} ${VERSION}"

VIProductVersion "${VIVERSION}"
VIAddVersionKey "ProductName" "${APPNAME}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "FileDescription" "${APPNAME} Setup"
VIAddVersionKey "CompanyName" "${PUBLISHER}"
VIAddVersionKey "LegalCopyright" "${PUBLISHER}"

!define MUI_ICON "${ROOTDIR}\rust-native\assets\pulse.ico"
!define MUI_UNICON "${ROOTDIR}\rust-native\assets\pulse.ico"
!define MUI_ABORTWARNING
!define MUI_COMPONENTSPAGE_SMALLDESC
!define MUI_FINISHPAGE_RUN
!define MUI_FINISHPAGE_RUN_TEXT "Launch ${APPNAME}"
!define MUI_FINISHPAGE_RUN_FUNCTION LaunchAsUser

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_LICENSE "${ROOTDIR}\LICENSE.txt"
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "English"

; Ask a running copy to exit, wait for it, then make sure the packet engine has stopped
; so the WinDivert files can be replaced.
!macro CLOSE_RUNNING_APP
  IfFileExists "$INSTDIR\${EXENAME}" 0 +2
    ExecWait '"$INSTDIR\${EXENAME}" --sir-quit'
  StrCpy $R1 0
  ${Do}
    nsExec::ExecToStack 'cmd.exe /c tasklist /FI "IMAGENAME eq ${EXENAME}" /NH | find /I "${EXENAME}"'
    Pop $R0
    Pop $R2
    ${If} $R0 != 0
      ${Break}
    ${EndIf}
    IntOp $R1 $R1 + 1
    ${If} $R1 > 30
      nsExec::Exec 'taskkill.exe /F /IM "${EXENAME}"'
      Sleep 1500
      ${Break}
    ${EndIf}
    Sleep 500
  ${Loop}
  ; The engine exits with its parent; this only catches an orphaned copy.
  nsExec::Exec 'taskkill.exe /F /IM "${ENGINENAME}"'
  Sleep 500
!macroend

Function .onInit
  ${IfNot} ${RunningX64}
    MessageBox MB_ICONSTOP "${APPNAME} requires 64-bit Windows 10 or later."
    Abort
  ${EndIf}
  SetRegView 64
FunctionEnd

Function un.onInit
  SetRegView 64
FunctionEnd

Function LaunchAsUser
  ; Launch through Explorer so the app starts with the user's normal (non-elevated) rights.
  Exec '"$WINDIR\explorer.exe" "$INSTDIR\${EXENAME}"'
FunctionEnd

Section "!${APPNAME} (required)" SecCore
  SectionIn RO
  !insertmacro CLOSE_RUNNING_APP
  SetOutPath "$INSTDIR"
  File "${SRCDIR}\${EXENAME}"
  File "${ROOTDIR}\LICENSE.txt"
  File "${ROOTDIR}\THIRD_PARTY_NOTICES.md"
  File "${ROOTDIR}\TERMS_OF_SERVICE.md"
  File "${ROOTDIR}\PRIVACY_POLICY.md"
  ; WinDivert packet engine for per-app bandwidth caps. Identical files are skipped, so an
  ; update never has to replace a driver file Windows still has open.
  SetOutPath "$INSTDIR\network-engine"
  SetOverwrite ifdiff
  File "${SRCDIR}\network-engine\${ENGINENAME}"
  File "${SRCDIR}\network-engine\WinDivert.dll"
  File "${SRCDIR}\network-engine\WinDivert64.sys"
  File "${SRCDIR}\network-engine\WinDivert-LICENSE.txt"
  SetOverwrite on
  SetOutPath "$INSTDIR"

  WriteUninstaller "$INSTDIR\Uninstall.exe"
  WriteRegStr HKLM "${APPKEY}" "InstallDir" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayName" "${APPNAME}"
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKLM "${UNINSTKEY}" "Publisher" "${PUBLISHER}"
  WriteRegStr HKLM "${UNINSTKEY}" "DisplayIcon" "$INSTDIR\${EXENAME}"
  WriteRegStr HKLM "${UNINSTKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKLM "${UNINSTKEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKLM "${UNINSTKEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegStr HKLM "${UNINSTKEY}" "URLInfoAbout" "https://github.com/KaMiKaZeE1221/SiR-Task-Manager"
  WriteRegDWORD HKLM "${UNINSTKEY}" "NoModify" 1
  WriteRegDWORD HKLM "${UNINSTKEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKLM "${UNINSTKEY}" "EstimatedSize" "$0"
SectionEnd

Section "Start menu shortcut" SecStartMenu
  SetShellVarContext all
  CreateShortcut "$SMPROGRAMS\${APPNAME}.lnk" "$INSTDIR\${EXENAME}" "" "$INSTDIR\${EXENAME}" 0
SectionEnd

Section "Desktop shortcut" SecDesktop
  SetShellVarContext all
  CreateShortcut "$DESKTOP\${APPNAME}.lnk" "$INSTDIR\${EXENAME}" "" "$INSTDIR\${EXENAME}" 0
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecCore} "SiR Task Manager and its WinDivert packet engine for per-app bandwidth caps."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecStartMenu} "Add a Start menu shortcut."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Add a desktop shortcut."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  !insertmacro CLOSE_RUNNING_APP
  ; Undo the system-wide changes this copy made: the Task Manager replacement and a
  ; WinDivert driver service that points at this install folder.
  File "/oname=$PLUGINSDIR\uninstall-cleanup.ps1" "${ROOTDIR}\installer\uninstall-cleanup.ps1"
  nsExec::Exec '"$SYSDIR\WindowsPowerShell\v1.0\powershell.exe" -NoLogo -NoProfile -NonInteractive -ExecutionPolicy Bypass -WindowStyle Hidden -File "$PLUGINSDIR\uninstall-cleanup.ps1" -InstallDir "$INSTDIR"'
  SetShellVarContext all
  Delete "$SMPROGRAMS\${APPNAME}.lnk"
  Delete "$DESKTOP\${APPNAME}.lnk"
  DeleteRegValue HKCU "${RUNKEY}" "${APPNAME}"
  Delete "$INSTDIR\${EXENAME}"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\THIRD_PARTY_NOTICES.md"
  Delete "$INSTDIR\TERMS_OF_SERVICE.md"
  Delete "$INSTDIR\PRIVACY_POLICY.md"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir /r "$INSTDIR\network-engine"
  RMDir "$INSTDIR"
  DeleteRegKey HKLM "${UNINSTKEY}"
  DeleteRegKey HKLM "${APPKEY}"
  ; Settings in %APPDATA%\SiR Task Manager are left in place.
SectionEnd
