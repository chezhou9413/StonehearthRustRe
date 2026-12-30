#Requires -Version 7.0
param(
    [switch]$Install,
    [string]$Iscc = 'ISCC.exe'
)

$ErrorActionPreference = 'Stop'
$root = Split-Path -Parent $PSScriptRoot
$compiler = (Get-Command -Name $Iscc -CommandType Application).Source
$metadata = cargo metadata --no-deps --locked --format-version 1 --manifest-path "$root\Cargo.toml"
if ($LASTEXITCODE -ne 0) { throw '无法读取工作区版本' }
$version = ($metadata | ConvertFrom-Json).packages.Where({ $_.name -eq 'sh_client' }).version
$setup = Join-Path "$root-Release" "StonehearthRustRe-$version-win64-Setup.exe"

#从原版所在的 Steam 库同步汉化包，安装程序和便携版共用同一份只读词典。
$translation = 'assets\base\locales\chinese_translation.smod'
$game = $env:STONEHEARTH_STEAM_DIR
if (!$game -and (Test-Path -LiteralPath "$root\asset_paths.json")) {
    $game = (Get-Content -LiteralPath "$root\asset_paths.json" -Encoding UTF8 -Raw | ConvertFrom-Json).game_assets
}
if ($game) {
    $game = [IO.Path]::GetFullPath($game, $root)
    if ([IO.Path]::GetExtension($game) -eq '.smod') { $game = Split-Path -Parent $game }
    if ((Split-Path -Leaf $game) -eq 'mods') { $game = Split-Path -Parent $game }
    $pack = [IO.Path]::GetFullPath('..\..\workshop\content\253250\1359505430\chinese_translation.smod', $game)
    if (Test-Path -LiteralPath $pack -PathType Leaf) {
        Copy-Item -LiteralPath $pack -Destination "$root\$translation" -Force
    }
}
if (Test-Path -LiteralPath "$root\$translation") { Write-Host "包含中文翻译包 $translation" }

#复用源码构建流程，确保程序、DLL 和安装包来自同一次构建。
& "$PSScriptRoot\build.ps1"
& $compiler /Q "/DSourceRoot=$root" "/DReleaseVersion=$version" "$PSScriptRoot\installer\StonehearthRustRe.iss"
if ($LASTEXITCODE -ne 0) { throw "安装包编译失败，退出码 $LASTEXITCODE" }
Write-Host "已生成 $setup"
if (!$Install) { return }

# 只升级当前用户登记的试玩版，继续使用原来的快捷方式和资源配置。
$key = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\StonehearthRustRe_is1'
$destination = [IO.Path]::TrimEndingDirectorySeparator((Get-ItemPropertyValue -LiteralPath $key -Name InstallLocation))
if (!(Test-Path -LiteralPath "$destination\uninstall\unins000.exe")) {
    throw "未找到已安装的试玩版，请检查安装记录 $destination"
}
$busy = Get-Process -Name StonehearthRustRe,sh_server,sh_patch,sh_workbench -ErrorAction SilentlyContinue |
    Where-Object { $_.Path -and (Split-Path -Parent $_.Path) -in $destination,"$destination\ModSDK\tools" }
if ($busy) { throw "请先关闭占用安装文件的程序 $($busy.Name -join '、')" }

$log = Join-Path $env:LOCALAPPDATA 'StonehearthRustRe\install.log'
$flags = @('/VERYSILENT', '/SUPPRESSMSGBOXES', '/NORESTART', '/NOCLOSEAPPLICATIONS',
    '/NORESTARTAPPLICATIONS', '/SP-', "/DIR=`"$destination`"", "/LOG=`"$log`"")
$process = Start-Process -FilePath $setup -ArgumentList $flags -WindowStyle Hidden -Wait -PassThru
if ($process.ExitCode -ne 0) { throw "覆盖安装失败，退出码 $($process.ExitCode)，日志 $log" }

if ((Get-ItemPropertyValue -LiteralPath $key -Name DisplayVersion) -ne $version) {
    throw "安装版本与 $version 不符，日志 $log"
}
$files = 'StonehearthRustRe.exe','sh_server.exe','assets\core\bin\sh_core.dll',
    'assets\core\manifest.json','assets\core\data\ui.json','ModSDK\Interface.md',
    'ModSDK\examples\town_notes\manifest.json','ModSDK\examples\town_notes\data\ui.json',
    'assets\core\definitions\stonehearth.zip','assets\core\definitions\rayyas_children.zip',
    'assets\core\definitions\northern_alliance.zip',
    'ModSDK\gunner\bin\sh_gunner.dll','ModSDK\tools\sh_patch.exe',
    'ModSDK\tools\sh_workbench.exe',
    'ModSDK\include\sh_mod.h',
    'ModSDK\API13.md',
    'ModSDK\API14.md',
    'assets\core\data\defs\construction.json',
    'assets\core\data\defs\anvil_facing.json',
    'assets\core\data\defs\forge_facing.json',
    'assets\core\data\defs\workbench_facing.json',
    'assets\core\data\defs\iron_door_origin.json',
    'assets\core\data\defs\mortar.json',
    'assets\core\data\defs\modifiers.json',
    'ModSDK\sh_inspector\bin\sh_inspector.dll',
    'ModSDK\api13_probe\bin\api13_probe.dll',
    'ModSDK\sh_caves\bin\sh_caves.dll',
    'ModSDK\sh_dragon_call\bin\sh_dragon_call.dll',
    'ModSDK\sh_banter\bin\sh_banter.dll',
    'ModSDK\sh_aquarium\manifest.json',
    'ModSDK\sh_capacity\manifest.json',
    'ModSDK\sh_cave_wildlife\manifest.json',
    'ModSDK\sh_marksman\manifest.json',
    'ModSDK\sh_overhaul\manifest.json'
if (Test-Path -LiteralPath "$root\$translation") { $files += $translation }
foreach ($file in $files) {
    if ((Get-FileHash -LiteralPath "$root\$file").Hash -ne (Get-FileHash -LiteralPath "$destination\$file").Hash) {
        throw "安装文件与构建结果不一致 $file"
    }
}
Write-Host "已覆盖安装并校验 $version，安装位置 $destination"
