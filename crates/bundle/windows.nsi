; The installer for Windows. crates/bundle calls it with these set:
;   NAME, VERSION, FILES (the folder with what is installed), ICON and OUT (the installer)
; It takes over from the installers up to 0.4, which used the same folder and the same keys.

Unicode true
ManifestDPIAware true
SetCompressor /SOLID lzma
RequestExecutionLevel user

!include "MUI2.nsh"
!include "FileFunc.nsh"
!include "LogicLib.nsh"
!include "Win\COM.nsh"
!include "Win\Propkey.nsh"

!define ID "dev.muxboard.desktop"
!define KEYS "Software\${NAME}\${NAME}"
!define UNINSTALL "Software\Microsoft\Windows\CurrentVersion\Uninstall\${NAME}"

Name "${NAME}"
OutFile "${OUT}"
InstallDir "$LOCALAPPDATA\${NAME}"
InstallDirRegKey HKCU "${KEYS}" ""
BrandingText "${NAME} ${VERSION}"
VIProductVersion "${VERSION}.0"
VIAddVersionKey "ProductName" "${NAME}"
VIAddVersionKey "FileDescription" "${NAME} installer"
VIAddVersionKey "FileVersion" "${VERSION}"
VIAddVersionKey "ProductVersion" "${VERSION}"
VIAddVersionKey "LegalCopyright" ""

!define MUI_ICON "${ICON}"
!define MUI_UNICON "${ICON}"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\muxboard-app.exe"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

; Both programs keep their files in use while they run, so they have to end first. The terminals of
; the background process end with it, which is why this asks.
!macro END_MUXBOARD
  ${If} ${FileExists} "$INSTDIR\muxboard.exe"
    MessageBox MB_OKCANCEL|MB_ICONINFORMATION "This ends every terminal that is still running in muxboard." /SD IDOK IDOK +2
    Abort
    nsExec::Exec '"$INSTDIR\muxboard.exe" stop'
    Pop $0
    ; Only the window that belongs to this folder. Its name is handed over apart from the command, as
    ; it can have an apostrophe in it.
    System::Call 'kernel32::SetEnvironmentVariable(t "MUXBOARD_WINDOW", t "$INSTDIR\muxboard-app.exe")'
    ; Get-Process does not say where a program is to this one, which has only 32 bits.
    nsExec::Exec `powershell.exe -NoProfile -NonInteractive -Command "Get-CimInstance Win32_Process | Where-Object ExecutablePath -eq $$env:MUXBOARD_WINDOW | ForEach-Object { Stop-Process $$_.ProcessId -Force -PassThru } | Wait-Process -Timeout 10"`
    Pop $0
  ${EndIf}
!macroend

; Tells Windows that the shortcut and the running window are the same app, for the taskbar and for
; notifications.
!macro BELONGS_TO_APP shortcut
  !insertmacro ComHlpr_CreateInProcInstance ${CLSID_ShellLink} ${IID_IShellLink} r0 ""
  ${If} $0 P<> 0
    ${IUnknown::QueryInterface} $0 '("${IID_IPersistFile}",.r1)'
    ${If} $1 P<> 0
      ${IPersistFile::Load} $1 '("${shortcut}", ${STGM_READWRITE})'
      ${IUnknown::QueryInterface} $0 '("${IID_IPropertyStore}",.r2)'
      ${If} $2 P<> 0
        System::Call 'Oleaut32::SysAllocString(w "${ID}") i.r3'
        System::Call '*${SYSSTRUCT_PROPERTYKEY}(${PKEY_AppUserModel_ID})p.r4'
        System::Call '*${SYSSTRUCT_PROPVARIANT}(${VT_BSTR},,&i4 $3)p.r5'
        ${IPropertyStore::SetValue} $2 '($4,$5)'
        System::Call 'Oleaut32::SysFreeString($3)'
        System::Free $4
        System::Free $5
        ${IPropertyStore::Commit} $2 ""
        ${IUnknown::Release} $2 ""
        ${IPersistFile::Save} $1 '("${shortcut}",1)'
      ${EndIf}
      ${IUnknown::Release} $1 ""
    ${EndIf}
    ${IUnknown::Release} $0 ""
  ${EndIf}
!macroend

Section
  !insertmacro END_MUXBOARD
  SetOutPath "$INSTDIR"
  ClearErrors
  File "${FILES}\muxboard-app.exe"
  File "${FILES}\muxboard.exe"
  File "${FILES}\THIRD-PARTY-NOTICES.txt"
  WriteUninstaller "$INSTDIR\uninstall.exe"
  ${If} ${Errors}
    MessageBox MB_OK|MB_ICONSTOP "The files could not be replaced. Close muxboard and try again." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}

  CreateShortcut "$SMPROGRAMS\${NAME}.lnk" "$INSTDIR\muxboard-app.exe"
  !insertmacro BELONGS_TO_APP "$SMPROGRAMS\${NAME}.lnk"

  WriteRegStr HKCU "${KEYS}" "" "$INSTDIR"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayName" "${NAME}"
  WriteRegStr HKCU "${UNINSTALL}" "DisplayIcon" '"$INSTDIR\muxboard-app.exe"'
  WriteRegStr HKCU "${UNINSTALL}" "DisplayVersion" "${VERSION}"
  WriteRegStr HKCU "${UNINSTALL}" "Publisher" "${NAME}"
  WriteRegStr HKCU "${UNINSTALL}" "InstallLocation" '"$INSTDIR"'
  WriteRegStr HKCU "${UNINSTALL}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${UNINSTALL}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINSTALL}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINSTALL}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  WriteRegDWORD HKCU "${UNINSTALL}" "EstimatedSize" $0

!if "${NAME}" == "muxboard"
  ; Up to 0.4 the window was a web page, and this is the cache of its browser.
  RMDir /r "$LOCALAPPDATA\${ID}\EBWebView"
  RMDir "$LOCALAPPDATA\${ID}"
!endif
SectionEnd

Section "Uninstall"
  !insertmacro END_MUXBOARD
  Delete "$INSTDIR\muxboard-app.exe"
  Delete "$INSTDIR\muxboard.exe"
  Delete "$INSTDIR\THIRD-PARTY-NOTICES.txt"
  Delete "$INSTDIR\uninstall.exe"
  RMDir "$INSTDIR"
  Delete "$SMPROGRAMS\${NAME}.lnk"
  Delete "$DESKTOP\${NAME}.lnk"
  DeleteRegKey HKCU "${UNINSTALL}"
  DeleteRegKey HKCU "${KEYS}"
  DeleteRegKey /ifempty HKCU "Software\${NAME}"
  ; The layout and the settings in the data folder stay, for when it is installed again.
SectionEnd
