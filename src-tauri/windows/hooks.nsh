; @OpenCluely V2 NSIS installer hooks
; 1. Cleanly stops prior instances and removes legacy v1 installs before overwrite.
; 2. Verifies WebView2 runtime and Windows UI fonts while preserving existing user settings on update.
; 3. Installs the sherpa-onnx runtime DLLs of the Nemotron offline voice model.

; `npm run fetch:sherpa-onnx` puts the 2 runtime DLLs into src-tauri\sherpa-onnx, outside the cargo
; target folder. The path is read here, when the installer script includes this file: inside a
; macro, ${__FILEDIR__} is the folder of the script that inserts the macro.
!define OPENCLUELY_SHERPA_DIR "${__FILEDIR__}\..\sherpa-onnx"
!if ! /FileExists "${OPENCLUELY_SHERPA_DIR}\sherpa-onnx-c-api.dll"
  !error "sherpa-onnx-c-api.dll is missing in ${OPENCLUELY_SHERPA_DIR}. Run: npm run fetch:sherpa-onnx"
!endif
!if ! /FileExists "${OPENCLUELY_SHERPA_DIR}\onnxruntime.dll"
  !error "onnxruntime.dll is missing in ${OPENCLUELY_SHERPA_DIR}. Run: npm run fetch:sherpa-onnx"
!endif
!if ! /FileExists "${OPENCLUELY_SHERPA_DIR}\onnxruntime-ThirdPartyNotices.txt"
  !error "The license texts are missing in ${OPENCLUELY_SHERPA_DIR}. Run: npm run fetch:sherpa-onnx"
!endif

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

  ; Keep existing user settings, keys, and onboarding state across app updates.

  ; Runtime of the Nemotron offline voice model. The app loads these DLLs only when that model is
  ; used, so it also starts without them. File replaces older copies on an update.
  SetOutPath "$INSTDIR"
  File "${OPENCLUELY_SHERPA_DIR}\sherpa-onnx-c-api.dll"
  File "${OPENCLUELY_SHERPA_DIR}\onnxruntime.dll"
  ; Their licenses ask for these texts in every copy.
  File "${OPENCLUELY_SHERPA_DIR}\sherpa-onnx-LICENSE.txt"
  File "${OPENCLUELY_SHERPA_DIR}\onnxruntime-LICENSE.txt"
  File "${OPENCLUELY_SHERPA_DIR}\onnxruntime-ThirdPartyNotices.txt"
  ; Add them to the app size that Windows shows. The installer counted only the exe.
  ${GetSize} "$INSTDIR" "/M=sherpa-onnx-c-api.dll /S=0K /G=0" $1 $2 $3
  ${GetSize} "$INSTDIR" "/M=onnxruntime.dll /S=0K /G=0" $2 $3 $4
  ReadRegDWORD $3 SHCTX "${UNINSTKEY}" "EstimatedSize"
  IntOp $3 $3 + $1
  IntOp $3 $3 + $2
  IntFmt $3 "0x%08X" $3
  WriteRegDWORD SHCTX "${UNINSTKEY}" "EstimatedSize" "$3"
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Remove the Nemotron runtime, then the install folder if it is now empty.
  Delete "$INSTDIR\sherpa-onnx-c-api.dll"
  Delete "$INSTDIR\onnxruntime.dll"
  Delete "$INSTDIR\sherpa-onnx-LICENSE.txt"
  Delete "$INSTDIR\onnxruntime-LICENSE.txt"
  Delete "$INSTDIR\onnxruntime-ThirdPartyNotices.txt"
  RMDir "$INSTDIR"
!macroend
