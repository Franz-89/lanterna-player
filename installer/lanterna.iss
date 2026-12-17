; Inno Setup script for Lanterna (per-user install, no administrator rights).
; Build with installer\build.ps1 (it passes /DAppVersion=... read from windows\Cargo.toml).

#ifndef AppVersion
  #error Pass the version with /DAppVersion=x.y.z (installer\build.ps1 does it).
#endif
; Folder holding lanterna.exe, libmpv-2.dll, the FFmpeg DLLs and ffmpeg.exe.
#ifndef BuildDir
  #define BuildDir "..\target\release"
#endif

#define AppName "Lanterna"
#define AppExe "lanterna.exe"
; Must match APP_USER_MODEL_ID in windows\src\util.rs.
#define AppUserModelID "Lanterna.Player"
#define ProgID "Lanterna.VideoFile"
#define AudioProgID "Lanterna.AudioFile"

[Setup]
; Stable identity of the application: never change it, upgrades and the uninstaller depend on it.
AppId={{3F807093-0794-4001-88B8-4DE4A6C9125B}
AppName={#AppName}
AppVersion={#AppVersion}
AppPublisher=Lanterna
DefaultDirName={autopf}\Lanterna
DisableProgramGroupPage=yes
DisableDirPage=yes
DisableReadyPage=yes
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0.17763
Compression=lzma2/ultra64
SolidCompression=yes
SetupIconFile=..\windows\assets\lanterna.ico
UninstallDisplayIcon={app}\{#AppExe}
UninstallDisplayName={#AppName}
OutputDir=dist
OutputBaseFilename=Lanterna-Setup-{#AppVersion}-x64
VersionInfoVersion={#AppVersion}
VersionInfoProductName={#AppName}
VersionInfoDescription=Lanterna Setup
ChangesAssociations=yes
CloseApplications=yes
RestartApplications=no
WizardStyle=modern
#ifdef Sign
; installer\build.ps1 defines Sign and passes /Slanternasign=... when a certificate is given:
; ISCC then signs the setup and the uninstaller with signtool.
SignTool=lanternasign
SignedUninstaller=yes
#endif

[Languages]
Name: "italian"; MessagesFile: "compiler:Languages\Italian.isl"
Name: "english"; MessagesFile: "compiler:Default.isl"

[CustomMessages]
; Override the stock "Esegui %1" on the finish page.
italian.LaunchProgram=Avvia %1
english.LaunchProgram=Launch %1
italian.DesktopShortcut=Crea un collegamento sul desktop
italian.RemoveUserData=Rimuovere anche impostazioni e cronologia?
italian.FileTypeName=File video Lanterna
italian.AudioFileTypeName=File audio Lanterna
italian.AppDescription=Lettore video e musicale veloce e leggero.
italian.AutoUpdateTask=Installa automaticamente gli aggiornamenti
italian.SetDefaultApp=Scegli Lanterna come lettore predefinito
english.DesktopShortcut=Create a desktop shortcut
english.RemoveUserData=Also remove settings and history?
english.FileTypeName=Lanterna video file
english.AudioFileTypeName=Lanterna audio file
english.AppDescription=Fast, lightweight video and music player.
english.AutoUpdateTask=Install updates automatically
english.SetDefaultApp=Choose Lanterna as the default player

[Tasks]
Name: "desktopicon"; Description: "{cm:DesktopShortcut}"; Flags: unchecked
; Checked by default; the app reads the value until the user changes the option in its settings panel.
Name: "autoupdate"; Description: "{cm:AutoUpdateTask}"

[Files]
Source: "{#BuildDir}\{#AppExe}"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\libmpv-2.dll"; DestDir: "{app}"; Flags: ignoreversion
; FFmpeg as shared libraries (libmpv-2.dll and ffmpeg.exe use them; the version number is part of the file names) and
; the ffmpeg program. They must stay next to lanterna.exe: libmpv-2.dll finds its FFmpeg DLLs there. Removed on uninstall.
Source: "{#BuildDir}\avcodec-*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\avformat-*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\avutil-*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\avfilter-*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\swscale-*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\swresample-*.dll"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#BuildDir}\ffmpeg.exe"; DestDir: "{app}"; Flags: ignoreversion
; Licences of libmpv and the libraries linked into it (LGPL: the user must be able to read them and replace the DLL).
Source: "..\vendor\libmpv\licenses\*"; DestDir: "{app}\licenses"; Flags: ignoreversion recursesubdirs createallsubdirs
Source: "THIRD-PARTY-NOTICES.txt"; DestDir: "{app}"; Flags: ignoreversion

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "{#AppUserModelID}"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\{#AppExe}"; AppUserModelID: "{#AppUserModelID}"; Tasks: desktopicon

[Registry]
; Everything is written under HKCU (HKA with lowest privileges). Lanterna is only offered as a
; choice ("Open with", Default Apps); the user's current default handlers are never touched, and
; keys owned by other programs (.mkv itself, ...) are never deleted: only our own value is removed.

; ProgID
Root: HKA; Subkey: "Software\Classes\{#ProgID}"; ValueType: string; ValueName: ""; ValueData: "{cm:FileTypeName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\{#ProgID}"; ValueType: string; ValueName: "FriendlyTypeName"; ValueData: "{cm:FileTypeName}"
Root: HKA; Subkey: "Software\Classes\{#ProgID}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"
Root: HKA; Subkey: "Software\Classes\{#ProgID}\shell\open"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#AppName}"
Root: HKA; Subkey: "Software\Classes\{#ProgID}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""

Root: HKA; Subkey: "Software\Classes\{#AudioProgID}"; ValueType: string; ValueName: ""; ValueData: "{cm:AudioFileTypeName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\{#AudioProgID}"; ValueType: string; ValueName: "FriendlyTypeName"; ValueData: "{cm:AudioFileTypeName}"
Root: HKA; Subkey: "Software\Classes\{#AudioProgID}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"
Root: HKA; Subkey: "Software\Classes\{#AudioProgID}\shell\open"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#AppName}"
Root: HKA; Subkey: "Software\Classes\{#AudioProgID}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""

; "Open with" entries (keep in sync with VIDEO_EXTENSIONS and AUDIO_EXTENSIONS in core\src\formats.rs)
Root: HKA; Subkey: "Software\Classes\.mkv\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mk3d\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mp4\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.m4v\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mov\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.qt\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.3gp\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.3g2\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.avi\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.divx\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.webm\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.wmv\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.asf\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.flv\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.f4v\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ts\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mts\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.m2ts\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.m2t\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mpg\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mpeg\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.m2v\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.vob\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ogv\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ogm\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mxf\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.rm\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.rmvb\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.dv\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.3gpp\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.3gp2\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.m1v\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mpe\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.m2p\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.tod\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.tp\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.trp\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.evo\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.wtv\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.dvr-ms\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ivf\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.nut\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.y4m\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.amv\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.bik\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mj2\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.dav\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.nsv\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.nuv\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.gxf\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.lrv\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.vro\OpenWithProgids"; ValueType: string; ValueName: "{#ProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mp3\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.m4a\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.m4b\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.aac\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.flac\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.wav\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.w64\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.aif\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.aiff\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.aifc\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.caf\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.au\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ogg\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.oga\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.opus\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.spx\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.wma\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ape\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.wv\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.tta\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.tak\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mpc\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.shn\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mka\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ac3\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.eac3\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.dts\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.thd\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mlp\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mp2\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mpa\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.amr\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.awb\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ra\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.dsf\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.dff\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mp1\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.weba\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.3ga\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.m4r\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.ec3\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.dtshd\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.bwf\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.gsm\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.voc\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.vqf\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.snd\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Classes\.mpga\OpenWithProgids"; ValueType: string; ValueName: "{#AudioProgID}"; ValueData: ""; Flags: uninsdeletevalue

; Application registration
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}"; ValueType: string; ValueName: "FriendlyAppName"; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\DefaultIcon"; ValueType: string; ValueName: ""; ValueData: "{app}\{#AppExe},0"
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\shell\open\command"; ValueType: string; ValueName: ""; ValueData: """{app}\{#AppExe}"" ""%1"""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mkv"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mk3d"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mp4"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".m4v"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mov"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".qt"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".3gp"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".3g2"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".avi"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".divx"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".webm"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".wmv"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".asf"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".flv"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".f4v"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".ts"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mts"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".m2ts"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".m2t"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mpg"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mpeg"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".m2v"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".vob"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".ogv"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".ogm"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mxf"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".rm"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".rmvb"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".dv"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".3gpp"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".3gp2"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".m1v"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mpe"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".m2p"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".tod"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".tp"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".trp"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".evo"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".wtv"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".dvr-ms"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".ivf"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".nut"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".y4m"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".amv"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".bik"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mj2"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".dav"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".nsv"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".nuv"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".gxf"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".lrv"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".vro"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mp3"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".m4a"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".m4b"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".aac"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".flac"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".wav"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".w64"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".aif"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".aiff"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".aifc"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".caf"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".au"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".ogg"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".oga"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".opus"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".spx"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".wma"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".ape"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".wv"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".tta"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".tak"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mpc"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".shn"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mka"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".ac3"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".eac3"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".dts"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".thd"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mlp"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mp2"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mpa"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".amr"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".awb"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".ra"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".dsf"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".dff"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mp1"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".weba"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".3ga"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".m4r"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".ec3"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".dtshd"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".bwf"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".gsm"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".voc"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".vqf"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".snd"; ValueData: ""
Root: HKA; Subkey: "Software\Classes\Applications\{#AppExe}\SupportedTypes"; ValueType: string; ValueName: ".mpga"; ValueData: ""

; Capabilities, so Lanterna appears in Windows Settings > Default apps
; The parent key comes first: the uninstaller works in reverse order, so it is checked last, once Capabilities is gone.
Root: HKA; Subkey: "Software\Lanterna"; Flags: uninsdeletekeyifempty
Root: HKA; Subkey: "Software\Lanterna"; ValueType: dword; ValueName: "AutoUpdate"; ValueData: 1; Tasks: autoupdate; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Lanterna"; ValueType: dword; ValueName: "AutoUpdate"; ValueData: 0; Tasks: not autoupdate; Flags: uninsdeletevalue
Root: HKA; Subkey: "Software\Lanterna\Capabilities"; ValueType: string; ValueName: "ApplicationName"; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKA; Subkey: "Software\Lanterna\Capabilities"; ValueType: string; ValueName: "ApplicationDescription"; ValueData: "{cm:AppDescription}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mkv"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mk3d"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mp4"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m4v"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mov"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".qt"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".3gp"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".3g2"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".avi"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".divx"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".webm"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".wmv"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".asf"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".flv"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".f4v"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ts"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mts"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m2ts"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m2t"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mpg"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mpeg"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m2v"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".vob"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ogv"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ogm"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mxf"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".rm"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".rmvb"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".dv"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".3gpp"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".3gp2"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m1v"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mpe"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m2p"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".tod"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".tp"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".trp"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".evo"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".wtv"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".dvr-ms"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ivf"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".nut"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".y4m"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".amv"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".bik"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mj2"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".dav"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".nsv"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".nuv"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".gxf"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".lrv"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".vro"; ValueData: "{#ProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mp3"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m4a"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m4b"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".aac"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".flac"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".wav"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".w64"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".aif"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".aiff"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".aifc"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".caf"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".au"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ogg"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".oga"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".opus"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".spx"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".wma"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ape"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".wv"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".tta"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".tak"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mpc"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".shn"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mka"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ac3"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".eac3"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".dts"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".thd"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mlp"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mp2"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mpa"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".amr"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".awb"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ra"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".dsf"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".dff"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mp1"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".weba"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".3ga"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".m4r"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".ec3"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".dtshd"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".bwf"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".gsm"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".voc"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".vqf"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".snd"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\Lanterna\Capabilities\FileAssociations"; ValueType: string; ValueName: ".mpga"; ValueData: "{#AudioProgID}"
Root: HKA; Subkey: "Software\RegisteredApplications"; ValueType: string; ValueName: "Lanterna"; ValueData: "Software\Lanterna\Capabilities"; Flags: uninsdeletevalue

[Run]
Filename: "{app}\{#AppExe}"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent
; Windows lets only the user choose default apps: open Lanterna's page in Settings (Windows 11; Windows 10
; shows the general Default apps page). Not run by silent installs such as automatic updates.
Filename: "ms-settings:defaultapps?registeredAppUser=Lanterna"; Description: "{cm:SetDefaultApp}"; Flags: postinstall shellexec nowait skipifsilent

[Code]
// Settings, resume positions, shader cache and thumbnails live outside the install folder.
// The uninstaller asks whether to remove them (default No); a silent uninstall keeps them.
procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if (CurUninstallStep = usPostUninstall) and not UninstallSilent() then
    if MsgBox(CustomMessage('RemoveUserData'), mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES then
    begin
      DelTree(ExpandConstant('{userappdata}\Lanterna'), True, True, True);
      DelTree(ExpandConstant('{localappdata}\Lanterna'), True, True, True);
    end;
end;
