; Instalador de Simple Matrix (Inno Setup 6).
; Compilar con build.ps1 (en la raiz del repo), que deja dist\SimpleMatrix-Setup.exe

#define AppName "Simple Matrix"
; La versión la pasa build.ps1 (sale de Cargo.toml): ISCC /DAppVer=1.2.3
#ifndef AppVer
  #define AppVer "0.0.0-dev"
#endif
#define CLSID "{{5E1A7C3B-9D24-4F6E-8B1A-2C7D3E9F4A10}"

[Setup]
AppId={{B7E2D4A1-6C3F-4E58-9A71-3D2F8C6E1B40}
AppName={#AppName}
AppVersion={#AppVer}
AppPublisher={#AppName}
DefaultDirName={autopf}\{#AppName}
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
PrivilegesRequired=admin
OutputDir=..\dist
OutputBaseFilename=SimpleMatrix-Setup
Compression=lzma2
SolidCompression=yes
WizardStyle=modern
CloseApplications=yes
UninstallDisplayIcon={app}\SimpleMatrix.exe
UninstallDisplayName={#AppName}

[Languages]
; El primero es el que se usa si Windows no está en ninguno de estos idiomas.
Name: "en"; MessagesFile: "compiler:Default.isl"
Name: "es"; MessagesFile: "compiler:Languages\Spanish.isl"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[Files]
Source: "..\target\release\SimpleMatrix.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "..\target\release\simple_matrix.dll"; DestDir: "{app}"; Flags: ignoreversion restartreplace uninsrestartdelete
Source: "..\README.txt"; DestDir: "{app}"; Flags: ignoreversion isreadme; Languages: en
Source: "..\README.txt"; DestDir: "{app}"; Flags: ignoreversion; Languages: es
Source: "..\LEEME.txt"; DestDir: "{app}"; Flags: ignoreversion isreadme; Languages: es
Source: "..\LEEME.txt"; DestDir: "{app}"; Flags: ignoreversion; Languages: en

[Registry]
; Objeto COM del driver
Root: HKLM64; Subkey: "SOFTWARE\Classes\CLSID\{#CLSID}"; ValueType: string; ValueName: ""; ValueData: "{#AppName}"; Flags: uninsdeletekey
Root: HKLM64; Subkey: "SOFTWARE\Classes\CLSID\{#CLSID}\InprocServer32"; ValueType: string; ValueName: ""; ValueData: "{app}\simple_matrix.dll"
Root: HKLM64; Subkey: "SOFTWARE\Classes\CLSID\{#CLSID}\InprocServer32"; ValueType: string; ValueName: "ThreadingModel"; ValueData: "Apartment"
; Registro ASIO (así lo ven los DAW)
Root: HKLM64; Subkey: "SOFTWARE\ASIO\{#AppName}"; ValueType: string; ValueName: "CLSID"; ValueData: "{#CLSID}"; Flags: uninsdeletekey
Root: HKLM64; Subkey: "SOFTWARE\ASIO\{#AppName}"; ValueType: string; ValueName: "Description"; ValueData: "{#AppName}"

[Icons]
Name: "{autoprograms}\{#AppName}"; Filename: "{app}\SimpleMatrix.exe"
Name: "{autodesktop}\{#AppName}"; Filename: "{app}\SimpleMatrix.exe"; Tasks: desktopicon

[Run]
Filename: "{app}\SimpleMatrix.exe"; Description: "{cm:LaunchProgram,{#AppName}}"; Flags: nowait postinstall skipifsilent runasoriginaluser
; Actualización desde la ventana (app/src/actualizar.rs): corre en silencio con /ACTUALIZAR
; y vuelve a abrir la app al terminar.
Filename: "{app}\SimpleMatrix.exe"; Flags: nowait runasoriginaluser; Check: DesdeLaApp

[Code]
function DesdeLaApp: Boolean;
var
  i: Integer;
begin
  Result := False;
  for i := 1 to ParamCount do
    if CompareText(ParamStr(i), '/ACTUALIZAR') = 0 then
      Result := True;
end;

// Cierra Simple Matrix si quedó abierta en segundo plano (app/src/bandeja.rs: su ventana
// invisible "SimpleMatrixBandeja" sale al recibir WM_ENDSESSION).
procedure CerrarSimpleMatrix;
var
  h: HWND;
  i: Integer;
begin
  for i := 1 to 10 do
  begin
    h := FindWindowByClassName('SimpleMatrixBandeja');
    if h = 0 then
      Exit;
    SendMessage(h, $0016, 1, 0); // WM_ENDSESSION
    Sleep(300);
  end;
end;

function PrepareToInstall(var NeedsRestart: Boolean): String;
begin
  CerrarSimpleMatrix;
  Result := '';
end;

procedure CurUninstallStepChanged(CurUninstallStep: TUninstallStep);
begin
  if CurUninstallStep = usUninstall then
  begin
    CerrarSimpleMatrix;
    // "Abrir al iniciar Windows" y las opciones de la ventana.
    RegDeleteValue(HKCU, 'Software\Microsoft\Windows\CurrentVersion\Run', 'Simple Matrix');
    RegDeleteKeyIncludingSubkeys(HKCU, 'Software\Simple Matrix');
  end;
end;
