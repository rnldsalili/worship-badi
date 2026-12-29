; Worship Badi's Windows installer, for Inno Setup 6. Per user, no admin prompt,
; nothing downloaded. .github/workflows/release.yml builds it after `cargo build --release`:
;   iscc /DAppVersion=<version in Cargo.toml> scripts\windows\installer.iss
; Output: target\installer\Worship-Badi-<version>-x64-setup.exe

#ifndef AppVersion
  #error Pass /DAppVersion=<the version in Cargo.toml>
#endif
#ifndef Exe
  #define Exe "..\..\target\release\worship-badi.exe"
#endif

[Setup]
; Never change: Windows matches upgrades and the uninstaller by it.
AppId={{BD254163-A3CA-45E9-9824-64F5CC6265BF}
AppName=Worship Badi
AppVersion={#AppVersion}
AppVerName=Worship Badi {#AppVersion}
AppPublisher=Worship Badi
VersionInfoVersion={#AppVersion}
; Per user: {autopf} is %LOCALAPPDATA%\Programs here. The library (%LOCALAPPDATA%\worship-badi) is elsewhere.
PrivilegesRequired=lowest
DefaultDirName={autopf}\Worship Badi
DefaultGroupName=Worship Badi
; One click: the only page left asks about a desktop shortcut.
DisableDirPage=yes
DisableProgramGroupPage=yes
DisableReadyPage=yes
ShowLanguageDialog=no
WizardStyle=modern
SetupIconFile=..\..\assets\icon\app.ico
UninstallDisplayIcon={app}\worship-badi.exe
UninstallDisplayName=Worship Badi
; GPUI draws with Direct3D 11 and its manifest targets Windows 10.
MinVersion=10.0
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
; An upgrade closes the running copy (Restart Manager) instead of failing on its locked .exe.
CloseApplications=force
; Explorer learns of the .wbservice file type at once.
ChangesAssociations=yes
RestartApplications=no
Compression=lzma2/ultra64
SolidCompression=yes
OutputDir=..\..\target\installer
OutputBaseFilename=Worship-Badi-{#AppVersion}-x64-setup
; Code signing, once there is a certificate: define a sign tool named "signtool" in the Inno Setup
; IDE (Tools > Configure Sign Tools) or pass /Ssigntool="signtool.exe sign /fd sha256 /tr <timestamp URL> /td sha256 $f"
; to iscc, then uncomment both lines. It signs the setup and the uninstaller; sign worship-badi.exe before this runs.
;SignTool=signtool
;SignedUninstaller=yes

[Languages]
; English plus the app's languages Inno Setup ships translations for.
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"
Name: "ptbr"; MessagesFile: "compiler:Languages\BrazilianPortuguese.isl"
Name: "ko"; MessagesFile: "compiler:Languages\Korean.isl"

[CustomMessages]
; The type Explorer shows for a .wbservice file. This script starts with a UTF-8 BOM, which Inno Setup reads the
; Korean by: keep it.
en.ServicePackage=Worship Badi service package
es.ServicePackage=Paquete de culto de Worship Badi
ptbr.ServicePackage=Pacote de culto do Worship Badi
ko.ServicePackage=Worship Badi 예배 패키지

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"; Flags: unchecked

[Files]
Source: "{#Exe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\..\LICENSE"; DestDir: "{app}"; DestName: "LICENSE.txt"; Flags: ignoreversion
Source: "..\..\NOTICES.md"; DestDir: "{app}"; DestName: "NOTICES.txt"; Flags: ignoreversion
Source: "..\..\THIRD-PARTY-LICENSES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\Worship Badi"; Filename: "{app}\worship-badi.exe"
Name: "{autodesktop}\Worship Badi"; Filename: "{app}\worship-badi.exe"; Tasks: desktopicon

[Registry]
; worshipbadi:// links (Stream Deck, browsers, `start worshipbadi://next`) start the installed exe with the link as
; its argument; a running copy takes it over. HKA is HKCU\Software\Classes here.
Root: HKA; Subkey: "Software\Classes\worshipbadi"; ValueType: string; ValueName: ""; ValueData: "URL:Worship Badi command"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\worshipbadi"; ValueType: string; ValueName: "URL Protocol"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\worshipbadi\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\worship-badi.exe"",0"
Root: HKA; Subkey: "Software\Classes\worshipbadi\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\worship-badi.exe"" ""%1"""
; Double-clicked service packages, the same way.
Root: HKA; Subkey: "Software\Classes\.wbservice"; ValueType: string; ValueName: ""; ValueData: "WorshipBadi.Service"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\WorshipBadi.Service"; ValueType: string; ValueName: ""; ValueData: "{cm:ServicePackage}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\WorshipBadi.Service\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: """{app}\worship-badi.exe"",0"
Root: HKA; Subkey: "Software\Classes\WorshipBadi.Service\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\worship-badi.exe"" ""%1"""

[Run]
Filename: "{app}\worship-badi.exe"; Description: "{cm:LaunchProgram,Worship Badi}"; Flags: nowait postinstall skipifsilent

; The uninstaller removes {app}, the shortcuts and the keys above, and nothing else: the library, media,
; backups and logs in %LOCALAPPDATA%\worship-badi stay. Never add an [UninstallDelete] entry for them.
