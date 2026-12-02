; Eigene Schritte für den Deinstaller von TRM-Craft.
; Bei einem Update (der alte Deinstaller läuft dann im Hintergrund) wird nie gefragt oder gelöscht.
!macro customUnInstall
  ${ifNot} ${isUpdated}
    ; /SD IDYES: Bei stiller Deinstallation bleiben die Daten immer erhalten.
    MessageBox MB_YESNO|MB_ICONQUESTION "Sollen deine Server, Welten und Backups behalten werden?$\r$\n$\r$\nJa: Alles bleibt erhalten (empfohlen, falls du TRM-Craft später wieder installierst).$\r$\nNein: Alles wird gelöscht (Server, Welten, Backups, Einstellungen, Java)." /SD IDYES IDYES trm_keep_data
      RMDir /r "$APPDATA\TRM-Craft"
      RMDir /r "$LOCALAPPDATA\TRM-Craft"
    trm_keep_data:
  ${endIf}
!macroend
