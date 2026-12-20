#define Product "Stonehearth Rust 试玩版"

[Setup]
AppId=StonehearthRustRe
AppName={#Product}
AppVersion={#ReleaseVersion}
AppVerName={#Product} {#ReleaseVersion}
AppPublisher=chezhou9413 及项目贡献者
AppPublisherURL=https://github.com/chezhou9413/StonehearthRustRe
AppCopyright=版权所有 (c) 2026 chezhou9413 及项目贡献者
VersionInfoVersion={#ReleaseVersion}.0
VersionInfoDescription=Stonehearth Rust 试玩版安装程序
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
Name: "zhcn"; MessagesFile: "compiler:Default.isl"

#include "zh-cn.iss"

[Tasks]
Name: "desktopicon"; Description: "创建桌面快捷方式"; GroupDescription: "快捷方式"

[Files]
Source: "{#SourceRoot}\assets\core\bin\sh_core.dll"; DestDir: "{app}\assets\core\bin"; Flags: ignoreversion
; 分发开发手册、接口、补丁工具、山谷铸造坊和枪手示例。
Source: "{#SourceRoot}\ModSDK\*.md"; DestDir: "{app}\ModSDK"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\examples\foundry\*.json"; DestDir: "{app}\ModSDK\examples\foundry"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\ModSDK\Cargo.lock"; DestDir: "{app}\ModSDK"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\Cargo.toml"; DestDir: "{app}\ModSDK"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\include\sh_mod.h"; DestDir: "{app}\ModSDK\include"; Flags: ignoreversion
Source: "{#SourceRoot}\ModSDK\tools\sh_patch.exe"; DestDir: "{app}\ModSDK\tools"; Flags: ignoreversion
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
; 源码补丁工具使用完整的 Rust 工作区和内嵌着色器。
Source: "{#SourceRoot}\Cargo.toml"; DestDir: "{app}\ModSDK\source"; Flags: ignoreversion
Source: "{#SourceRoot}\Cargo.lock"; DestDir: "{app}\ModSDK\source"; Flags: ignoreversion
Source: "{#SourceRoot}\crates\*.toml"; DestDir: "{app}\ModSDK\source\crates"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\crates\*.rs"; DestDir: "{app}\ModSDK\source\crates"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\crates\*.wgsl"; DestDir: "{app}\ModSDK\source\crates"; Flags: ignoreversion recursesubdirs
Source: "{#SourceRoot}\crates\sh_client\assets\qq_feedback.jpg"; DestDir: "{app}\ModSDK\source\crates\sh_client\assets"; Flags: ignoreversion
Source: "{#SourceRoot}\crates\windows\icon.rc"; DestDir: "{app}\ModSDK\source\crates\windows"; Flags: ignoreversion
Source: "{#SourceRoot}\crates\windows\StonehearthRustRe.ico"; DestDir: "{app}\ModSDK\source\crates\windows"; Flags: ignoreversion
Source: "{#SourceRoot}\LICENSE"; DestDir: "{app}"; Flags: ignoreversion
Source: "{#SourceRoot}\docs\Install-zh-CN.md"; DestDir: "{app}"; Flags: ignoreversion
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
Source: "{#SourceRoot}\assets\base\locales\en.json"; DestDir: "{app}\assets\base\locales"; Flags: ignoreversion
Source: "{tmp}\asset_paths.json"; DestDir: "{app}"; ExternalSize: 1024; Flags: external ignoreversion; Check: WriteAssetPaths

[Dirs]
Name: "{app}\mods"; Flags: uninsneveruninstall
Name: "{app}\saves"; Flags: uninsneveruninstall

[Icons]
Name: "{group}\{#Product}"; Filename: "{app}\StonehearthRustRe.exe"; WorkingDir: "{app}"; IconFilename: "{app}\StonehearthRustRe.exe"
Name: "{group}\卸载{#Product}"; Filename: "{uninstallexe}"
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
     (InstalledVersion = '') then InstalledVersion := '未知';
  UpdateAction := '覆盖安装';
  if StrToVersion(InstalledVersion, Current) and StrToVersion('{#ReleaseVersion}', Incoming) then begin
    if Current < Incoming then UpdateAction := '覆盖更新'
    else if Current = Incoming then UpdateAction := '同版本修复'
    else begin
      UpdateAction := '降级安装';
      Downgrade := True;
    end;
  end;
  Log(Format('检测到试玩版 %s，%s至 {#ReleaseVersion}，目录 %s', [InstalledVersion, UpdateAction, Dir]));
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
  Hint := '下一步将单独选择 Rust 试玩版的安装位置。';
  if InstalledDir <> '' then begin
    WizardForm.DirEdit.Text := InstalledDir;
    WizardForm.WelcomeLabel1.Caption := '检测到已安装的试玩版';
    WizardForm.WelcomeLabel2.Caption :=
      '已安装版本　' + InstalledVersion + #13#10 +
      '安装包版本　{#ReleaseVersion}' + #13#10 +
      '安装方式　　' + UpdateAction + #13#10#13#10 +
      '将覆盖以下目录中的程序、本体和模组开发工具。' + #13#10 +
      InstalledDir + #13#10#13#10 +
      '无需卸载。存档、设置、玩家模组和信任配置会保留。不同版本的存档和模组可能不兼容。' + #13#10#13#10 +
      '请先关闭游戏和独立服务端。点击“下一步”核对安装信息。';
    Hint := '试玩版将沿用已安装的目录。如果移动过原版游戏，请在此重新选择资源位置。';
  end;
  AssetsPage := CreateInputDirPage(wpWelcome, '定位原版资源', '选择本机安装的 Stonehearth',
    '在 Steam 库中选择 Stonehearth 的安装文件夹。向导会检查 mods\stonehearth.smod，原版文件会保留在原处。' + #13#10#13#10 +
    Hint, False, '');
  AssetsPage.Add('原版 Stonehearth 所在目录');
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
    WizardForm.PageNameLabel.Caption := '准备' + UpdateAction;
    WizardForm.ReadyLabel.Caption := InstalledVersion + '  →  {#ReleaseVersion}　' + UpdateAction +
      '将保留存档、设置和玩家模组。';
    WizardForm.NextButton.Caption := UpdateAction + '(&I)';
  end;
end;

//避免误装进原版目录、开发项目或其他独立解压的试玩版。
function CheckDestination(): String;
var
  Base, Target: String;
begin
  Result := '';
  Base := OriginalRoot(AssetsPage.Values[0]);
  if CompareText(ExtractFileName(Base), 'mods') = 0 then Base := ExtractFileDir(Base);
  Target := AddBackslash(ExpandFileName(WizardDirValue));
  if (InstalledDir <> '') and (CompareText(Target, AddBackslash(InstalledDir)) <> 0) then begin
    Result := '更新位置与登记的试玩版目录不一致，请检查安装路径。';
    Exit;
  end;
  if (Pos(Lowercase(AddBackslash(Base)), Lowercase(Target)) = 1) or
     FileExists(Target + 'mods\stonehearth.smod') or FileExists(Target + 'Cargo.toml') or
     (FileExists(Target + 'StonehearthRustRe.exe') and not FileExists(Target + 'uninstall\unins000.exe')) then
    Result := '请为试玩版选择单独的文件夹，避免覆盖原版、开发项目或其他独立版本。';
end;

//在离开对应页面之前检查资源包和目标目录。
function NextButtonClick(CurPageID: Integer): Boolean;
var
  Reason: String;
begin
  if (CurPageID = wpReady) and Downgrade and not WizardSilent then begin
    Result := MsgBox('已安装的 ' + InstalledVersion + ' 高于安装包版本 {#ReleaseVersion}。' + #13#10 +
      '旧程序可能无法读取现有存档或加载模组。仍要降级安装吗？',
      mbConfirmation, MB_YESNO or MB_DEFBUTTON2) = IDYES;
    Exit;
  end;
  Reason := '';
  if (CurPageID = AssetsPage.ID) and (OriginalRoot(AssetsPage.Values[0]) = '') then
    Reason := '找不到 stonehearth.smod。请在 Steam 中浏览 Stonehearth 的本地文件，选择游戏目录或其中的 mods 文件夹。';
  if CurPageID = wpSelectDir then Reason := CheckDestination();
  Result := Reason = '';
  if not Result then MsgBox(Reason, mbError, MB_OK);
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
    Result := '找不到原版资源包，请返回并选择有效的 Stonehearth 目录。';
    Exit;
  end;
  Result := CheckDestination();
  if Result <> '' then Exit;
  if not WriteAssetPaths() then Exit;
  StringChangeEx(Path, '\', '/', True);
  SetArrayLength(Lines, 1);
  Lines[0] := '{"game_assets":"' + Path + '"}';
  if not SaveStringsToUTF8File(ExpandConstant('{tmp}\asset_paths.json'), Lines, False) then
    Result := '无法生成原版资源路径配置，请检查临时目录写入权限。';
end;

//同一用户重新安装时可重新确认原版资源位置。
procedure RegisterPreviousData(PreviousDataKey: Integer);
begin
  SetPreviousData(PreviousDataKey, 'GameRoot', AssetsPage.Values[0]);
end;
