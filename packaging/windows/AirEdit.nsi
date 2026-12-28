Unicode true
Name "AirEdit"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\AirEdit"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show
!include "MUI2.nsh"
!define MUI_ICON "..\..\assets\app-icon\AirEdit.ico"
!define MUI_UNICON "..\..\assets\app-icon\AirEdit.ico"
!define MUI_HEADERIMAGE
!define MUI_HEADERIMAGE_BITMAP "header.bmp"
!define MUI_WELCOMEFINISHPAGE_BITMAP "finish.bmp"
!define MUI_ABORTWARNING
!define AppKey "Software\Classes\Applications\AirEdit.exe"
BrandingText "AirEdit  ${APP_VERSION}"

!define MUI_PAGE_HEADER_TEXT "Install AirEdit"
!define MUI_PAGE_HEADER_SUBTEXT "Windows x64  /  Version ${APP_VERSION}"
!define MUI_DIRECTORYPAGE_TEXT_TOP "AirEdit will be installed for your Windows account.$\r$\nOpen it from the Start menu after installation."
!define MUI_DIRECTORYPAGE_TEXT_DESTINATION "Installation folder"
!insertmacro MUI_PAGE_DIRECTORY
!insertmacro MUI_PAGE_INSTFILES
!define MUI_FINISHPAGE_TITLE "AirEdit is installed"
!define MUI_FINISHPAGE_TEXT "Open AirEdit from the Start menu. You can also right-click a text file and choose Open with, then AirEdit."
!define MUI_FINISHPAGE_LINK "Read the installation guide (PDF)"
!define MUI_FINISHPAGE_LINK_LOCATION "$INSTDIR\Installation Guide.pdf"
!insertmacro MUI_PAGE_FINISH
!insertmacro MUI_UNPAGE_CONFIRM
!insertmacro MUI_UNPAGE_INSTFILES
!insertmacro MUI_LANGUAGE "English"

Section "AirEdit"
  SetOutPath "$INSTDIR"
  File /oname=AirEdit.exe "${APP_BIN}"
  File "/oname=Installation Guide.pdf" "..\guides\AirEdit-Windows-Guide.pdf"
  File "..\..\LICENSE"
  File "..\..\assets\licenses\Hugeicons.txt"
  File "..\..\assets\licenses\Material-Icon-Theme.txt"
  File "..\..\assets\licenses\Devicon.txt"
  File "..\..\assets\licenses\JetBrains-Mono-OFL.txt"
  WriteRegStr HKCU "${AppKey}" "FriendlyAppName" "AirEdit"
  WriteRegStr HKCU "${AppKey}\DefaultIcon" "" '"$INSTDIR\AirEdit.exe",0'
  WriteRegStr HKCU "${AppKey}\shell\open\command" "" '"$INSTDIR\AirEdit.exe" -- "%1"'
  !macro Accept ext
    WriteRegStr HKCU "${AppKey}\SupportedTypes" ".${ext}" ""
  !macroend
  !insertmacro Accept bat
  !insertmacro Accept cmd
  !insertmacro Accept txt
  !insertmacro Accept md
  !insertmacro Accept log
  !insertmacro Accept json
  !insertmacro Accept xml
  !insertmacro Accept csv
  !insertmacro Accept tsv
  !insertmacro Accept toml
  !insertmacro Accept yaml
  !insertmacro Accept yml
  !insertmacro Accept ini
  !insertmacro Accept sql
  !insertmacro Accept py
  !insertmacro Accept rs
  !insertmacro Accept java
  !insertmacro Accept c
  !insertmacro Accept h
  !insertmacro Accept cpp
  !insertmacro Accept js
  !insertmacro Accept ts
  !insertmacro Accept html
  !insertmacro Accept css
  WriteUninstaller "$INSTDIR\Uninstall.exe"
  CreateShortCut "$SMPROGRAMS\AirEdit.lnk" "$INSTDIR\AirEdit.exe"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AirEdit" "DisplayName" "AirEdit"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AirEdit" "DisplayVersion" "${APP_VERSION}"
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AirEdit" "UninstallString" '"$INSTDIR\Uninstall.exe"'
  WriteRegStr HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AirEdit" "DisplayIcon" "$INSTDIR\AirEdit.exe"
SectionEnd

Section "Uninstall"
  Delete "$SMPROGRAMS\AirEdit.lnk"
  Delete "$INSTDIR\AirEdit.exe"
  Delete "$INSTDIR\Installation Guide.pdf"
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\Hugeicons.txt"
  Delete "$INSTDIR\Material-Icon-Theme.txt"
  Delete "$INSTDIR\Devicon.txt"
  Delete "$INSTDIR\JetBrains-Mono-OFL.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${AppKey}"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AirEdit"
SectionEnd
