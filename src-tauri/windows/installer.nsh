; Windows can't replace a program that is still running. An update starts while
; Namao is closing, and its download engine (aria2c.exe) stops a moment later,
; so wait for both before any file is copied.

!macro WaitUntilClosed file seconds
  Push $0
  Push $1
  StrCpy $1 0
  ${DoWhile} ${FileExists} "${file}"
    ClearErrors
    FileOpen $0 "${file}" a
    ${IfNot} ${Errors}
      FileClose $0
      ${ExitDo}
    ${EndIf}
    IntOp $1 $1 + 1
    ${If} $1 > ${seconds}
      ${ExitDo}
    ${EndIf}
    Sleep 1000
  ${Loop}
  ClearErrors
  Pop $1
  Pop $0
!macroend

!macro NSIS_HOOK_PREINSTALL
  ${If} $PassiveMode = 1
    !insertmacro WaitUntilClosed "$INSTDIR\${MAINBINARYNAME}.exe" 15
  ${EndIf}
  !insertmacro CheckIfAppIsRunning "$INSTDIR\${MAINBINARYNAME}.exe" "${PRODUCTNAME}"
  !insertmacro WaitUntilClosed "$INSTDIR\aria2c.exe" 15
!macroend
