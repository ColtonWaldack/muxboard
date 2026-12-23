; The background process keeps muxboard.exe in use, so it has to end before the file can be
; replaced or removed. Its terminals end with it, which is why this asks.
!macro END_BACKGROUND_PROCESS
  ${If} ${FileExists} "$INSTDIR\muxboard.exe"
    MessageBox MB_OKCANCEL|MB_ICONINFORMATION "This ends every terminal that is still running in muxboard." /SD IDOK IDOK +2
    Abort
    nsExec::Exec '"$INSTDIR\muxboard.exe" stop'
    Pop $0
  ${EndIf}
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro END_BACKGROUND_PROCESS
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro END_BACKGROUND_PROCESS
!macroend
