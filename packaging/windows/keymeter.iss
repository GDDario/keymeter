#ifndef AppVersion
  #error AppVersion is required
#endif
#ifndef SourceDir
  #error SourceDir is required
#endif

[Setup]
AppId={{D7D3475C-4C16-48FC-AB77-68B8BB2D3551}
AppName=KeyMeter
AppVersion={#AppVersion}
AppPublisher=The KeyMeter contributors
AppPublisherURL=https://github.com/GDDario/keymeter
DefaultDirName={localappdata}\Programs\KeyMeter
DisableProgramGroupPage=yes
UninstallDisplayName=KeyMeter
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
OutputBaseFilename=keymeter-{#AppVersion}-windows-x86_64-setup
ChangesEnvironment=yes
CloseApplications=no
WizardStyle=modern

[Files]
Source: "{#SourceDir}\keymeter.exe"; DestDir: "{app}"
Source: "{#SourceDir}\LICENSE-MIT"; DestDir: "{app}"
Source: "{#SourceDir}\LICENSE-APACHE"; DestDir: "{app}"
Source: "{#SourceDir}\THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"

[Tasks]
Name: addtopath; Description: "Add keymeter to my PATH"

[Messages]
FinishedLabelNoIcons=Setup has finished installing KeyMeter. Run keymeter start to begin counting, including after an upgrade.

[Code]
const
  EnvKey = 'Environment';
  StopMessage = 'The final save was not confirmed. Nothing was changed. Running the installer again is safe.';

function SameEntry(Entry, AppDir: String): Boolean;
begin
  while Length(Entry) > 0 do begin
    if Entry[Length(Entry)] <> '\' then Break;
    Delete(Entry, Length(Entry), 1);
  end;
  while Length(AppDir) > 0 do begin
    if AppDir[Length(AppDir)] <> '\' then Break;
    Delete(AppDir, Length(AppDir), 1);
  end;
  Result := CompareText(Entry, AppDir) = 0;
end;

function WithoutApp(Path, AppDir: String; var Found: Boolean): String;
var
  Entry: String;
  P: Integer;
  First: Boolean;
begin
  Result := '';
  Found := False;
  First := True;
  while True do begin
    P := Pos(';', Path);
    if P = 0 then begin
      Entry := Path;
      Path := '';
    end else begin
      Entry := Copy(Path, 1, P - 1);
      Delete(Path, 1, P);
    end;
    if SameEntry(Entry, AppDir) then
      Found := True
    else begin
      if not First then Result := Result + ';';
      Result := Result + Entry;
      First := False;
    end;
    if P = 0 then Break;
  end;
end;

procedure UpdatePath(Add: Boolean);
var
  Path, Cleaned, AppDir: String;
  Found: Boolean;
begin
  AppDir := ExpandConstant('{app}');
  if not RegQueryStringValue(HKCU, EnvKey, 'Path', Path) then Path := '';
  Cleaned := WithoutApp(Path, AppDir, Found);
  if Add then begin
    if not Found then begin
      if Path <> '' then Path := Path + ';';
      Path := Path + AppDir;
    end;
    if not RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Path) then
      RaiseException('Could not update the user PATH.');
  end else if Found then begin
    if not RegWriteExpandStringValue(HKCU, EnvKey, 'Path', Cleaned) then
      RaiseException('Could not update the user PATH.');
  end;
end;

function StopMonitor: Boolean;
var
  ExitCode: Integer;
  Exe: String;
begin
  Exe := ExpandConstant('{app}\keymeter.exe');
  Result := not FileExists(Exe);
  if not Result then
    Result := Exec(Exe, 'stop', '', SW_HIDE, ewWaitUntilTerminated, ExitCode) and (ExitCode = 0);
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  Result := '';
  if not StopMonitor then Result := StopMessage;
end;

procedure CurStepChanged(CurStep: TSetupStep);
begin
  if (CurStep = ssPostInstall) and WizardIsTaskSelected('addtopath') then UpdatePath(True);
end;

function InitializeUninstall: Boolean;
begin
  Result := StopMonitor;
  if not Result then SuppressibleMsgBox(StopMessage, mbError, MB_OK, IDOK);
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then UpdatePath(False);
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent then
    MsgBox('Statistics remain in ' + ExpandConstant('{localappdata}\keymeter') + '.', mbInformation, MB_OK);
end;
