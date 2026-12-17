; MarkVerse Windows Installer (Inno Setup 6)
; Builds a per-user (no UAC required by default) x64 installer with Start Menu /
; Desktop shortcuts, optional Markdown file associations, and clean uninstall.
;
; Usage (after running scripts/bundle-windows.ps1 -Release):
;   iscc /DAppVersion=0.1.0 /DOutputBaseFilename=MarkVerse-v0.1.0-windows-x64-setup scripts/windows-installer.iss

#ifndef AppVersion
  #define AppVersion "0.1.10"
#endif

#ifndef OutputBaseFilename
  #define OutputBaseFilename "MarkVerse-windows-x64-setup"
#endif

#ifndef OutputDir
  #define OutputDir "..\dist"
#endif

[Setup]
AppId={{7B6F4A1E-4C2B-4E91-9A7D-2F6C8D3E1A45}
AppName=MarkVerse
AppVersion={#AppVersion}
AppVerName=MarkVerse {#AppVersion}
AppPublisher=MarkVerse
AppPublisherURL=https://github.com/markverse-app/markverse
AppSupportURL=https://github.com/markverse-app/markverse/issues
AppUpdatesURL=https://github.com/markverse-app/markverse/releases
DefaultDirName={localappdata}\MarkVerse
DefaultGroupName=MarkVerse
DisableProgramGroupPage=yes
AllowNoIcons=yes
LicenseFile=..\LICENSE
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
SetupIconFile=..\resources\markverse.ico
UninstallDisplayIcon={app}\markverse.exe
UninstallDisplayName=MarkVerse
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern
ShowLanguageDialog=no
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog commandline
UsePreviousPrivileges=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"
Name: "associate_md"; Description: "Register MarkVerse for Markdown files (.md, .markdown, .mdown, .mkd, .mdx)"; GroupDescription: "File Associations:"
Name: "folder_context_menu"; Description: "Add ""Open with MarkVerse"" to folder context menu"; GroupDescription: "File Associations:"

[Files]
Source: "..\build\MarkVerse-windows\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\MarkVerse"; Filename: "{app}\markverse.exe"
Name: "{autodesktop}\MarkVerse"; Filename: "{app}\markverse.exe"; Tasks: desktopicon

[Registry]
; ProgId and document icon (embedded resource #2 => icon index 1 in markverse.exe)
Root: HKA; Subkey: "Software\Classes\MarkVerse.md"; ValueType: string; ValueName: ""; ValueData: "Markdown Document"; Flags: uninsdeletekey; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\MarkVerse.md"; ValueType: string; ValueName: "FriendlyTypeName"; ValueData: "Markdown Document"; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\MarkVerse.md\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\markverse.exe"",1"; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\MarkVerse.md\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\markverse.exe"" ""%1"""; Tasks: associate_md

; Applications\markverse.exe for "Open with"
Root: HKA; Subkey: "Software\Classes\Applications\markverse.exe"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "MarkVerse"; Flags: uninsdeletekey; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\Applications\markverse.exe\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\markverse.exe"",0"; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\Applications\markverse.exe\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\markverse.exe"" ""%1"""; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\Applications\markverse.exe\SupportedTypes"; ValueType: string; ValueName: ".md"; ValueData: ""; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\Applications\markverse.exe\SupportedTypes"; ValueType: string; ValueName: ".markdown"; ValueData: ""; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\Applications\markverse.exe\SupportedTypes"; ValueType: string; ValueName: ".mdown"; ValueData: ""; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\Applications\markverse.exe\SupportedTypes"; ValueType: string; ValueName: ".mkd"; ValueData: ""; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\Applications\markverse.exe\SupportedTypes"; ValueType: string; ValueName: ".mdx"; ValueData: ""; Tasks: associate_md

; OpenWithProgids for each Markdown extension
Root: HKA; Subkey: "Software\Classes\.md\OpenWithProgids"; ValueType: string; ValueName: "MarkVerse.md"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\.markdown\OpenWithProgids"; ValueType: string; ValueName: "MarkVerse.md"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\.mdown\OpenWithProgids"; ValueType: string; ValueName: "MarkVerse.md"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\.mkd\OpenWithProgids"; ValueType: string; ValueName: "MarkVerse.md"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate_md
Root: HKA; Subkey: "Software\Classes\.mdx\OpenWithProgids"; ValueType: string; ValueName: "MarkVerse.md"; ValueData: ""; Flags: uninsdeletevalue; Tasks: associate_md

; Windows Default Apps registration
Root: HKA; Subkey: "Software\MarkVerse\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "MarkVerse"; Flags: uninsdeletekey; Tasks: associate_md
Root: HKA; Subkey: "Software\MarkVerse\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "Local-first Markdown editor written in Rust and GPUI."; Tasks: associate_md
Root: HKA; Subkey: "Software\MarkVerse\Capabilities"; ValueType: string; ValueName: "ApplicationIcon"; ValueData: """{app}\markverse.exe"",0"; Tasks: associate_md
Root: HKA; Subkey: "Software\MarkVerse\Capabilities\FileAssociations"; ValueType: string; ValueName: ".md"; ValueData: "MarkVerse.md"; Tasks: associate_md
Root: HKA; Subkey: "Software\MarkVerse\Capabilities\FileAssociations"; ValueType: string; ValueName: ".markdown"; ValueData: "MarkVerse.md"; Tasks: associate_md
Root: HKA; Subkey: "Software\MarkVerse\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mdown"; ValueData: "MarkVerse.md"; Tasks: associate_md
Root: HKA; Subkey: "Software\MarkVerse\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mkd"; ValueData: "MarkVerse.md"; Tasks: associate_md
Root: HKA; Subkey: "Software\MarkVerse\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mdx"; ValueData: "MarkVerse.md"; Tasks: associate_md
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "MarkVerse"; ValueData: "Software\MarkVerse\Capabilities"; Flags: uninsdeletevalue; Tasks: associate_md

; Explorer folder & folder-background context menu (localized via GetFolderMenuLabel)
Root: HKA; Subkey: "Software\Classes\Directory\shell\MarkVerse"; ValueType: string; ValueName: ""; ValueData: "{code:GetFolderMenuLabel}"; Flags: uninsdeletekey; Tasks: folder_context_menu
Root: HKA; Subkey: "Software\Classes\Directory\shell\MarkVerse"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\markverse.exe"",0"; Tasks: folder_context_menu
Root: HKA; Subkey: "Software\Classes\Directory\shell\MarkVerse\command"; ValueType: string; ValueName: ""; ValueData: """{app}\markverse.exe"" ""%1"""; Tasks: folder_context_menu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\MarkVerse"; ValueType: string; ValueName: ""; ValueData: "{code:GetFolderMenuLabel}"; Flags: uninsdeletekey; Tasks: folder_context_menu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\MarkVerse"; ValueType: string; ValueName: "Icon"; ValueData: """{app}\markverse.exe"",0"; Tasks: folder_context_menu
Root: HKA; Subkey: "Software\Classes\Directory\Background\shell\MarkVerse\command"; ValueType: string; ValueName: ""; ValueData: """{app}\markverse.exe"" ""%V"""; Tasks: folder_context_menu

[Run]
Filename: "{app}\markverse.exe"; Description: "{cm:LaunchProgram,MarkVerse}"; Flags: nowait postinstall skipifsilent
Filename: "{app}\markverse.exe"; Flags: nowait runasoriginaluser; Check: WizardSilent

[Code]
function GetFolderMenuLabel(Param: String): String;
begin
  if (GetUILanguage and $3FF) = $04 then
    Result := '使用 MarkVerse 打开'
  else
    Result := 'Open with MarkVerse';
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  PubDesktop, UsrDesktop, PubPrograms, UsrPrograms: String;
begin
  if CurStep = ssPostInstall then
  begin
    if IsAdminInstallMode then
    begin
      PubDesktop := ExpandConstant('{commondesktop}\MarkVerse.lnk');
      UsrDesktop := ExpandConstant('{userdesktop}\MarkVerse.lnk');
      if FileExists(PubDesktop) and FileExists(UsrDesktop) then
        DeleteFile(UsrDesktop);

      PubPrograms := ExpandConstant('{commonprograms}\MarkVerse.lnk');
      UsrPrograms := ExpandConstant('{userprograms}\MarkVerse.lnk');
      if FileExists(PubPrograms) and FileExists(UsrPrograms) then
        DeleteFile(UsrPrograms);
    end;
  end;
end;
