#ifndef MyAppVersion
  #define MyAppVersion "1.0.0"
#endif
#ifndef BinaryPath
  #define BinaryPath "..\..\target\release\file-manager.exe"
#endif
#ifndef ServiceBinaryPath
  #define ServiceBinaryPath "..\..\target\release\file-manager-service.exe"
#endif
#ifndef OutputDir
  #define OutputDir "..\..\dist"
#endif
#ifndef OutputBaseFilename
  #define OutputBaseFilename "file-manager-v1.0.0-windows-x86_64-setup"
#endif

[Setup]
AppId={{A7C91E42-3D58-4B9E-8F14-92B6D3C0E7A1}
AppName=File Manager
AppVersion={#MyAppVersion}
AppVerName=File Manager {#MyAppVersion}
AppPublisher=Textic
AppPublisherURL=https://github.com/Textic/TExplorer
AppSupportURL=https://github.com/Textic/TExplorer/releases
DefaultDirName={autopf}\File Manager
DefaultGroupName=File Manager
AllowNoIcons=yes
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=dialog
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputDir={#OutputDir}
OutputBaseFilename={#OutputBaseFilename}
SetupIconFile=..\..\assets\file-manager.ico
UninstallDisplayIcon={app}\file-manager.exe
Compression=lzma2/normal
LZMAUseSeparateProcess=yes
LZMANumBlockThreads=4
SolidCompression=yes
WizardStyle=modern
CloseApplications=force
RestartApplications=no
VersionInfoVersion={#MyAppVersion}.0

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked
Name: "defaultexplorer"; Description: "Set File Manager as Default Windows File Manager (reversible, HKCU)"; GroupDescription: "Windows Integration:"; Flags: unchecked
Name: "defaultexplorer\wine"; Description: "Also open File Manager when pressing Win+E"; GroupDescription: "Windows Integration:"; Flags: unchecked
Name: "prewarm"; Description: "Start File Manager minimized in background at Windows sign-in (Instant Launch)"; GroupDescription: "Windows Integration:"; Flags: unchecked
Name: "mftservice"; Description: "Install NTFS $MFT Instant Search Service (requires Administrator UAC)"; GroupDescription: "Windows Integration:"; Flags: unchecked

[Registry]
Root: HKCU; Subkey: "Software\Microsoft\Windows\CurrentVersion\Run"; ValueType: string; ValueName: "FileManagerPrewarm"; ValueData: """{app}\file-manager.exe"" --background"; Tasks: prewarm; Flags: uninsdeletevalue

[Files]
Source: "{#BinaryPath}"; DestDir: "{app}"; DestName: "file-manager.exe"; Flags: ignoreversion
Source: "{#ServiceBinaryPath}"; DestDir: "{app}"; DestName: "file-manager-service.exe"; Flags: ignoreversion
Source: "..\..\README.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\assets\file-manager.ico"; DestDir: "{app}\assets"; Flags: ignoreversion

[Icons]
Name: "{group}\File Manager"; Filename: "{app}\file-manager.exe"; IconFilename: "{app}\file-manager.exe"
Name: "{group}\{cm:UninstallProgram,File Manager}"; Filename: "{uninstallexe}"
Name: "{autodesktop}\File Manager"; Filename: "{app}\file-manager.exe"; IconFilename: "{app}\file-manager.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\file-manager-service.exe"; Parameters: "--restart-if-installed"; Flags: runhidden waituntilterminated
Filename: "{app}\file-manager-service.exe"; Parameters: "--install"; Verb: "runas"; Tasks: mftservice; Flags: shellexec runhidden waituntilterminated skipifsilent
Filename: "{app}\file-manager.exe"; Parameters: "--enable-default-explorer"; Tasks: defaultexplorer and not defaultexplorer\wine; Flags: runhidden waituntilterminated runasoriginaluser
Filename: "{app}\file-manager.exe"; Parameters: "--enable-default-explorer-win-e"; Tasks: defaultexplorer\wine; Flags: runhidden waituntilterminated runasoriginaluser
Filename: "{app}\file-manager.exe"; Description: "{cm:LaunchProgram,File Manager}"; Flags: nowait postinstall skipifsilent runasoriginaluser
Filename: "{app}\file-manager.exe"; Flags: nowait runasoriginaluser; Check: ShouldAutoRelaunch

[UninstallRun]
; Always stop/remove the optional MFT Index Service and restore Windows Explorer HKCU associations on uninstall
Filename: "{app}\file-manager-service.exe"; Parameters: "--uninstall"; RunOnceId: "RemoveIndexService"; Flags: runhidden waituntilterminated
Filename: "{app}\file-manager.exe"; Parameters: "--restore-explorer"; RunOnceId: "RestoreWindowsExplorer"; Flags: runhidden waituntilterminated

[Code]
function ShouldAutoRelaunch: Boolean;
var
  I: Integer;
begin
  Result := False;
  for I := 1 to ParamCount do
  begin
    if CompareText(ParamStr(I), '/RELAUNCH') = 0 then
    begin
      Result := True;
      Exit;
    end;
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  ExePath: String;
  ServicePath: String;
  TaskkillPath: String;
  ResultCode: Integer;
begin
  Result := '';
  ExePath := ExpandConstant('{app}\file-manager.exe');
  if FileExists(ExePath) then
  begin
    Exec(ExePath, '--stop-win-e-daemon', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  end;
  ServicePath := ExpandConstant('{app}\file-manager-service.exe');
  if FileExists(ServicePath) then
  begin
    Exec(ServicePath, '--stop', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  end;
  Sleep(300);
  { Ensure zero lingering file-manager.exe instances (secondary windows or elevated Win+E daemon)
    remain open before RestartManager runs RmGetList/RmShutdown in /VERYSILENT updates. }
  TaskkillPath := ExpandConstant('{sys}\taskkill.exe');
  if FileExists(TaskkillPath) then
  begin
    Exec(TaskkillPath, '/F /IM file-manager.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
  end;
  Sleep(400);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
var
  ExePath: String;
  TaskkillPath: String;
  ResultCode: Integer;
begin
  if CurUninstallStep = usUninstall then
  begin
    { Always remove optional Instant Launch logon pre-warm entry even if enabled later in Settings. }
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'FileManagerPrewarm');
    ExePath := ExpandConstant('{app}\file-manager.exe');
    if FileExists(ExePath) then
    begin
      Exec(ExePath, '--stop-win-e-daemon', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    end;
    { Close any background/tray file-manager.exe instance before files are removed. }
    TaskkillPath := ExpandConstant('{sys}\taskkill.exe');
    if FileExists(TaskkillPath) then
    begin
      Exec(TaskkillPath, '/F /IM file-manager.exe', '', SW_HIDE, ewWaitUntilTerminated, ResultCode);
    end;
    Sleep(300);
  end;
end;
