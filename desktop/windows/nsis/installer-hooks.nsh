; AssetIWeave Windows NSIS installer hooks (ADR-0032).
; - Waits for exiting app handles during /UPDATE runs via Restart Manager.
; - Copies bundled aiwc.exe to %LOCALAPPDATA%\AssetIWeave\bin (with .old swap fallback).
; - Updates HKCU\Environment\Path via native Win32 Registry API preserving REG_EXPAND_SZ
;   and broadcasts WM_SETTINGCHANGE (no PowerShell invocation).
; - Removes aiwc.exe and its user PATH entry only on real uninstall ($UpdateMode != 1).

!define /ifndef ERROR_MORE_DATA 234
!define /ifndef HKEY_CURRENT_USER 0x80000001
!define /ifndef REG_SZ 1
!define /ifndef REG_EXPAND_SZ 2
!define /ifndef HWND_BROADCAST 0xFFFF
!define /ifndef WM_SETTINGCHANGE 0x001A
!define /ifndef SMTO_ABORTIFHUNG 0x0002

; Updates HKCU\Environment\Path by appending DirVar when missing (case-insensitive,
; trailing-slash normalized), preserving the existing registry value type (defaults to REG_EXPAND_SZ).
!macro _AssetIWeave_AddUserPath DirVar
  !define _aiw_add_uid ${__LINE__}
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  Push $7
  Push $8
  Push $9

  StrCpy $0 "${DirVar}"
  StrLen $2 $0
  ${If} $2 > 3
    StrCpy $3 $0 1 -1
    ${If} $3 == "\"
      IntOp $2 $2 - 1
      StrCpy $0 $0 $2
    ${EndIf}
  ${EndIf}

  ; Open or create HKCU\Environment with KEY_READ | KEY_WRITE (0x2001F).
  System::Call 'advapi32::RegCreateKeyExW(p ${HKEY_CURRENT_USER}, w "Environment", i 0, p 0, i 0, i 0x2001F, p 0, *p .r1, *i .r2) i .r3'
  ${If} $3 = 0
    StrCpy $4 ${REG_EXPAND_SZ}
    StrCpy $5 0
    System::Call 'advapi32::RegQueryValueExW(p r1, w "Path", p 0, *i .r4, p 0, *i .r5) i .r3'
    ${If} $3 = 0
    ${AndIf} $5 > 0
      IntOp $6 $5 + 4096
      System::Alloc $6
      Pop $7
      ${If} $7 != 0
        System::Call 'advapi32::RegQueryValueExW(p r1, w "Path", p 0, *i .r4, p r7, *i .r5) i .r3'
        ${If} $3 = 0
          IntOp $6 $5 / 2
          System::Call '*$7(&w$6 .r8)'
        ${Else}
          StrCpy $8 ""
        ${EndIf}
        System::Free $7
      ${Else}
        StrCpy $8 ""
      ${EndIf}
    ${Else}
      StrCpy $4 ${REG_EXPAND_SZ}
      StrCpy $8 ""
    ${EndIf}

    StrCpy $9 0
    StrCpy $6 "$8;"
    _aiw_add_scan_${_aiw_add_uid}:
      StrLen $2 $6
      ${If} $2 > 0
        StrCpy $3 0
        _aiw_add_semi_${_aiw_add_uid}:
          StrCpy $5 $6 1 $3
          ${If} $5 == ";"
          ${OrIf} $5 == ""
            Goto _aiw_add_found_${_aiw_add_uid}
          ${EndIf}
          IntOp $3 $3 + 1
          Goto _aiw_add_semi_${_aiw_add_uid}
        _aiw_add_found_${_aiw_add_uid}:
        StrCpy $7 $6 $3
        IntOp $3 $3 + 1
        StrCpy $6 $6 "" $3
        StrLen $2 $7
        ${If} $2 > 3
          StrCpy $5 $7 1 -1
          ${If} $5 == "\"
            IntOp $2 $2 - 1
            StrCpy $7 $7 $2
          ${EndIf}
        ${EndIf}
        ${If} $7 == $0
          StrCpy $9 1
          Goto _aiw_add_done_${_aiw_add_uid}
        ${EndIf}
        Goto _aiw_add_scan_${_aiw_add_uid}
      ${EndIf}
    _aiw_add_done_${_aiw_add_uid}:

    ${If} $9 = 0
      ${If} $8 == ""
        StrCpy $8 "$0"
      ${Else}
        StrCpy $5 $8 1 -1
        ${If} $5 == ";"
          StrCpy $8 "$8$0"
        ${Else}
          StrCpy $8 "$8;$0"
        ${EndIf}
      ${EndIf}
      StrLen $2 $8
      IntOp $2 $2 + 1
      IntOp $2 $2 * 2
      System::Call 'advapi32::RegSetValueExW(p r1, w "Path", i 0, i r4, w r8, i r2) i .r3'
      ${If} $3 = 0
        System::Call 'user32::SendMessageTimeoutW(p ${HWND_BROADCAST}, i ${WM_SETTINGCHANGE}, p 0, w "Environment", i ${SMTO_ABORTIFHUNG}, i 1000, *p .r5)'
      ${EndIf}
    ${EndIf}
    System::Call 'advapi32::RegCloseKey(p r1)'
  ${EndIf}

  Pop $9
  Pop $8
  Pop $7
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
  !undef _aiw_add_uid
