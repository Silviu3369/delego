; Delego's own checks in its installer (M7 T7.6), included by installer.nsi through Tauri's
; `bundle > windows > nsis > installerHooks`.
; - The install folder is never a data folder: Core's default one (%LOCALAPPDATA%\Delego), or
;   any folder that holds a Delego database. Programs and data stay apart, so installing,
;   updating or uninstalling the programs never touches the data.
; - The engine installed beside the desktop is closed before its file is replaced or removed,
;   as Tauri's template does for the desktop itself; Core is made to survive being stopped.
;   A reader that was open (M10 T10.7) ends with it: Windows ends a reader's job with the
;   process that holds it.

!macro NSIS_HOOK_PREINSTALL
  ${If} $INSTDIR == "$LOCALAPPDATA\Delego"
  ${OrIf} ${FileExists} "$INSTDIR\delego.db"
    MessageBox MB_ICONSTOP|MB_OK "$INSTDIR is a Delego data folder. Choose another folder to install Delego in." /SD IDOK
    SetErrorLevel 2
    Abort
  ${EndIf}
  !insertmacro CheckIfAppIsRunning "$INSTDIR\delego-engine.exe" "Delego engine"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro CheckIfAppIsRunning "$INSTDIR\delego-engine.exe" "Delego engine"
!macroend
