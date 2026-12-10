; An update starts while the app is still closing. Ending a process that is
; already ending fails, which would stop the update, so wait up to 15 seconds
; until its program file is no longer in use.
!macro NSIS_HOOK_PREINSTALL
  ${If} $UpdateMode = 1
  ${AndIf} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    StrCpy $R8 0
    ${Do}
      ClearErrors
      FileOpen $R9 "$INSTDIR\${MAINBINARYNAME}.exe" a
      ${IfNot} ${Errors}
        FileClose $R9
        ${ExitDo}
      ${EndIf}
      Sleep 250
      IntOp $R8 $R8 + 1
    ${LoopUntil} $R8 >= 60
    ClearErrors
  ${EndIf}
!macroend