!macroend

; Removes exact directory entry from HKCU\Environment\Path while preserving REG_EXPAND_SZ.
!macro _AssetIWeave_RemoveUserPath DirVar
  !define _aiw_rm_uid ${__LINE__}
  Push $0
  Push $1
  Push $2
  Push $3
  Push $4
  Push $5
  Push $6
  Push $7
  Push $8
  Push $9

  StrCpy $0 "${DirVar}"
  StrLen $2 $0
  ${If} $2 > 3
    StrCpy $3 $0 1 -1
    ${If} $3 == "\"
      IntOp $2 $2 - 1
      StrCpy $0 $0 $2
    ${EndIf}
  ${EndIf}

  System::Call 'advapi32::RegOpenKeyExW(p ${HKEY_CURRENT_USER}, w "Environment", i 0, i 0x2001F, *p .r1) i .r3'
  ${If} $3 = 0
    StrCpy $4 ${REG_EXPAND_SZ}
    StrCpy $5 0
    System::Call 'advapi32::RegQueryValueExW(p r1, w "Path", p 0, *i .r4, p 0, *i .r5) i .r3'
    ${If} $3 = 0
    ${AndIf} $5 > 0
      IntOp $6 $5 + 4096
      System::Alloc $6
      Pop $7
      ${If} $7 != 0
        System::Call 'advapi32::RegQueryValueExW(p r1, w "Path", p 0, *i .r4, p r7, *i .r5) i .r3'
        ${If} $3 = 0
          IntOp $6 $5 / 2
          System::Call '*$7(&w$6 .r8)'
        ${Else}
          StrCpy $8 ""
        ${EndIf}
        System::Free $7

        StrCpy $6 "$8;"
        StrCpy $8 ""
        StrCpy $9 0
        _aiw_rm_scan_${_aiw_rm_uid}:
          StrLen $2 $6
          ${If} $2 > 0
            StrCpy $3 0
            _aiw_rm_semi_${_aiw_rm_uid}:
              StrCpy $5 $6 1 $3
              ${If} $5 == ";"
              ${OrIf} $5 == ""
                Goto _aiw_rm_found_${_aiw_rm_uid}
              ${EndIf}
              IntOp $3 $3 + 1
              Goto _aiw_rm_semi_${_aiw_rm_uid}
            _aiw_rm_found_${_aiw_rm_uid}:
            StrCpy $7 $6 $3
            IntOp $3 $3 + 1
            StrCpy $6 $6 "" $3
            ${If} $7 != ""
              StrCpy $2 $7
              StrLen $5 $2
              ${If} $5 > 3
                StrCpy $3 $2 1 -1
                ${If} $3 == "\"
                  IntOp $5 $5 - 1
                  StrCpy $2 $2 $5
                ${EndIf}
              ${EndIf}
              ${If} $2 == $0
                StrCpy $9 1
              ${Else}
                ${If} $8 == ""
                  StrCpy $8 "$7"
                ${Else}
                  StrCpy $8 "$8;$7"
                ${EndIf}
              ${EndIf}
            ${EndIf}
            Goto _aiw_rm_scan_${_aiw_rm_uid}
          ${EndIf}

        ${If} $9 = 1
          StrLen $2 $8
          IntOp $2 $2 + 1
          IntOp $2 $2 * 2
          System::Call 'advapi32::RegSetValueExW(p r1, w "Path", i 0, i r4, w r8, i r2) i .r3'
          ${If} $3 = 0
            System::Call 'user32::SendMessageTimeoutW(p ${HWND_BROADCAST}, i ${WM_SETTINGCHANGE}, p 0, w "Environment", i ${SMTO_ABORTIFHUNG}, i 1000, *p .r5)'
          ${EndIf}
        ${EndIf}
      ${EndIf}
    ${EndIf}
    System::Call 'advapi32::RegCloseKey(p r1)'
  ${EndIf}

  Pop $9
  Pop $8
  Pop $7
  Pop $6
  Pop $5
  Pop $4
  Pop $3
  Pop $2
  Pop $1
  Pop $0
  !undef _aiw_rm_uid
