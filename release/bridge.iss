; Inno Setup 6. Package only the freshly unpacked, hash-checked runtime ZIP.
[Setup]
AppId={{1AD80443-8EE2-4768-B349-56A1CC10666B}
AppName=Joy-Con 2 Bridge
AppVersion={#BridgeVersion}
AppPublisher=GoryoDog
AppSupportURL=https://github.com/GoryoDog/joycon2-bridge-rs/issues
DefaultDirName={autopf}\Joy-Con 2 Bridge
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
WizardStyle=modern
OutputDir={#Destination}
OutputBaseFilename=joycon2-bridge-{#BridgeVersion}-windows-x64-setup
Compression=lzma2
SolidCompression=yes
UninstallDisplayIcon={app}\joycon2-bridge.exe
CloseApplications=no
RestartApplications=no
InfoBeforeFile=install-notice.txt

[Languages]
Name: "english"; MessagesFile: "compiler:Default.isl"
Name: "japanese"; MessagesFile: "compiler:Languages\Japanese.isl"

[Files]
Source: "{#Payload}\*"; DestDir: "{app}"; Flags: ignoreversion recursesubdirs createallsubdirs

[Icons]
Name: "{autoprograms}\Joy-Con 2 Bridge"; Filename: "{app}\joycon2-bridge.exe"

[Run]
Filename: "{app}\joycon2-bridge.exe"; Description: "{cm:LaunchProgram,Joy-Con 2 Bridge}"; Flags: postinstall nowait skipifsilent runasoriginaluser
