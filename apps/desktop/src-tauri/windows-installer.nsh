; What Tauri's installer doesn't know about PodStudio. It installs for the whole computer, where
; only administrators can change the files: the optional driver is installed from there.

Var DriverBox
Var StartsWithWindows

; The app stays in the tray, and Windows doesn't replace a program that's running.
!macro STOP_PODSTUDIO
  nsis_tauri_utils::KillProcess "podstudio.exe"
  Pop $0
  Sleep 500
!macroend

!macro NSIS_HOOK_PREINSTALL
  !insertmacro STOP_PODSTUDIO

  ; Before 3.4 it was installed for one user, in a folder of their own.
  SetShellVarContext current
  ReadRegStr $StartsWithWindows HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "PodStudio"
  ${If} ${FileExists} "$LOCALAPPDATA\PodStudio\install.ps1"
    ${If} $LANGUAGE = 3082
      MessageBox MB_OK|MB_ICONSTOP "Antes quita la versión de pruebas anterior de PodStudio, en Configuración de Windows, Aplicaciones. Después abre este instalador otra vez." /SD IDOK
    ${Else}
      MessageBox MB_OK|MB_ICONSTOP "First remove the earlier test version of PodStudio, in Windows Settings, Apps. Then open this installer again." /SD IDOK
    ${EndIf}
    SetErrorLevel 1
    Quit
  ${EndIf}
  ${If} ${FileExists} "$LOCALAPPDATA\PodStudio\uninstall.exe"
    ; As the user: anything running as them could have changed it.
    nsis_tauri_utils::RunAsUser "$LOCALAPPDATA\PodStudio\uninstall.exe" "/S"
    Pop $0
    StrCpy $0 0
    ${DoWhile} $0 < 60
      ${IfNot} ${FileExists} "$LOCALAPPDATA\PodStudio\uninstall.exe"
        ${ExitDo}
      ${EndIf}
      Sleep 500
      IntOp $0 $0 + 1
    ${Loop}
  ${EndIf}
  SetShellVarContext all
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ${If} $StartsWithWindows != ""
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Run" "PodStudio" '"$INSTDIR\podstudio-desktop.exe" --hidden'
  ${EndIf}
!macroend

; The driver, if this version brings it. Nobody gets it without asking for it.
!macro NSIS_HOOK_PREFINISHPAGE
  Page custom DriverPage DriverPageLeave

  Function DriverPage
    ${If} $PassiveMode = 1
      Abort
    ${EndIf}
    ${IfNot} ${FileExists} "$INSTDIR\driver\PodStudioAAP.inf"
      Abort
    ${EndIf}
    SetRegView 64
    ReadRegDWORD $0 HKLM "SOFTWARE\PodStudio" "Driver"
    ${If} $0 = 1
      Abort
    ${EndIf}

    nsExec::ExecToStack '"$INSTDIR\podstudio.exe" setup driver check'
    Pop $0
    Pop $1

    ${If} $LANGUAGE = 3082
      !insertmacro MUI_HEADER_TEXT "Control de ruido" "Opcional y experimental. PodStudio ya está instalado y funciona sin esto."
      StrCpy $2 "Para cambiar el control de ruido y los ajustes de los auriculares hace falta un controlador.$\r$\n$\r$\n- Funciona dentro de Windows: si falla, el ordenador puede pararse con un pantallazo azul. Guarda tu trabajo.$\r$\n- Microsoft no lo ha firmado, así que Windows pasa a modo de prueba. Acepta también otros controladores firmados así, y algunos juegos con sistema antitrampas no se abren.$\r$\n- Si el disco está cifrado con BitLocker, ten a mano su clave de recuperación: aka.ms/myrecoverykey$\r$\n$\r$\nPuedes ponerlo o quitarlo cuando quieras en los ajustes de PodStudio."
      StrCpy $3 "Instalar también el controlador (puede tardar un minuto)"
      StrCpy $4 "Aquí no funcionaría. PodStudio dice por qué en Ajustes, Más ajustes, Partes opcionales."
      ${If} $0 = 10
        StrCpy $4 "Antes hay que desactivar el arranque seguro en los ajustes del firmware (BIOS)."
      ${EndIf}
    ${Else}
      !insertmacro MUI_HEADER_TEXT "Noise control" "Optional and experimental. PodStudio is already installed, and works without it."
      StrCpy $2 "Changing the noise control and the settings of the headphones needs a driver.$\r$\n$\r$\n- It runs inside Windows: if it fails, the computer can stop with a blue screen. Save your work.$\r$\n- Microsoft hasn't signed it, so Windows goes into test mode. It accepts other drivers signed this way too, and some games with anti-cheat don't start.$\r$\n- If the disk is encrypted with BitLocker, have its recovery key at hand: aka.ms/myrecoverykey$\r$\n$\r$\nYou can add it or remove it whenever you want in PodStudio's settings."
      StrCpy $3 "Install the driver too (it may take a minute)"
      StrCpy $4 "It wouldn't work here. PodStudio says why in Settings, More settings, Optional parts."
      ${If} $0 = 10
        StrCpy $4 "First turn Secure Boot off in the computer's firmware settings (BIOS)."
      ${EndIf}
    ${EndIf}

    nsDialogs::Create 1018
    Pop $1
    ${NSD_CreateLabel} 0 0 100% 102u $2
    Pop $1
    ${NSD_CreateCheckbox} 0 106u 100% 12u $3
    Pop $DriverBox
    ${If} $0 != 0
      EnableWindow $DriverBox 0
      ${NSD_CreateLabel} 12u 120u 95% 18u $4
      Pop $1
    ${EndIf}
    nsDialogs::Show
  FunctionEnd

  Function DriverPageLeave
    ${NSD_GetState} $DriverBox $0
    ${If} $0 <> ${BST_CHECKED}
      Return
    ${EndIf}
    nsExec::ExecToStack '"$INSTDIR\podstudio.exe" setup driver --yes'
    Pop $0
    Pop $1
    ${If} $LANGUAGE = 3082
      StrCpy $2 "El controlador está copiado. Reinicia el ordenador y conecta los auriculares."
      StrCpy $3 "El controlador no se ha instalado. PodStudio dice por qué en Ajustes, Más ajustes, Partes opcionales."
    ${Else}
      StrCpy $2 "The driver is copied. Restart the computer, and connect your headphones."
      StrCpy $3 "The driver wasn't installed. PodStudio says why in Settings, More settings, Optional parts."
    ${EndIf}
    ${If} $0 = 0
      MessageBox MB_OK|MB_ICONINFORMATION $2
    ${Else}
      MessageBox MB_OK|MB_ICONEXCLAMATION $3
    ${EndIf}
  FunctionEnd
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  !insertmacro STOP_PODSTUDIO
  ; An update leaves the optional parts where they are.
  ${If} $UpdateMode <> 1
    nsExec::ExecToStack '"$INSTDIR\podstudio.exe" setup remove --yes'
    Pop $0
    Pop $1
    ${If} $0 != 0
      MessageBox MB_OK|MB_ICONSTOP "An optional part couldn't be removed, so nothing else was.$\r$\n$\r$\n$1" /SD IDOK
      SetErrorLevel 1
      Quit
    ${EndIf}
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTUNINSTALL
  ${If} $UpdateMode <> 1
    DeleteRegKey HKCU "Software\Classes\AppUserModelId\app.podstudio.desktop"
  ${EndIf}
!macroend
