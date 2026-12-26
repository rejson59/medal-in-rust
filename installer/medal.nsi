; medal — instalator Windows (NSIS 3, Unicode).
;
; Budowanie:
;   makensis /DAPP_VERSION=1.5.0 installer\medal.nsi
; Wynik: ..\dist\medal-desktop-setup.exe (obok binarek z `cargo build --release`).
;
; Co robi instalator:
;   * kopiuje medal.exe + medal-desktop.exe do %LOCALAPPDATA%\Programs\medal
;     (instalacja per-użytkownik, bez UAC),
;   * tworzy skrót w menu Start (ikona i nazwa z zasobów .exe) oraz wpis
;     w „Aplikacje i funkcje” z deinstalatorem,
;   * opcjonalnie skrót na pulpicie (domyślnie zaznaczony),
;   * deinstalator usuwa pliki, skróty i wpisy w rejestrze; o usunięcie
;     ustawień/logów/klipów pyta osobno.
;
; Ścieżki są liczone względem pliku .nsi, więc `makensis` działa niezależnie
; od katalogu roboczego.

Unicode true

!define APP_NAME "Kliper"
!define APP_EXE "medal-desktop.exe"
!define CLI_EXE "medal.exe"
!define APP_PUBLISHER "Kliper contributors"
!define APP_KEY "Software\Microsoft\Windows\CurrentVersion\Uninstall\medal"

!ifndef APP_VERSION
  !define APP_VERSION "1.5.0"
!endif

Name "${APP_NAME} ${APP_VERSION}"
OutFile "..\dist\medal-desktop-setup.exe"
InstallDir "$LOCALAPPDATA\Programs\medal"
InstallDirRegKey HKCU "Software\medal" "InstallDir"
RequestExecutionLevel user
SetCompressor /SOLID lzma
BrandingText "${APP_NAME} ${APP_VERSION}"
Icon "..\assets\medal.ico"
UninstallIcon "..\assets\medal.ico"
ShowInstDetails show
ShowUninstDetails show

!include "MUI2.nsh"
!include "LogicLib.nsh"
!include "FileFunc.nsh"

!define MUI_ICON "..\assets\medal.ico"
!define MUI_UNICON "..\assets\medal.ico"
!define MUI_ABORTWARNING
!define MUI_FINISHPAGE_RUN "$INSTDIR\${APP_EXE}"
!define MUI_FINISHPAGE_RUN_TEXT "Uruchom Kliper"

!insertmacro MUI_PAGE_WELCOME
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_COMPONENTS
!insertmacro MUI_PAGE_INSTFILES
!insertmacro MUI_PAGE_FINISH

!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

!insertmacro MUI_LANGUAGE "Polish"
!insertmacro MUI_LANGUAGE "English"

Function .onInit
  ; Aktualizacja: instaluj tam, gdzie poprzednio (użytkownik może zmienić).
  ReadRegStr $0 HKCU "Software\medal" "InstallDir"
  ${If} $0 != ""
    StrCpy $INSTDIR $0
  ${EndIf}
FunctionEnd

