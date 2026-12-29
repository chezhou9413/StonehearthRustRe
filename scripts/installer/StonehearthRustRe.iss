#define Product "{cm:Product}"

[Setup]
AppId=StonehearthRustRe
AppName={#Product}
AppVersion={#ReleaseVersion}
AppVerName={#Product} {#ReleaseVersion}
AppPublisher=chezhou9413 and contributors
AppPublisherURL=https://github.com/chezhou9413/StonehearthRustRe
AppCopyright=Copyright (c) 2026 chezhou9413 and contributors
VersionInfoVersion={#ReleaseVersion}.0
VersionInfoDescription=Stonehearth Rust Playtest Setup
VersionInfoProductName=Stonehearth Rust
SetupIconFile={#SourceRoot}\crates\windows\StonehearthRustRe.ico
DefaultDirName={localappdata}\Programs\StonehearthRustRe
DefaultGroupName=Stonehearth Rust
DisableProgramGroupPage=yes
DisableWelcomePage=no
DisableDirPage=no
PrivilegesRequired=lowest
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
WizardStyle=modern
WizardSizePercent=110
UninstallFilesDir={app}\uninstall
UninstallDisplayName={#Product}
UninstallDisplayIcon={app}\StonehearthRustRe.exe
CloseApplications=no
RestartApplications=no
OutputDir={#SourceRoot}-Release
OutputBaseFilename=StonehearthRustRe-{#ReleaseVersion}-win64-Setup
Compression=lzma2/max
SolidCompression=yes

[Languages]
Name: "zhcn"; MessagesFile: "compiler:Default.isl,zh-cn.iss"
Name: "english"; MessagesFile: "compiler:Default.isl"

#include "messages.iss"

[Tasks]
Name: "desktopicon"; Description: "{cm:CreateDesktopIcon}"; GroupDescription: "{cm:AdditionalIcons}"

[InstallDelete]
Type: files; Name: "{app}\assets\core\data\defs\fixture_front.json"

[Files]
Source: "{#SourceRoot}\assets\core\bin\sh_core.dll"; DestDir: "{app}\assets\core\bin"; Flags: ignoreversion
;示例只放在 SDK 中，保留玩家的同名模组和信任设置。
Source: "{#SourceRoot}\ModSDK\*.md"; DestDir: "{app}\ModSDK"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\examples\foundry\*.json"; DestDir: "{app}\ModSDK\examples\foundry"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\examples\reedfolk\*"; DestDir: "{app}\ModSDK\examples\reedfolk"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\examples\windroost\*"; DestDir: "{app}\ModSDK\examples\windroost"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\examples\town_notes\*"; DestDir: "{app}\ModSDK\examples\town_notes"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\Cargo.lock"; DestDir: "{app}\ModSDK"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\Cargo.toml"; DestDir: "{app}\ModSDK"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\include\sh_mod.h"; DestDir: "{app}\ModSDK\include"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\tools\sh_patch.exe"; DestDir: "{app}\ModSDK\tools"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\tools\sh_workbench.exe"; DestDir: "{app}\ModSDK\tools"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\sh_inspector\*"; DestDir: "{app}\ModSDK\sh_inspector"; Excludes: "target\*,.git\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\api13_probe\*"; DestDir: "{app}\ModSDK\api13_probe"; Excludes: "target\*,.git\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\sh_caves\*"; DestDir: "{app}\ModSDK\sh_caves"; Excludes: "target\*,.git\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\sh_dragon_call\*"; DestDir: "{app}\ModSDK\sh_dragon_call"; Excludes: "target\*,.git\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\sh_banter\*"; DestDir: "{app}\ModSDK\sh_banter"; Excludes: "target\*,.git\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\sh_aquarium\*"; DestDir: "{app}\ModSDK\sh_aquarium"; Excludes: "target\*,.git\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\sh_capacity\*"; DestDir: "{app}\ModSDK\sh_capacity"; Excludes: "target\*,.git\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\sh_cave_wildlife\*"; DestDir: "{app}\ModSDK\sh_cave_wildlife"; Excludes: "target\*,.git\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\sh_marksman\*"; DestDir: "{app}\ModSDK\sh_marksman"; Excludes: "target\*,.git\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\sh_overhaul\*"; DestDir: "{app}\ModSDK\sh_overhaul"; Excludes: "target\*,.git\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\sh_mod_api\Cargo.toml"; DestDir: "{app}\ModSDK\sh_mod_api"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\sh_mod_api\src\*.rs"; DestDir: "{app}\ModSDK\sh_mod_api\src"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\gunner\Cargo.toml"; DestDir: "{app}\ModSDK\gunner"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\gunner\README.md"; DestDir: "{app}\ModSDK\gunner"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\gunner\src\*.rs"; DestDir: "{app}\ModSDK\gunner\src"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\gunner\bin\sh_gunner.dll"; DestDir: "{app}\ModSDK\gunner\bin"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\gunner\*.json"; DestDir: "{app}\ModSDK\gunner"; Excludes: "target\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\gunner\*.qb"; DestDir: "{app}\ModSDK\gunner"; Excludes: "target\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\gunner\*.ogg"; DestDir: "{app}\ModSDK\gunner"; Excludes: "target\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\gunner\*.png"; DestDir: "{app}\ModSDK\gunner"; Excludes: "target\*"; Flags: ignoreversion recursesubdirs
;源码补丁保留工作台编译时嵌入的静态页面。
Source: "{#SourceRoot}\crates\sh_assets\src\bin\sh_workbench\*.html"; DestDir: "{app}\ModSDK\source\crates\sh_assets\src\bin\sh_workbench"; Flags: ignoreversion
Source: "{#SourceRoot}\crates\sh_assets\src\bin\sh_workbench\*.css"; DestDir: "{app}\ModSDK\source\crates\sh_assets\src\bin\sh_workbench"; Flags: ignoreversion
Source: "{#SourceRoot}\crates\sh_assets\src\bin\sh_workbench\*.js"; DestDir: "{app}\ModSDK\source\crates\sh_assets\src\bin\sh_workbench"; Flags: ignoreversion
;源码补丁只附带游戏工作区，排除本地残留的引擎目录。
Source: "{#SourceRoot}\Cargo.toml"; DestDir: "{app}\ModSDK\source"; Flags: ignoreversion
Source: "{#SourceRoot}\Cargo.lock"; DestDir: "{app}\ModSDK\source"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\sh_mod_api\src\*.rs"; DestDir: "{app}\ModSDK\source\ModSDK\sh_mod_api\src"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\crates\*.toml"; DestDir: "{app}\ModSDK\source\crates"; Excludes: "\ironvoxel\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\crates\*.rs"; DestDir: "{app}\ModSDK\source\crates"; Excludes: "\ironvoxel\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\crates\*.wgsl"; DestDir: "{app}\ModSDK\source\crates"; Excludes: "\ironvoxel\*"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\crates\sh_client\assets\qq_feedback.jpg"; DestDir: "{app}\ModSDK\source\crates\sh_client\assets"; Flags: ignoreversion
Source: "{#SourceRoot}\crates\sh_client\assets\feedback-ca.crt"; DestDir: "{app}\ModSDK\source\crates\sh_client\assets"; Flags: ignoreversion
Source: "{#SourceRoot}\crates\sh_client\assets\tool_icons.png"; DestDir: "{app}\ModSDK\source\crates\sh_client\assets"; Flags: ignoreversion
Source: "{#SourceRoot}\crates\windows\icon.rc"; DestDir: "{app}\ModSDK\source\crates\windows"; Flags: ignoreversion
Source: "{#SourceRoot}\crates\windows\StonehearthRustRe.ico"; DestDir: "{app}\ModSDK\source\crates\windows"; Flags: ignoreversion
Source: "{#SourceRoot}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}\docs\Install-zh-CN.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}\docs\Install-en.md"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}\scripts\installer\settings-en.json"; DestDir: "{app}"; DestName: "settings.json"; Languages: english; Flags: onlyifdoesntexist uninsneveruninstall
Source: "{#SourceRoot}\LICENSE.zh-CN.txt"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}\LICENSE"; DestDir: "{app}\ModSDK\source"; Flags: ignoreversion
Source: "{#SourceRoot}\LICENSE.zh-CN.txt"; DestDir: "{app}\ModSDK\source"; Flags: ignoreversion
Source: "{#SourceRoot}\StonehearthRustRe.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}\sh_server.exe"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}\assets\core\*.json"; DestDir: "{app}\assets\core"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\assets\core\definitions\stonehearth.zip"; DestDir: "{app}\assets\core\definitions"; Flags: ignoreversion
Source: "{#SourceRoot}\assets\core\definitions\rayyas_children.zip"; DestDir: "{app}\assets\core\definitions"; Flags: ignoreversion
Source: "{#SourceRoot}\assets\core\definitions\northern_alliance.zip"; DestDir: "{app}\assets\core\definitions"; Flags: ignoreversion
Source: "{#SourceRoot}\assets\base\locales\zh-CN.json"; DestDir: "{app}\assets\base\locales"; Flags: ignoreversion
Source: "{#SourceRoot}\assets\base\locales\chinese_translation.smod"; DestDir: "{app}\assets\base\locales"; Flags: ignoreversion skipifsourcedoesntexist
Source: "{#SourceRoot}\assets\base\locales\en.json"; DestDir: "{app}\assets\base\locales"; Flags: ignoreversion
Source: "{#SourceRoot}\locales\README.md"; DestDir: "{app}\locales"; Flags: ignoreversion
Source: "{#SourceRoot}\locales\sh_core-zh-CN.json"; DestDir: "{app}\locales"; Flags: ignoreversion
Source: "{tmp}\asset_paths.json"; DestDir: "{app}"; ExternalSize: 1024; Flags: external ignoreversion; Check: WriteAssetPaths

[Dirs]
Name: "{app}\mods"; Flags: uninsneveruninstall
Name: "{app}\saves"; Flags: uninsneveruninstall

[Icons]
Name: "{group}\{#Product}"; Filename: "{app}\StonehearthRustRe.exe"; WorkingDir: "{app}"; IconFilename: "{app}\StonehearthRustRe.exe"
Name: "{group}\{#Product} (DirectX 12)"; Filename: "{app}\StonehearthRustRe.exe"; Parameters: "--dx12"; WorkingDir: "{app}"; IconFilename: "{app}\StonehearthRustRe.exe"
Name: "{group}\{cm:UninstallProgram,{#Product}}"; Filename: "{uninstallexe}"
Name: "{userdesktop}\{#Product}"; Filename: "{app}\StonehearthRustRe.exe"; WorkingDir: "{app}"; IconFilename: "{app}\StonehearthRustRe.exe"; Tasks: desktopicon

[Code]
const
  InstallKey = 'Software\Microsoft\Windows\CurrentVersion\Uninstall\StonehearthRustRe_is1';

var
  AssetsPage: TInputDirWizardPage;
  InstalledDir, InstalledVersion, UpdateAction: String;
  Downgrade: Boolean;

//只接管当前用户登记且保留卸载程序的安装目录，允许修复丢失的客户端。
procedure DetectInstallation();
var
  Dir: String;
  Current, Incoming: Int64;
begin
  if not RegQueryStringValue(HKCU, InstallKey, 'InstallLocation', Dir) or (Dir = '') then Exit;
  Dir := RemoveBackslashUnlessRoot(ExpandFileName(Dir));
  if not FileExists(AddBackslash(Dir) + 'uninstall\unins000.exe') then Exit;
  InstalledDir := Dir;
  if not RegQueryStringValue(HKCU, InstallKey, 'DisplayVersion', InstalledVersion) or
     (InstalledVersion = '') then InstalledVersion := CustomMessage('Unknown');
  UpdateAction := CustomMessage('Reinstall');
  if StrToVersion(InstalledVersion, Current) and StrToVersion('{#ReleaseVersion}', Incoming) then begin
    if Current < Incoming then UpdateAction := CustomMessage('Upgrade')
    else if Current = Incoming then UpdateAction := CustomMessage('Repair')
    else begin
      UpdateAction := CustomMessage('Downgrade');
      Downgrade := True;
    end;
  end;
  Log(Format(CustomMessage('Detected'), [InstalledVersion, UpdateAction, '{#ReleaseVersion}', Dir]));
end;

//识别原版安装目录、资源目录和环境变量指定的主资源包。
function OriginalRoot(Path: String): String;
begin
  Result := '';
  if Path = '' then Exit;
  if CompareText(ExtractFileName(Path), 'stonehearth.smod') = 0 then
    Path := ExtractFileDir(Path);
  Path := RemoveBackslashUnlessRoot(ExpandFileName(Path));
  if FileExists(AddBackslash(Path) + 'mods\stonehearth.smod') or
     FileExists(AddBackslash(Path) + 'stonehearth.smod') then Result := Path;
end;

//优先沿用玩家之前确认的目录，其他 Steam 库可以在向导中选择。
function DetectOriginal(): String;
var
  Path, Key: String;
begin
  Result := OriginalRoot(GetEnv('STONEHEARTH_STEAM_DIR'));
  if Result = '' then Result := OriginalRoot(GetPreviousData('GameRoot', ''));
  Key := 'SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall\Steam App 253250';
  if (Result = '') and RegQueryStringValue(HKLM32, Key, 'InstallLocation', Path) then
    Result := OriginalRoot(Path);
  if (Result = '') and RegQueryStringValue(HKLM64, Key, 'InstallLocation', Path) then
    Result := OriginalRoot(Path);
  if (Result = '') and RegQueryStringValue(HKCU, 'Software\Valve\Steam', 'SteamPath', Path) then
    Result := OriginalRoot(AddBackslash(Path) + 'steamapps\common\Stonehearth');
  if Result = '' then Result := OriginalRoot(ExpandConstant('{pf32}\Steam\steamapps\common\Stonehearth'));
  if Result = '' then Result := OriginalRoot('D:\SteamLibrary\steamapps\common\Stonehearth');
  if Result = '' then Result := OriginalRoot('E:\SteamLibrary\steamapps\common\Stonehearth');
  if Result = '' then Result := OriginalRoot('D:\Steam\steamapps\common\Stonehearth');
  if Result = '' then Result := OriginalRoot('E:\Steam\steamapps\common\Stonehearth');
end;

//升级时在欢迎页列出版本和目标位置，原版资源迁移后仍可重新定位。
procedure InitializeWizard();
var
  Hint: String;
begin
  DetectInstallation();
  Hint := CustomMessage('ChooseLocation');
  if InstalledDir <> '' then begin
    WizardForm.DirEdit.Text := InstalledDir;
    WizardForm.WelcomeLabel1.Caption := CustomMessage('Existing');
    WizardForm.WelcomeLabel2.Caption :=
      CustomMessage('Installed') + '   ' + InstalledVersion + #13#10 +
      CustomMessage('Package') + '   {#ReleaseVersion}' + #13#10 +
      CustomMessage('Action') + '   ' + UpdateAction + #13#10#13#10 +
      CustomMessage('Replace') + #13#10 +
      InstalledDir + #13#10#13#10 +
      CustomMessage('Keep') + #13#10#13#10 +
      CustomMessage('ClosePrograms');
    Hint := CustomMessage('UseLocation') + #13#10 + InstalledDir;
  end;
  AssetsPage := CreateInputDirPage(wpWelcome, CustomMessage('FindAssets'), CustomMessage('SelectGame'),
    CustomMessage('AssetInfo') + #13#10#13#10 +
    Hint, False, '');
  AssetsPage.Add(CustomMessage('GamePath'));
  AssetsPage.Values[0] := DetectOriginal();
end;

//原地更新沿用已登记目录，避免误建第二套安装。
function ShouldSkipPage(PageID: Integer): Boolean;
begin
  Result := (InstalledDir <> '') and (PageID = wpSelectDir);
end;

//最后一步明确说明即将执行的操作，玩家仍可取消。
procedure CurPageChanged(CurPageID: Integer);
begin
  if (InstalledDir <> '') and (CurPageID = wpReady) then begin
    WizardForm.PageNameLabel.Caption := FmtMessage(CustomMessage('ReadyAction'), [UpdateAction]);
    WizardForm.ReadyLabel.Caption := InstalledVersion + '  →  {#ReleaseVersion}   ' + UpdateAction + #13#10 +
      CustomMessage('KeepData');
    WizardForm.NextButton.Caption := UpdateAction + '(&I)';
  end;
end;

//原版程序既可能在根目录，也可能位于 x64 子目录。
function HasOriginalGame(Dir: String): Boolean;
begin
  Result := FileExists(AddBackslash(Dir) + 'Stonehearth.exe') or
            FileExists(AddBackslash(Dir) + 'x64\Stonehearth.exe');
end;

//原版只读资源包可以单独存放，不能把名为 mods 的资源目录的整个上级盘符都视为原版。
function CheckDestination(): String;
var
  Base, Target: String;
begin
  Result := '';
  Base := OriginalRoot(AssetsPage.Values[0]);
  if (CompareText(ExtractFileName(Base), 'mods') = 0) and HasOriginalGame(ExtractFileDir(Base)) then
    Base := ExtractFileDir(Base);
  Target := AddBackslash(ExpandFileName(WizardDirValue));
  if (InstalledDir <> '') and (CompareText(Target, AddBackslash(InstalledDir)) <> 0) then
    Result := CustomMessage('WrongFolder')
  else if (Pos(Lowercase(AddBackslash(Base)), Lowercase(Target)) = 1) or HasOriginalGame(Target) then
    Result := CustomMessage('OriginalFolder')
  else if FileExists(Target + 'Cargo.toml') then
    Result := CustomMessage('WorkspaceFolder')
  else if FileExists(Target + 'StonehearthRustRe.exe') and not FileExists(Target + 'uninstall\unins000.exe') then
    Result := CustomMessage('PortableFolder')
  //已登记的试玩版可以保留玩家另存的资源包，安装程序不会写入 mods。
  else if (InstalledDir = '') and FileExists(Target + 'mods\stonehearth.smod') then
    Result := CustomMessage('ResourceFolder');
  if Result <> '' then begin
    Result := Result + #13#10#13#10 + CustomMessage('GamePath') + #13#10 + Base + #13#10 +
      CustomMessage('PlaytestPath') + #13#10 + RemoveBackslashUnlessRoot(Target) + #13#10#13#10;
    if InstalledDir = '' then Result := Result + CustomMessage('ChooseSeparate')
    else Result := Result + CustomMessage('CheckExisting');
    Log(Result);
  end;
end;

//在离开对应页面之前检查资源包和目标目录。
function NextButtonClick(CurPageID: Integer): Boolean;
var
  Reason: String;
begin
  if (CurPageID = wpReady) and Downgrade and not WizardSilent then begin
    Result := MsgBox(FmtMessage(CustomMessage('Newer'), [InstalledVersion, '{#ReleaseVersion}']) + #13#10 +
      CustomMessage('ContinueDowngrade'),
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
    Exit;
  end;
  Reason := '';
  if CurPageID = AssetsPage.ID then begin
    if OriginalRoot(AssetsPage.Values[0]) = '' then Reason := CustomMessage('MissingGame')
    else if InstalledDir <> '' then Reason := CheckDestination();
  end;
  if CurPageID = wpSelectDir then Reason := CheckDestination();
  Result := Reason = '';
  if not Result and not WizardSilent then MsgBox(Reason, mbError, MB_OK);
end;

//沿用原资源目录时不改写玩家的路径配置。
function WriteAssetPaths(): Boolean;
begin
  Result := not FileExists(ExpandConstant('{app}\asset_paths.json')) or
    (not WizardSilent and (CompareText(OriginalRoot(AssetsPage.Values[0]), OriginalRoot(GetPreviousData('GameRoot', ''))) <> 0));
end;

//玩家选好目录后生成原版资源路径配置。
function PrepareToInstall(var NeedsRestart: Boolean): String;
var
  Path: String;
  Lines: TArrayOfString;
begin
  Path := OriginalRoot(AssetsPage.Values[0]);
  if Path = '' then begin
    Result := CustomMessage('InvalidGame');
    Exit;
  end;
  Result := CheckDestination();
  if Result <> '' then Exit;
  if not WriteAssetPaths() then Exit;
  StringChangeEx(Path, '\', '/', True);
  SetArrayLength(Lines, 1);
  Lines[0] := '{"game_assets":"' + Path + '"}';
  if not SaveStringsToUTF8File(ExpandConstant('{tmp}\asset_paths.json'), Lines, False) then
    Result := CustomMessage('PathError');
end;

//同一用户重新安装时可重新确认原版资源位置。
procedure RegisterPreviousData(PreviousDataKey: Integer);
begin
  SetPreviousData(PreviousDataKey, 'GameRoot', AssetsPage.Values[0]);
end;
