; Instalador de SliverDown Native 1.3.0 (NSIS 3)
; Instalación por usuario (sin permisos de administrador) en %LOCALAPPDATA%\Programs\SliverDown
; Compilar:  makensis.exe instalador.nsi   (con SliverDown.exe, yt-dlp.exe, LEEME.txt y SliverDown.ico en la misma carpeta)

Unicode true

!define APP_NAME "SliverDown"
!define APP_VERSION "1.3.0"
!define APP_EXE "SliverDown.exe"
!define UNINST_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\SliverDown"

!include "MUI2.nsh"
!include "FileFunc.nsh"

Name "${APP_NAME} ${APP_VERSION}"
Caption "Instalador de ${APP_NAME} ${APP_VERSION}"
BrandingText "${APP_NAME} ${APP_VERSION}"
OutFile "SliverDown-Native-1.3.0-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\SliverDown"
InstallDirRegKey HKCU "${UNINST_KEY}" "InstallLocation"
RequestExecutionLevel user
SetCompressor /SOLID lzma

VIProductVersion "1.3.0.0"
VIAddVersionKey /LANG=1034 "ProductName" "${APP_NAME}"
VIAddVersionKey /LANG=1034 "FileDescription" "Instalador de ${APP_NAME} ${APP_VERSION}"
VIAddVersionKey /LANG=1034 "CompanyName" "${APP_NAME}"
VIAddVersionKey /LANG=1034 "FileVersion" "${APP_VERSION}"
VIAddVersionKey /LANG=1034 "ProductVersion" "${APP_VERSION}"

!define MUI_ICON "SliverDown.ico"
!define MUI_UNICON "SliverDown.ico"
!define MUI_ABORTWARNING
!define MUI_WELCOMEPAGE_TITLE "Instalador de ${APP_NAME} ${APP_VERSION}"
!define MUI_WELCOMEPAGE_TEXT "SliverDown es un reproductor y descargador de música para Windows (Rust + egui, sin WebView).$\r$\n$\r$\nSe instalará en tu carpeta de usuario, sin pedir permisos de administrador.$\r$\n$\r$\nTu música, playlists y ajustes se guardan en %APPDATA%\SliverDown."
!define MUI_DIRECTORYPAGE_TEXT_TOP "Elige la carpeta donde instalar ${APP_NAME}."
!define MUI_FINISHPAGE_TITLE "${APP_NAME} ${APP_VERSION} instalado"
!define MUI_FINISHPAGE_TEXT "${APP_NAME} se instaló correctamente.$\r$\n$\r$\nSe crearon accesos directos en el Escritorio y en el Menú Inicio, y aparece en Agregar o quitar programas.$\r$\n$\r$\nTu música, playlists y ajustes se guardan en %APPDATA%\SliverDown y no se borran al desinstalar."
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Ejecutar ${APP_NAME} ahora"
!define MUI_FINISHPAGE_NOREBOOTSUPPORT

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "Spanish"

Section "SliverDown" SecMain
  SectionIn RO
  SetShellVarContext current
  SetOutPath "$INSTDIR"
  SetOverwrite on
  File "SliverDown.exe"
  File "yt-dlp.exe"
  File "LEEME.txt"
  File "SliverDown.ico"
  WriteUninstaller "$INSTDIR\Uninstall.exe"

  CreateShortcut "$DESKTOP\SliverDown.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\SliverDown.ico" 0
  CreateDirectory "$SMPROGRAMS\SliverDown"
  CreateShortcut "$SMPROGRAMS\SliverDown\SliverDown.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\SliverDown.ico" 0
  CreateShortcut "$SMPROGRAMS\SliverDown\Desinstalar SliverDown.lnk" "$INSTDIR\Uninstall.exe" "" "$INSTDIR\Uninstall.exe" 0

  WriteRegStr HKCU "${UNINST_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${UNINST_KEY}" "Publisher" "${APP_NAME}"
  WriteRegStr HKCU "${UNINST_KEY}" "DisplayIcon" "$INSTDIR\SliverDown.ico"
  WriteRegStr HKCU "${UNINST_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${UNINST_KEY}" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "${UNINST_KEY}" "QuietUninstallString" '"$INSTDIR\Uninstall.exe" /S'
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${UNINST_KEY}" "NoRepair" 1
  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${UNINST_KEY}" "EstimatedSize" "$0"
SectionEnd

Function un.onInit
  SetShellVarContext current
FunctionEnd

Section "Uninstall"
  ; Cerrar SliverDown si está abierto para poder borrar el exe
  nsExec::Exec 'taskkill /IM ${APP_EXE} /F'
  Pop $0

  Delete "$INSTDIR\SliverDown.exe"
  Delete "$INSTDIR\yt-dlp.exe"
  Delete "$INSTDIR\LEEME.txt"
  Delete "$INSTDIR\SliverDown.ico"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"

  Delete "$DESKTOP\SliverDown.lnk"
  Delete "$SMPROGRAMS\SliverDown\SliverDown.lnk"
  Delete "$SMPROGRAMS\SliverDown\Desinstalar SliverDown.lnk"
  RMDir "$SMPROGRAMS\SliverDown"

  DeleteRegKey HKCU "${UNINST_KEY}"
  ; Los datos del usuario (%APPDATA%\SliverDown) no se tocan
SectionEnd
