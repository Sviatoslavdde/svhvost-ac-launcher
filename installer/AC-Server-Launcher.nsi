; AC Server Launcher - Classic Native Windows Setup Wizard (NSIS / MUI2)
; Standard Windows look and feel (same framework used by qBittorrent, 7-Zip, etc.)

!include "MUI2.nsh"

Unicode true
Name "AC Server Launcher"
Caption "AC Server Launcher Setup"
OutFile "..\dist\AC-Server-Launcher-Setup.exe"
InstallDir "$LOCALAPPDATA\ACServerLauncher"
InstallDirRegKey HKCU "Software\ACServerLauncher" "InstallDir"
RequestExecutionLevel user
SetCompressor zlib
ManifestDPIAware true

; Classic Windows MUI2 interface
!define MUI_ABORTWARNING
!define MUI_ICON "..\assets\app.ico"
!define MUI_UNICON "..\assets\app.ico"

; Welcome page
!define MUI_WELCOMEPAGE_TITLE "Welcome to AC Server Launcher Setup"
!define MUI_WELCOMEPAGE_TEXT "Setup will guide you through the installation of AC Server Launcher 0.5.8.$\r$\n$\r$\nFeatures included:$\r$\n- Up to 100 Police & 100 Phantoms (inside AC 250-slot cap) + custom car picker$\r$\n- Live pursuit survival timer + Top Escapes leaderboard (resets on cop touch)$\r$\n- Online throttle-lock detector (ACI_ENTITLEMENTS) + clean LEGAL_TYRES & CARS sync$\r$\n- Extra-aggressive NFS pursuit tactics (~218 km/h max) + subtle strobes & siren$\r$\n- Built-in GitHub auto-updater (1-click update & restart)$\r$\n- Instant startup & Shutoko Traffic presets up to 3000 cars$\r$\n$\r$\nClick Next to continue."
!insertmacro MUI_PAGE_WELCOME

; Components page
!insertmacro MUI_PAGE_COMPONENTS

; Directory page
!insertmacro MUI_PAGE_DIRECTORY

; Installation progress page
!insertmacro MUI_PAGE_INSTFILES

; Finish page
!define MUI_FINISHPAGE_RUN "$INSTDIR\ac-server-launcher.exe"
!define MUI_FINISHPAGE_RUN_TEXT "Launch AC Server Launcher"
!insertmacro MUI_PAGE_FINISH

; Uninstaller pages
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES

; Language
!insertmacro MUI_LANGUAGE "English"

; Version info
VIProductVersion "0.5.8.0"
VIAddVersionKey "ProductName" "AC Server Launcher"
VIAddVersionKey "FileDescription" "AC Server Launcher Setup"
VIAddVersionKey "ProductVersion" "0.5.8"
VIAddVersionKey "FileVersion" "0.5.8"
VIAddVersionKey "LegalCopyright" "AC Server Launcher"

Section "AC Server Launcher (required)" SecMain
    SectionIn RO
    SetOutPath "$INSTDIR"
    File "..\target\release\ac-server-launcher.exe"

    ; Save install path and create standard Add/Remove Programs entry
    WriteRegStr HKCU "Software\ACServerLauncher" "InstallDir" "$INSTDIR"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ACServerLauncher" "DisplayName" "AC Server Launcher"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ACServerLauncher" "DisplayVersion" "0.5.8"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ACServerLauncher" "DisplayIcon" "$INSTDIR\ac-server-launcher.exe"
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ACServerLauncher" "UninstallString" "$\"$INSTDIR\Uninstall.exe$\""
    WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ACServerLauncher" "InstallLocation" "$INSTDIR"
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ACServerLauncher" "NoModify" 1
    WriteRegDWORD HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ACServerLauncher" "NoRepair" 1

    WriteUninstaller "$INSTDIR\Uninstall.exe"
SectionEnd

Section "Start Menu Shortcut" SecStartMenu
    CreateDirectory "$SMPROGRAMS\AC Server Launcher"
    CreateShortcut "$SMPROGRAMS\AC Server Launcher\AC Server Launcher.lnk" "$INSTDIR\ac-server-launcher.exe" "" "$INSTDIR\ac-server-launcher.exe" 0
    CreateShortcut "$SMPROGRAMS\AC Server Launcher\Uninstall AC Server Launcher.lnk" "$INSTDIR\Uninstall.exe"
SectionEnd

Section "Desktop Shortcut" SecDesktop
    CreateShortcut "$DESKTOP\AC Server Launcher.lnk" "$INSTDIR\ac-server-launcher.exe" "" "$INSTDIR\ac-server-launcher.exe" 0
SectionEnd

; Component descriptions
!insertmacro MUI_FUNCTION_DESCRIPTION_BEGIN
    !insertmacro MUI_DESCRIPTION_TEXT ${SecMain} "Core AC Server Launcher executable with embedded StreetRacersPlugin (weaving street racers) and uninstaller."
    !insertmacro MUI_DESCRIPTION_TEXT ${SecStartMenu} "Creates shortcuts in the Windows Start Menu."
    !insertmacro MUI_DESCRIPTION_TEXT ${SecDesktop} "Creates a shortcut on the Windows Desktop."
!insertmacro MUI_FUNCTION_DESCRIPTION_END

Section "Uninstall"
    Delete "$INSTDIR\ac-server-launcher.exe"
    Delete "$INSTDIR\Uninstall.exe"
    Delete "$DESKTOP\AC Server Launcher.lnk"
    RMDir /r "$SMPROGRAMS\AC Server Launcher"
    RMDir "$INSTDIR"

    DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\ACServerLauncher"
    DeleteRegKey HKCU "Software\ACServerLauncher"
SectionEnd
