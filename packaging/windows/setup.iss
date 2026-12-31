; The Windows setup of Symphony Canvas (Inno Setup 6): installs for the person who runs it,
; asks for no administrator, and is taken out again in Settings > Apps.
;
;   ISCC /DVersion=0.3.0 /DArch=x64 /DSource=C:\path\to\dist /O. packaging\windows\setup.iss
;
; Source is the folder with SymphonyCanvas.exe, LICENSE, NOTICE and THIRD_PARTY_NOTICES.txt;
; Arch is x64 or arm64. /DTrial=1 gives the setup a name and an identity of its own, to try
; it on a PC that has the app (packaging\windows\check_setup.ps1).
;
; Canvases and settings are in %APPDATA%\PromptCanvas: neither the setup nor the uninstaller
; touches them.

#ifndef Version
  #error Give the version: /DVersion=0.3.0
#endif
#ifndef Source
  #error Give the folder with the files: /DSource=C:\path\to\dist
#endif
#ifndef Arch
  #define Arch "x64"
#endif
#define Site "https://github.com/lightgo-la/Symphony-Canvas"
; The identity Windows knows the app by: with another one, the next version would be
; installed beside this one instead of over it. Never change it.
#ifdef Trial
  #define Name "Symphony Canvas (setup trial)"
  #define Id "{{3D2C1B70-5E0B-4B53-9A3E-6B0F0C9C7E11}"
  ; Not where Windows looks: the check of the setup writes there and has it taken out.
  #define Reg "Software\SymphonyCanvasSetupTrial"
#else
  #define Name "Symphony Canvas"
  #define Id "{{0AB61A4B-7595-4AFD-8B78-C9EC00F3F70E}"
  #define Reg "Software"
#endif

[Setup]
AppId={#Id}
AppName={#Name}
AppVersion={#Version}
AppVerName={#Name} {#Version}
AppPublisher=yhlee
AppPublisherURL={#Site}
AppSupportURL={#Site}/issues
AppUpdatesURL={#Site}/releases
VersionInfoVersion={#Version}
DefaultDirName={autopf}\{#Name}
DisableProgramGroupPage=yes
DisableDirPage=auto
PrivilegesRequired=lowest
PrivilegesRequiredOverridesAllowed=commandline
#if Arch == "arm64"
ArchitecturesAllowed=arm64
ArchitecturesInstallIn64BitMode=arm64
#else
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
#endif
MinVersion=10.0
OutputBaseFilename=SymphonyCanvas-v{#Version}-windows-{#Arch}-setup
SetupIconFile=..\..\assets\app.ico
UninstallDisplayIcon={app}\SymphonyCanvas.exe
UninstallDisplayName={#Name}
WizardStyle=modern
ShowLanguageDialog=auto
Compression=lzma2/max
SolidCompression=yes
; An open app is asked to close (it saves as it goes); it is not started again by itself.
CloseApplications=yes
RestartApplications=no

; Those of the app's languages that Inno Setup has too.
[Languages]
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "bg"; MessagesFile: "compiler:Languages\Bulgarian.isl"
Name: "cs"; MessagesFile: "compiler:Languages\Czech.isl"
Name: "da"; MessagesFile: "compiler:Languages\Danish.isl"
Name: "de"; MessagesFile: "compiler:Languages\German.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "fi"; MessagesFile: "compiler:Languages\Finnish.isl"
Name: "fr"; MessagesFile: "compiler:Languages\French.isl"
Name: "hu"; MessagesFile: "compiler:Languages\Hungarian.isl"
Name: "it"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "ja"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "nl"; MessagesFile: "compiler:Languages\Dutch.isl"
Name: "no"; MessagesFile: "compiler:Languages\Norwegian.isl"
Name: "pl"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "pt"; MessagesFile: "compiler:Languages\Portuguese.isl"
Name: "ru"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "sk"; MessagesFile: "compiler:Languages\Slovak.isl"
Name: "sv"; MessagesFile: "compiler:Languages\Swedish.isl"
Name: "tr"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "uk"; MessagesFile: "compiler:Languages\Ukrainian.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Source}\SymphonyCanvas.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#Source}\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "{#Source}\NOTICE"; DestDir: "{app}"; DestName: "NOTICE.txt"; Flags: ignoreversion
Source: "{#Source}\THIRD_PARTY_NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#Name}"; Filename: "{app}\SymphonyCanvas.exe"
Name: "{autodesktop}\{#Name}"; Filename: "{app}\SymphonyCanvas.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\SymphonyCanvas.exe"; Description: "{cm:LaunchProgram,{#Name}}"; Flags: nowait postinstall skipifsilent

; What the app wrote when it was asked to open .symphony files and to start with Windows
; (src/shellreg.rs), while it names this copy of the app and not another one.
[Code]
function OfThisCopy(Key, Name: String): Boolean;
var
  Said: String;
begin
  Result := RegQueryStringValue(HKCU, Key, Name, Said) and
    (Pos(Lowercase('"' + ExpandConstant('{app}\SymphonyCanvas.exe') + '"'), Lowercase(Said)) = 1);
end;

procedure CurUninstallStepChanged(Step: TUninstallStep);
var
  Kind: String;
begin
  if Step <> usPostUninstall then
    exit;
  if OfThisCopy('{#Reg}\Microsoft\Windows\CurrentVersion\Run', 'Symphony Canvas') then
    RegDeleteValue(HKCU, '{#Reg}\Microsoft\Windows\CurrentVersion\Run', 'Symphony Canvas');
  if OfThisCopy('{#Reg}\Classes\SymphonyCanvas.Document\shell\open\command', '') then
  begin
    if RegQueryStringValue(HKCU, '{#Reg}\Classes\.symphony', '', Kind) and
      (Kind = 'SymphonyCanvas.Document') then
      RegDeleteKeyIncludingSubkeys(HKCU, '{#Reg}\Classes\.symphony');
    RegDeleteValue(HKCU, '{#Reg}\Classes\.json\OpenWithProgids', 'SymphonyCanvas.Document');
    RegDeleteKeyIncludingSubkeys(HKCU, '{#Reg}\Classes\SymphonyCanvas.Document');
  end;
end;