!macroend

!macro NSIS_HOOK_PREINSTALL
  !define UniqueID ${__LINE__}

  ; In /UPDATE mode, wait for the exiting app to release its binary handle.
  ${If} $UpdateMode = 1
  ${AndIf} ${FileExists} "$INSTDIR\${MAINBINARYNAME}.exe"
    Push $0
    Push $1
    Push $2
    Push $3
    Push $R8
    Push $R9
    StrCpy $R9 0
    _aiw_wait_for_exit_${UniqueID}:
      StrCpy $1 0
      !insertmacro RestartManager_StartSession $R8
      ${If} $R8 != ""
        !insertmacro RestartManager_RegisterFile $R8 "$INSTDIR\${MAINBINARYNAME}.exe"
        ${If} $0 = 0
          System::Call 'RSTRTMGR::RmGetList(i R8, *i .r2, *i .r3, p 0, *i .r0) i .r1'
        ${EndIf}
        !insertmacro RestartManager_EndSession $R8
      ${EndIf}
      ${If} $1 = ${ERROR_MORE_DATA}
      ${AndIf} $R9 < 60
        ${IfThen} $R9 = 0 ${|} DetailPrint "Waiting for ${PRODUCTNAME} to close..." ${|}
        Sleep 250
        IntOp $R9 $R9 + 1
        Goto _aiw_wait_for_exit_${UniqueID}
      ${EndIf}
    Pop $R9
    Pop $R8
    Pop $3
    Pop $2
    Pop $1
    Pop $0
  ${EndIf}

  !undef UniqueID
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} ${FileExists} "$INSTDIR\bundled-cli\cli\aiwc.exe"
    CreateDirectory "$LOCALAPPDATA\AssetIWeave\bin"
    Delete "$LOCALAPPDATA\AssetIWeave\bin\aiwc.exe.old"
    ${If} ${FileExists} "$LOCALAPPDATA\AssetIWeave\bin\aiwc.exe"
      Rename "$LOCALAPPDATA\AssetIWeave\bin\aiwc.exe" "$LOCALAPPDATA\AssetIWeave\bin\aiwc.exe.old"
    ${EndIf}
    CopyFiles /SILENT "$INSTDIR\bundled-cli\cli\aiwc.exe" "$LOCALAPPDATA\AssetIWeave\bin\aiwc.exe"
    Delete "$LOCALAPPDATA\AssetIWeave\bin\aiwc.exe.old"
    !insertmacro _AssetIWeave_AddUserPath "$LOCALAPPDATA\AssetIWeave\bin"
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ; Only remove aiwc.exe and user PATH entry on real uninstall, never during upgrades.
  ${If} $UpdateMode != 1
    Delete "$LOCALAPPDATA\AssetIWeave\bin\aiwc.exe"
    Delete "$LOCALAPPDATA\AssetIWeave\bin\aiwc.exe.old"
    RMDir "$LOCALAPPDATA\AssetIWeave\bin"
    !insertmacro _AssetIWeave_RemoveUserPath "$LOCALAPPDATA\AssetIWeave\bin"
  ${EndIf}
!macroend
