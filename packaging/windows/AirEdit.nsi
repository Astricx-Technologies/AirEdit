Unicode true
Name "AirEdit"
OutFile "${OUT_FILE}"
InstallDir "$LOCALAPPDATA\Programs\AirEdit"
RequestExecutionLevel user
SetCompressor /SOLID lzma
ShowInstDetails show
Icon "..\..\assets\app-icon\AirEdit.ico"
UninstallIcon "..\..\assets\app-icon\AirEdit.ico"

!define AppKey "Software\Classes\Applications\AirEdit.exe"

Page directory
Page instfiles
UninstPage uninstConfirm
UninstPage instfiles

Section "AirEdit"
  SetOutPath "$INSTDIR"
  File /oname=AirEdit.exe "${APP_BIN}"
  File "..\..\LICENSE"
  File "..\..\assets\licenses\Hugeicons.txt"
  File "..\..\assets\licenses\Material-Icon-Theme.txt"
  File "..\..\assets\licenses\JetBrains-Mono-OFL.txt"
  WriteRegStr HKCU "${AppKey}" "FriendlyAppName" "AirEdit"
  WriteRegStr HKCU "${AppKey}\DefaultIcon" "" '"$INSTDIR\AirEdit.exe",0'
  WriteRegStr HKCU "${AppKey}\shell\open\command" "" '"$INSTDIR\AirEdit.exe" -- "%1"'
  !macro Accept ext
    WriteRegStr HKCU "${AppKey}\SupportedTypes" ".${ext}" ""
  !macroend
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
  Delete "$INSTDIR\LICENSE"
  Delete "$INSTDIR\Hugeicons.txt"
  Delete "$INSTDIR\Material-Icon-Theme.txt"
  Delete "$INSTDIR\JetBrains-Mono-OFL.txt"
  Delete "$INSTDIR\Uninstall.exe"
  RMDir "$INSTDIR"
  DeleteRegKey HKCU "${AppKey}"
  DeleteRegKey HKCU "Software\Microsoft\Windows\CurrentVersion\Uninstall\AirEdit"
SectionEnd
