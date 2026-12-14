#define AppVersion GetStringFileInfo(SourcePath + "\..\..\dist\windows\ZGit.exe", "ProductVersion")
[Setup]
AppId={{87806035-DB61-4A65-9447-B9F45AB91C11}
AppName=ZGit
AppVersion={#AppVersion}
VersionInfoVersion={#AppVersion}.0
DefaultDirName={localappdata}\Programs\ZGit
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
OutputDir=..\..\dist\windows
OutputBaseFilename=ZGit-windows-x64-setup
SetupIconFile=ZGit.ico
UninstallDisplayIcon={app}\ZGit.exe
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
DisableProgramGroupPage=yes
[Files]
Source: "..\..\dist\windows\ZGit.exe"; DestDir: "{app}"; Flags: ignoreversion
[Icons]
Name: "{autoprograms}\ZGit"; Filename: "{app}\ZGit.exe"
