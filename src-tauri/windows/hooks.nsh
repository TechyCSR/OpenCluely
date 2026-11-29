; @OpenCluely V2 NSIS installer hooks
; 1. Cleanly stops prior instances and removes legacy v1 installs before overwrite.
; 2. Verifies WebView2 runtime, Windows UI fonts (using system fonts when present), and resets onboarding state.

!macro NSIS_HOOK_PREINSTALL
  ; Stop any running app instances so files can always be overwritten cleanly
  nsExec::Exec 'taskkill /F /IM OpenCluely.exe /T'
  nsExec::Exec 'taskkill /F /IM opencluely.exe /T'
  nsExec::Exec 'taskkill /F /IM TerminalHost.exe /T'
  Sleep 450

  ; Remove legacy v1 / previous product install directories if present
  RMDir /r "$LOCALAPPDATA\Programs\OpenCluely"
  RMDir /r "$LOCALAPPDATA\TerminalHost"

  ; Verify system UI fonts exist cleanly on Windows (bundled webfont fallback covers minimal systems)
  IfFileExists "$FONTS\segoeui.ttf" 0 +2
    DetailPrint "System UI font verified (Segoe UI present)."
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; Ensure Edge WebView2 Evergreen Runtime registry presence is logged for diagnostics
  ReadRegStr $0 HKLM "SOFTWARE\WOW6432Node\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  StrCmp $0 "" 0 +3
    ReadRegStr $0 HKCU "Software\Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}" "pv"
  DetailPrint "WebView2 Runtime version: $0"

  ; Always start fresh from Onboarding -> Overlay on every install/update
  Delete "$APPDATA\dev.opencluely.app\settings.json"
  Delete "$APPDATA\opencluely\settings.json"
!macroend
