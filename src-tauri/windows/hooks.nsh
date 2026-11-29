; OpenCluely NSIS installer hooks
; Cleanly replaces any existing OpenCluely / TerminalHost .exe installation
; and resets onboarding/preferences so every fresh install starts cleanly.

!macro NSIS_HOOK_PREINSTALL
  ; Stop any running app instances so files can always be overwritten cleanly
  nsExec::Exec 'taskkill /F /IM OpenCluely.exe /T'
  nsExec::Exec 'taskkill /F /IM opencluely.exe /T'
  nsExec::Exec 'taskkill /F /IM TerminalHost.exe /T'
  Sleep 450

  ; Remove legacy v1 / previous product install directories if present
  RMDir /r "$LOCALAPPDATA\Programs\OpenCluely"
  RMDir /r "$LOCALAPPDATA\TerminalHost"
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Always start fresh from Onboarding -> Overlay on every install/update
  Delete "$APPDATA\dev.opencluely.app\settings.json"
  Delete "$APPDATA\opencluely\settings.json"
!macroend
