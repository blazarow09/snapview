; Built by build.ps1, which passes Version and Exe.

; A test build can use another name to stay apart from the installed app.
#ifndef AppName
  #define AppName "SnapView"
#endif

[Setup]
AppId=blazarow09.{#AppName}
AppName={#AppName}
AppVersion={#Version}
AppVerName={#AppName} {#Version}
AppPublisher=blazarow09
AppPublisherURL=https://github.com/blazarow09/snapview
VersionInfoVersion={#Version}
; For the current user only, so there is no administrator prompt.
PrivilegesRequired=lowest
DefaultDirName={autopf}\{#AppName}
DisableDirPage=auto
DisableProgramGroupPage=yes
DisableReadyPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.22000
Compression=lzma2/max
SolidCompression=yes
WizardStyle=modern dynamic
SetupIconFile=..\crates\app\assets\snapview.ico
UninstallDisplayIcon={app}\snapview.exe
UninstallDisplayName={#AppName}
OutputDir=..\target\installer
OutputBaseFilename={#AppName}-{#Version}-Setup
CloseApplications=yes
RestartApplications=no

[Tasks]
Name: makedefault; Description: "Open all pictures with {#AppName} instead of Photos"
Name: desktopicon; Description: "Create a desktop shortcut"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; DestName: "snapview.exe"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\snapview.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\snapview.exe"; Tasks: desktopicon

[Registry]
; The window position that the app remembers.
Root: HKCU; Subkey: "Software\{#AppName}"; Flags: dontcreatekey uninsdeletekey

[Run]
Filename: "{app}\snapview.exe"; Parameters: "--register"; StatusMsg: "Registering picture types..."

[UninstallRun]
Filename: "{app}\snapview.exe"; Parameters: "--unregister"; RunOnceId: "Unregister"

[Messages]
FinishedLabel=Setup has installed [name] on your computer.

[Code]
function MakesDefault: Boolean;
begin
  Result := WizardIsTaskSelected('makedefault') and not WizardSilent;
end;

procedure CurPageChanged(CurPageID: Integer);
begin
  if (CurPageID = wpFinished) and MakesDefault then
  begin
    WizardForm.FinishedLabel.Caption :=
      '{#AppName} is installed.' + #13#10#13#10 +
      'Windows lets only you change what a picture type opens with. ' +
      'When you click Finish, Windows Settings opens with the types that {#AppName} can take over.' + #13#10#13#10 +
      'Click a type such as .jpg or .png, choose {#AppName} and click Set default. Repeat for each type you use.';
    WizardForm.FinishedLabel.AdjustHeight;
  end;
end;

procedure CurStepChanged(CurStep: TSetupStep);
var
  Code: Integer;
begin
  if (CurStep = ssDone) and MakesDefault then
    if not Exec(ExpandConstant('{app}\snapview.exe'), '--make-default', '', SW_SHOWNORMAL, ewWaitUntilTerminated, Code) or (Code <> 0) then
      MsgBox('Windows Settings could not be opened. In {#AppName}, open the "..." menu and choose "Set as default viewer".', mbError, MB_OK);
end;
