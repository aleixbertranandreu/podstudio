; The app stays in the tray, and Windows doesn't replace a program that's running.
!macro NSIS_HOOK_PREINSTALL
  nsExec::Exec 'taskkill /F /IM podstudio.exe'
!macroend
!macro NSIS_HOOK_PREUNINSTALL
  nsExec::Exec 'taskkill /F /IM podstudio.exe'
!macroend