Section "Kliper (wymagane)" SecMain
  SectionIn RO
  SetOutPath "$INSTDIR"
  SetOverwrite on

  File "..\target\release\${CLI_EXE}"
  File "..\target\release\${APP_EXE}"
  File "..\README.md"
  File "..\config.example.toml"
  File "..\assets\medal.ico"

  ; Ikona i nazwa skrótu pochodzą z pliku .exe (zasoby wbudowane przez build.rs).
  CreateDirectory "$SMPROGRAMS\Kliper"
  CreateShortcut "$SMPROGRAMS\Kliper\Kliper.lnk" "$INSTDIR\${APP_EXE}" "" \
    "$INSTDIR\${APP_EXE}" 0 SW_SHOWNORMAL "" "Klipy z gier — bufor powtórki"
  CreateShortcut "$SMPROGRAMS\Kliper\Kliper (cicho w tle).lnk" "$INSTDIR\${APP_EXE}" \
    "--start-hidden" "$INSTDIR\${APP_EXE}" 0 SW_SHOWNORMAL "" "Start bez okna, ikona w zasobniku"
  CreateShortcut "$SMPROGRAMS\Kliper\Odinstaluj Kliper.lnk" "$INSTDIR\uninstall.exe"

  WriteUninstaller "$INSTDIR\uninstall.exe"

  WriteRegStr HKCU "Software\medal" "InstallDir" "$INSTDIR"
  WriteRegStr HKCU "Software\medal" "Version" "${APP_VERSION}"

  WriteRegStr HKCU "${APP_KEY}" "DisplayName" "${APP_NAME}"
  WriteRegStr HKCU "${APP_KEY}" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "${APP_KEY}" "Publisher" "${APP_PUBLISHER}"
  WriteRegStr HKCU "${APP_KEY}" "DisplayIcon" "$INSTDIR\${APP_EXE},0"
  WriteRegStr HKCU "${APP_KEY}" "InstallLocation" "$INSTDIR"
  WriteRegStr HKCU "${APP_KEY}" "UninstallString" '"$INSTDIR\uninstall.exe"'
  WriteRegStr HKCU "${APP_KEY}" "QuietUninstallString" '"$INSTDIR\uninstall.exe" /S'
  WriteRegDWORD HKCU "${APP_KEY}" "NoModify" 1
  WriteRegDWORD HKCU "${APP_KEY}" "NoRepair" 1

  ${GetSize} "$INSTDIR" "/S=0K" $0 $1 $2
  IntFmt $0 "0x%08X" $0
  WriteRegDWORD HKCU "${APP_KEY}" "EstimatedSize" "$0"

  ; Katalogi danych i logów (aplikacja tworzy je sama, tu są od razu).
  CreateDirectory "$LOCALAPPDATA\medal\logs"
  CreateDirectory "$LOCALAPPDATA\medal\clips"
SectionEnd

Section "Skrót na pulpicie" SecDesktop
  CreateShortcut "$DESKTOP\Kliper.lnk" "$INSTDIR\${APP_EXE}" "" "$INSTDIR\${APP_EXE}" 0 \
    SW_SHOWNORMAL "" "Klipy z gier — bufor powtórki"
SectionEnd

!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
  !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} \
    "Program Kliper (okno, zasobnik, aktualizacje) oraz narzędzie w terminalu."
  !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} \
    "Skrót „Kliper” na pulpicie z ikoną aplikacji."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
  ; Zamknij uruchomioną aplikację, żeby dało się usunąć pliki.
  ExecWait 'taskkill /IM "${APP_EXE}" /F'
  ExecWait 'taskkill /IM "${CLI_EXE}" /F'

  Delete "$INSTDIR\${APP_EXE}"
  Delete "$INSTDIR\${CLI_EXE}"
  Delete "$INSTDIR\medal.ico"
  Delete "$INSTDIR\README.md"
  Delete "$INSTDIR\config.example.toml"
  Delete "$INSTDIR\uninstall.exe"

  Delete "$SMPROGRAMS\Kliper\Kliper.lnk"
  Delete "$SMPROGRAMS\Kliper\Kliper (cicho w tle).lnk"
  Delete "$SMPROGRAMS\Kliper\Odinstaluj Kliper.lnk"
  RMDir "$SMPROGRAMS\Kliper"
  Delete "$DESKTOP\Kliper.lnk"

  DeleteRegKey HKCU "${APP_KEY}"
  DeleteRegKey HKCU "Software\medal"

  ; Ustawienia, logi i klipy zostają, chyba że użytkownik zdecyduje inaczej.
  MessageBox MB_YESNO|MB_ICONQUESTION|MB_DEFBUTTON2 \
    "Usunąć także ustawienia, logi i zapisane klipy?" IDNO keep_user_data
  RMDir /r "$APPDATA\medal"
  RMDir /r "$LOCALAPPDATA\medal"
  keep_user_data:

  RMDir "$INSTDIR"
SectionEnd
