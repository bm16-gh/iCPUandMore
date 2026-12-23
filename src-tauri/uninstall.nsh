; Windows shows this as the company in the installer's file details.
VIAddVersionKey "CompanyName" "iCPU and More"

; The words are on the left of the installer's header, so the emblem goes on the right.
!define MUI_HEADERIMAGE_RIGHT

; Updates also run the uninstaller, and those should leave everything alone.
!macro NSIS_HOOK_PREUNINSTALL
  ${If} $UpdateMode <> 1
    ; Close the app first, or it could save its files again after they're deleted.
    !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
    ; "Delete the application data" is ticked. The page's browser processes take a few seconds to end
    ; after the app does, and until then their folder can't be deleted.
    ${If} $DeleteAppDataCheckboxState = 1
      RMDir /r "$APPDATA\icpu-and-more"
      ; Tauri removes the startup entry itself. Task Manager's note that it was switched off goes only with the settings, or
      ; an upgrade that uninstalls first would switch it back on.
      DeleteRegValue HKCU "Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run" "${PRODUCTNAME}"
      ${For} $R0 1 30
        RMDir /r "$LOCALAPPDATA\${BUNDLEID}"
        ${IfNot} ${FileExists} "$LOCALAPPDATA\${BUNDLEID}\*.*"
          ${ExitFor}
        ${EndIf}
        Sleep 500
      ${Next}
    ${EndIf}
  ${EndIf}
!macroend
