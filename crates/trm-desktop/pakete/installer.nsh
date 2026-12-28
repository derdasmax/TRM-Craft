; Eigene Schritte des Windows-Installers (Tauri ruft diese Makros auf).
;
; Brücke von der Electron-Version (bis 1.x): Deren Updater lädt diesen Installer und startet ihn mit
; „--updated /S --force-run“. Wir warten, bis die alte App zu ist, entfernen sie mit ihrem eigenen
; Deinstaller (Daten bleiben) und starten danach die neue.

; Schlüssel der Electron-Version: UUIDv5 aus „net.trm.craft“, wie electron-builder ihn bildet.
!define TRM_ALT "Software\24ed6563-675c-5f0b-a0b8-0b0edc1b6156"

!macro NSIS_HOOK_PREINSTALL
  ; Updates legen keine Verknüpfungen an. Wer vom MSI kommt (für alle Benutzer), hat im Benutzerordner aber noch
  ; nichts: Das ist hier eine erste Installation und braucht Symbole, die auf das neue Programm zeigen.
  ${IfNot} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    StrCpy $UpdateMode 0
  ${EndIf}
  ReadRegStr $R0 HKCU "${TRM_ALT}" "InstallLocation"
  ${If} $R0 != ""
  ${AndIf} ${FileExists} "$R0\Uninstall TRM-Craft.exe"
    DetailPrint "Warte, bis die bisherige Version ihre Server gespeichert hat ..."
    trm_warten:
    StrCpy $R1 0
    ${Do}
      ; Solange das Programm läuft, lässt Windows die Datei nicht zum Schreiben öffnen.
      ClearErrors
      FileOpen $R2 "$R0\TRM-Craft.exe" a
      ${IfNot} ${Errors}
        FileClose $R2
        Goto trm_zu
      ${EndIf}
      ${IfNot} ${FileExists} "$R0\TRM-Craft.exe"
        Goto trm_zu
      ${EndIf}
      Sleep 500
      IntOp $R1 $R1 + 1
      ${IfNot} ${Silent}
      ${AndIf} $R1 > 10
        ${ExitDo}
      ${EndIf}
    ${LoopUntil} $R1 >= 360
    MessageBox MB_RETRYCANCEL|MB_ICONEXCLAMATION "TRM-Craft läuft noch. Beende es über das Symbol neben der Uhr (Rechtsklick, Beenden), damit deine Welten gespeichert werden." /SD IDCANCEL IDRETRY trm_warten
    Abort
    trm_zu:
    DetailPrint "Entferne die bisherige Version (deine Server bleiben) ..."
    InitPluginsDir
    CopyFiles /SILENT "$R0\Uninstall TRM-Craft.exe" "$PLUGINSDIR\alt-entfernen.exe"
    ExecWait '"$PLUGINSDIR\alt-entfernen.exe" /S /KEEP_APP_DATA /currentuser _?=$R0' $R3
    DetailPrint "Bisherige Version entfernt (Code $R3)."
    RMDir "$R0"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ClearErrors
  ${GetOptions} $InstallerArgs "--force-run" $R4
  ${IfNot} ${Errors}
  ${AndIf} ${Silent}
    nsis_tauri_utils::RunAsUser "$INSTDIR\${MAINBINARYNAME}.exe" ""
  ${EndIf}
  ClearErrors
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Bei Updates und stiller Deinstallation bleiben die Daten immer erhalten.
  ${If} $UpdateMode <> 1
  ${AndIf} $PassiveMode <> 1
    MessageBox MB_YESNO|MB_ICONQUESTION "Sollen deine Server, Welten und Backups behalten werden?$\r$\n$\r$\nJa: Alles bleibt erhalten (empfohlen, falls du TRM-Craft später wieder installierst).$\r$\nNein: Alles auf diesem Windows-Laufwerk wird gelöscht (Server, Welten, Backups, Einstellungen, Java). Ein gemeinsamer Dual-Boot-Ordner bleibt unberührt." /SD IDYES IDYES trm_behalten
      RMDir /r "$APPDATA\TRM-Craft"
      RMDir /r "$LOCALAPPDATA\TRM-Craft"
    trm_behalten:
  ${EndIf}
!macroend
