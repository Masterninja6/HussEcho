; HussEcho's installer: for the current user, no admin. Its own folder and its own entry in Windows' list of apps, so it never
; touches an installed original Echo. Build: packaging/windows/build.sh. Silent: /S, without shortcuts: /NOSHORTCUTS, folder: /D=
; An update that the app starts itself (setup.rs run_update): /UPDATE waits for the app to end and leaves shortcuts alone, /P shows only
; the progress, /R starts the app again, also when it didn't work
; 31 Dec 2026: "/S /UPDATE /SWAP=update-<number> /D=<its folder>" closes and touches nothing: the new files go into that folder below
; the app's, and the app that asked for it exchanges them itself (prototype-native/src/updrun.rs, updswap.rs). ready.txt is the last step
Unicode true
ManifestDPIAware true
RequestExecutionLevel user
!ifdef FAST
  SetCompress off
!else
  SetCompressor /SOLID lzma
  SetCompressorDictSize 64
!endif
!include MUI2.nsh
!include LogicLib.nsh
!include FileFunc.nsh
!include x64.nsh
!include WinVer.nsh
!include StrFunc.nsh
${Using:StrFunc} UnStrStr

!define NAME "HussEcho"
!define UNKEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"
!define RUNKEY "Software\Microsoft\Windows\CurrentVersion\Run"

Name "${NAME}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\${NAME}"
InstallDirRegKey HKCU "Software\${NAME}" "Folder"
BrandingText "${NAME} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME} Setup"
VIAddVersionKey "CompanyName" "Huss"
VIAddVersionKey "LegalCopyright" "GPL-3.0-or-later"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
; tells the app that this setup knows /SWAP (updswap.rs `knows`)
VIAddVersionKey "Comments" "EchoSwap1"

Var Quick
Var Update
Var Restart
Var Swap

!define MUI_ICON "${ROOT}\prototype-native\echo.ico"
!define MUI_UNICON "${ROOT}\prototype-native\echo.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\EchoClip.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Start HussEcho"
!define MUI_PAGE_CUSTOMFUNCTION_PRE NotQuick
!insertmacro MUI_PAGE_LICENSE "${ROOT}\packaging\windows\notice.txt"
!define MUI_PAGE_CUSTOMFUNCTION_PRE NotQuick
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_PAGE_CUSTOMFUNCTION_PRE NotQuick
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; a program's file can't be opened for writing while it runs: $1 = 1 when one of ours is
!macro Held FILE
  ${If} $1 = 0
  ${AndIf} ${FileExists} "$INSTDIR\${FILE}"
    ClearErrors
    FileOpen $0 "$INSTDIR\${FILE}" a
    ${If} ${Errors}
      StrCpy $1 1
    ${Else}
      FileClose $0
    ${EndIf}
  ${EndIf}
!macroend
!macro WaitClosed UN
Function ${UN}WaitClosed
  StrCpy $2 0
  again:
  StrCpy $1 0
  !insertmacro Held "EchoClip.exe"
  !insertmacro Held "libmpv-2.dll"
  !insertmacro Held "tools\ffmpeg.exe"
  !insertmacro Held "tools\ffprobe.exe"
  !insertmacro Held "tools\rclone.exe"
  ${If} $1 = 0
    Goto free
  ${EndIf}
  ; an update: the app is on its way out (a clip may still be saved)
  ${If} $Update = 1
  ${AndIf} $2 < 120
    IntOp $2 $2 + 1
    Sleep 500
    Goto again
  ${EndIf}
  MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "HussEcho is running. Right-click its icon next to the clock, choose Quit, then click Retry." /SD IDCANCEL IDRETRY again
  SetErrorLevel 2
  Abort
  free:
  ClearErrors
FunctionEnd
!macroend
!insertmacro WaitClosed ""
!insertmacro WaitClosed "un."

; with /P there is nothing to click
Function NotQuick
  ${If} $Quick = 1
    Abort
  ${EndIf}
FunctionEnd

Function StartAgain
  ${If} $Restart = 1
  ${AndIf} ${FileExists} "$INSTDIR\EchoClip.exe"
    SetOutPath "$INSTDIR"
    Exec '"$INSTDIR\EchoClip.exe"'
  ${EndIf}
FunctionEnd
Function .onInstSuccess
  Call StartAgain
FunctionEnd
Function .onInstFailed
  Call StartAgain
FunctionEnd

!macro Switch NAME VAR
  StrCpy ${VAR} 0
  ClearErrors
  ${GetOptions} $0 "${NAME}" $1
  ${IfNot} ${Errors}
    StrCpy ${VAR} 1
  ${EndIf}
