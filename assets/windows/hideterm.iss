; The Windows installer, built by the Release workflow with Inno Setup:
;   ISCC /DVersion=X.Y.Z /DSource=<folder with hideterm.exe> /O<output> hideterm.iss
;
; It installs for the current user, in %LOCALAPPDATA%\Programs\hideTerm,
; without asking for administrator rights, so hideTerm can update itself in
; place. A newer installer upgrades an installed copy.

#ifndef Version
  #error Pass the version: /DVersion=X.Y.Z
#endif
#ifndef Source
  #define Source "..\..\target\release"
#endif

[Setup]
; Never change the AppId: it is how a new version finds the installed one.
AppId={{CA12B98E-CCC3-4D6F-B6C3-B1A2CD0146C2}
AppName=hideTerm
AppVersion={#Version}
AppVerName=hideTerm {#Version}
AppPublisher=hideTerm
AppPublisherURL=https://youhide.github.io/hideTerm/
AppSupportURL=https://github.com/youhide/hideTerm/issues
AppUpdatesURL=https://github.com/youhide/hideTerm/releases
AppComments=A fast, beautiful terminal
VersionInfoVersion={#Version}
DefaultDirName={autopf}\hideTerm
DisableProgramGroupPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
SetupIconFile=..\icons\hideterm.ico
UninstallDisplayIcon={app}\hideterm.exe
UninstallDisplayName=hideTerm
WizardStyle=modern
ShowLanguageDialog=auto
; hideTerm and its session server must be closed to replace them.
CloseApplications=yes
RestartApplications=no
Compression=lzma2/ultra64
SolidCompression=yes
OutputBaseFilename=hideTerm-{#Version}-windows-x86_64-setup

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "brazilianportuguese"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "portuguese"; MessagesFile: "compiler:Languages\Portuguese.isl"
Name: "spanish"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "french"; MessagesFile: "compiler:Languages\French.isl"
Name: "german"; MessagesFile: "compiler:Languages\German.isl"
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "dutch"; MessagesFile: "compiler:Languages\Dutch.isl"
Name: "polish"; MessagesFile: "compiler:Languages\Polish.isl"
Name: "russian"; MessagesFile: "compiler:Languages\Russian.isl"
Name: "ukrainian"; MessagesFile: "compiler:Languages\Ukrainian.isl"
Name: "turkish"; MessagesFile: "compiler:Languages\Turkish.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"
Name: "korean"; MessagesFile: "compiler:Languages\Korean.isl"
Name: "chinesesimplified"; MessagesFile: "compiler:Languages\ChineseSimplified.isl"
Name: "chinesetraditional"; MessagesFile: "compiler:Languages\ChineseTraditional.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Source}\hideterm.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-MIT"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE-APACHE"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\hideTerm"; Filename: "{app}\hideterm.exe"
Name: "{autodesktop}\hideTerm"; Filename: "{app}\hideterm.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\hideterm.exe"; Description: "{cm:LaunchProgram,hideTerm}"; Flags: nowait postinstall skipifsilent
