# Stonehearth Rust 试玩版 0.1.12 安装指南

适用于 Windows x64。请先在本机安装正版《石炉》（Stonehearth），试玩版会从原版目录读取美术、音频、词典和建筑蓝图。原版和试玩版各自保留独立目录。

## 下载哪些文件

打开 [0.1.12 发布页](https://github.com/chezhou9413/StonehearthRustRe/releases/tag/v0.1.12)，展开 **Assets**。只玩本体时下载下表中的安装包即可。三个可选模组沿用此前发布的 **0.1.1** 版，单独下载。

| 下载 | 用途 |
| --- | --- |
| [StonehearthRustRe-0.1.12-win64-Setup.exe](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.12/StonehearthRustRe-0.1.12-win64-Setup.exe) | 安装或更新客户端和独立服务端 |
| [stonehearth_ace-0.1.1-win64.zip](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.7/stonehearth_ace-0.1.1-win64.zip) | ACE 社区扩展，加入水井、酿酒、水力磨坊和工艺系统 |
| [extra_map_options-0.1.1-win64.zip](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.7/extra_map_options-0.1.1-win64.zip) | 自定义地图，在选址时调整地图大小、湖泊和河流 |
| [swamp_goblins-0.1.1-win64.zip](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.7/swamp_goblins-0.1.1-win64.zip) | 沼泽哥布林，加入萤火虫氏族、沼泽群系和驯兽师 |

页面底部的 **Source code** 是开发源码，玩家可以跳过。每个模组都带有会在本机执行的 DLL。请从本页链接下载，核实来源后再启用。

## 安装或更新试玩版

1. 关闭客户端和独立服务端。已有城镇请先把试玩版目录下的 `saves` 复制到其他位置备份。**本版读取存档格式 11。0.1.7 的格式 10 存档不能直接载入，请保留旧版和对应模组以继续游玩旧城镇。**
2. 运行上表中的安装程序。在「定位原版资源」这一步，选择含有 `mods\stonehearth.smod` 的原版目录。可以在 Steam 库中右键 Stonehearth，选择「管理 → 浏览本地文件」找到它。
3. 首次安装时，给试玩版选一个单独的文件夹。升级时核对原来的试玩版位置，选择「覆盖更新」。安装程序会保留已有的语言偏好。进入游戏后，可在「设置 → 系统 → 界面语言」切换简体中文和英文。
4. 记下安装目录。下文的「试玩版目录」就是放有 `StonehearthRustRe.exe` 和 `sh_server.exe` 的文件夹。更新安装程序会保留存档、设置和玩家模组。三个模组需要分别更新。

## 解压和启用模组

1. 在试玩版目录中打开 `mods` 文件夹，没有就新建。更新模组时，先将同名旧文件夹移到 `mods` 以外备份，避免混入旧文件。
2. 对每个模组 ZIP 选择「全部提取」，把目标位置直接设为 **试玩版目录下的 `mods`**。每个 ZIP 已经带有一层模组文件夹。解压完成后，按选装内容核对以下路径。

```text
试玩版目录
├─ StonehearthRustRe.exe
├─ sh_server.exe
└─ mods
   ├─ stonehearth_ace
   │  ├─ manifest.json
   │  └─ bin\stonehearth_ace.dll
   ├─ extra_map_options
   │  ├─ manifest.json
   │  └─ bin\extra_map_options.dll
   └─ swamp_goblins
      ├─ manifest.json
      └─ bin\swamp_goblins.dll
```

3. 从开始菜单打开「Stonehearth Rust 试玩版」，或直接运行 `StonehearthRustRe.exe`。进入主菜单的「模组管理」，点击「重新扫描」，逐个选中并启用已下载的模组。
4. 核对各模组版本均为 **0.1.1**。确认来源后，逐个勾选「信任此模组的原生代码」。程序会记住同名模组的信任状态，替换文件前也请核对来源。
5. 保留本体默认顺序。三个模组都启用时，依次放在本体之后，顺序为 **ACE → 自定义地图 → 沼泽哥布林**。选装时跳过未安装的项目。
6. 点击「保存并热重载」，确认没有错误后重新启动试玩版并新建世界。启用沼泽后，王国页会出现「萤火虫氏族」。启用自定义地图后，选址页会出现「自定义地图」。ACE 的入门操作见 `mods\stonehearth_ace\README.md`。

## 联机和常见问题

- **联机前**，房主、所有客机和独立服务端都使用本页同一批文件。各台电脑分别设置模组启用顺序和 DLL 信任。使用独立服务端时，先在同目录的客户端保存配置，关闭客户端后再启动 `sh_server.exe`。
- **找不到模组**时，检查是否解压到了原版目录，或多套了一层带版本号的文件夹。以 ACE 为例，正确位置是 `mods\stonehearth_ace\manifest.json`。将 ZIP 留在 `mods` 中不会自动安装。
- **提示清单损坏或版本不符**时，先用本页安装包更新程序。在「关于 → 版本声明」核对存档格式 11、联机协议 22 和模组接口等级 8，再核对各模组版本。
- **下载中断或怀疑文件损坏**时，在下载文件夹打开 PowerShell，运行 `Get-FileHash -Algorithm SHA256 .\*.zip, .\*.exe`，把结果与[安装包校验值](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.12/SHA256SUMS.txt)或[模组校验值](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.7/SHA256SUMS.txt)比对。