!macroend

Function .onInit
  ${GetParameters} $0
  !insertmacro Switch "/P" $Quick
  !insertmacro Switch "/UPDATE" $Update
  !insertmacro Switch "/R" $Restart
  ${If} $Quick = 1
    SetAutoClose true
  ${EndIf}
  ${IfNot} ${RunningX64}
  ${OrIfNot} ${AtLeastWin10}
    MessageBox MB_OK|MB_ICONSTOP "HussEcho needs 64-bit Windows 10 or 11." /SD IDOK
    Abort
  ${EndIf}
FunctionEnd

Section "Install"
  ${GetParameters} $0
  StrCpy $Swap ""
  ${GetOptions} $0 "/SWAP=" $Swap
  ClearErrors
  ${If} $Swap == ""
    Call WaitClosed
  ${Else}
    StrCpy $INSTDIR "$INSTDIR\$Swap"
    ; one that is still there is held by something, and could be a mix
    ${If} ${FileExists} "$INSTDIR\*.*"
      SetErrorLevel 2
      Abort
    ${EndIf}
  ${EndIf}
  SetOutPath "$INSTDIR"
  AllowSkipFiles off
  File "${STAGE}\EchoClip.exe"
  File "${STAGE}\libmpv-2.dll"
  File "/oname=LICENSE.txt" "${ROOT}\LICENSE"
  SetOutPath "$INSTDIR\tools"
  File "${STAGE}\tools\*.exe"
  SetOutPath "$INSTDIR\vulkan"
  File "${STAGE}\vulkan\*.*"
  SetOutPath "$INSTDIR"
  WriteUninstaller "$INSTDIR\uninstall.exe"

  ${If} $Swap != ""
    ; the version and the number of files: the app counts them again
    ${GetSize} "$INSTDIR" "/S=0B /G=1" $2 $3 $4
    ClearErrors
    FileOpen $1 "$INSTDIR\ready.txt" w
    ${IfNot} ${Errors}
      FileWrite $1 "${VERSION}$\r$\n$3"
      FileClose $1
    ${EndIf}
    SetOutPath "$TEMP"
    Return
  ${EndIf}

  ${GetParameters} $0
  ClearErrors
  ${GetOptions} $0 "/NOSHORTCUTS" $1
  ${If} ${Errors}
  ${AndIf} $Update = 0
    CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\EchoClip.exe"
    CreateShortcut "$DESKTOP\${NAME}.lnk" "$INSTDIR\EchoClip.exe"
    WriteRegDWORD HKCU "Software\${NAME}" "Shortcuts" 1
  ${EndIf}
  WriteRegStr HKCU "Software\${NAME}" "Folder" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNKEY}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNKEY}" "DisplayIcon" "$INSTDIR\EchoClip.exe"
  WriteRegStr HKCU "${UNKEY}" "Publisher" "Huss"
  WriteRegStr HKCU "${UNKEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNKEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNKEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNKEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNKEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNKEY}" "EstimatedSize" $0
SectionEnd

; clips and settings stay
Section "Uninstall"
  Call un.WaitClosed
  ; "Start with Windows" is written by the app; only this copy's own entry goes
  ReadRegStr $0 HKCU "${RUNKEY}" "Echo"
  ${UnStrStr} $1 $0 "$INSTDIR\"
  ${If} $1 != ""
    DeleteRegValue HKCU "${RUNKEY}" "Echo"
  ${EndIf}
  ReadRegDWORD $0 HKCU "Software\${NAME}" "Shortcuts"
  ${If} $0 = 1
    Delete "$SMPROGRAMS\${NAME}.lnk"
    Delete "$DESKTOP\${NAME}.lnk"
  ${EndIf}
  Delete "$INSTDIR\EchoClip.exe"
  Delete "$INSTDIR\libmpv-2.dll"
  Delete "$INSTDIR\LICENSE.txt"
  Delete "$INSTDIR\proto.log"
  Delete "$INSTDIR\tools\ffmpeg.exe"
  Delete "$INSTDIR\tools\ffprobe.exe"
  Delete "$INSTDIR\tools\rclone.exe"
  Delete "$INSTDIR\vulkan\vulkan-1.dll"
  Delete "$INSTDIR\vulkan\VulkanRT-License.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR\tools"
  RMDir "$INSTDIR\vulkan"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${UNKEY}"
  DeleteRegKey HKCU "Software\${NAME}"
SectionEnd
