# StonehearthRustRe

[![Windows](https://github.com/chezhou9413/StonehearthRustRe/actions/workflows/check.yml/badge.svg)](https://github.com/chezhou9413/StonehearthRustRe/actions/workflows/check.yml) [![License MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

一个非官方的《石炉》Rust 重实现项目，面向 Windows x64。玩家可以建设聚落、安排居民转职和生产、指挥队伍战斗，也可以与其他玩家联机经营城镇。项目仍在开发，玩法和存档与原版存在差异。

**编译源码无需原版游戏。运行客户端和独立服务端都需要本机的合法 Stonehearth 安装。** 本仓库不分发原版资源包。项目与原作开发商和发行商无隶属关系。

An unofficial Rust reimplementation for Windows x64. Building requires no game data. Playing or hosting requires your own Stonehearth installation. See [Build and run](#build-and-run) for the short English guide.

## 从源码开始

准备 Git、PowerShell 7 和支持 Rust 2024 的 Windows x64 稳定版 Rust 工具链。使用 MSVC 工具链时请安装 Visual Studio Build Tools 的「使用 C++ 的桌面开发」工作负载和 Windows SDK。

```powershell
git clone https://github.com/chezhou9413/StonehearthRustRe.git
Set-Location StonehearthRustRe
pwsh -File .\scripts\build.ps1
```

[构建脚本](scripts/build.ps1)依次编译主工作区和 ModSDK，把客户端、服务端、核心玩法 DLL、枪手示例 DLL 和源码补丁工具放到各自的运行目录。编译缓存位于 `%LOCALAPPDATA%\StonehearthRustRe\target`。重新构建前请关闭正在使用这些文件的程序。

### 指定原版安装

从常用 Steam 库自动发现主包时，可直接启动。安装在其他位置时，复制 [配置示例](asset_paths.example.json) 为 `asset_paths.json`，将 `game_assets` 改为包含 `mods/stonehearth.smod` 的游戏安装目录。也可单次传入 `--game-assets`。详见[只读资源挂载](docs/外部资源挂载.md)。

```powershell
.\StonehearthRustRe.exe
```

### 联机

```powershell
.\sh_server.exe --port 27550 --max-players 8
```

在客户端的「多人联机」中输入服务器地址。同机连接可填写 `127.0.0.1:27550`。各端应使用同一提交构建的程序、相同的原版资源、模组 DLL 和加载顺序。更新后无法加载旧存档时请保留备份并新建地图。

## 自定义玩法

核心玩法本身就是 [`sh_core`](assets/core/manifest.json) 模组。它和玩家扩展共用清单、JSON 定义、数据补丁和原生 DLL 绑定。寻路、派工、生产结算和渲染由 Rust 处理。自定义行为可以通过事件、命令、UI 接口或编译期源码补丁接入。

[枪手示例](ModSDK/gunner/README.md)包含职业成长、四件火器、铁匠配方、动画、粒子、音效和战绩面板。在主菜单「模组管理」中选择「生成枪手示例」，核对来源后启用。生成的副本在 `mods/gunner`，更新 SDK 不会覆盖它。

![枪手示例的服装和四件火器预览](ModSDK/gunner/preview.png)

| 想做什么 | 从这里开始 |
| --- | --- |
| 定义物品、配方、事件 | [核心数据与模组规则](docs/Mod-事件规则与脚本.md) |
| 编写 DLL 和界面 | [ModSDK](ModSDK/README.md) · [C 头文件](ModSDK/include/sh_mod.h) · [UI 接口](ModSDK/UI.md) |
| 调整职业和战斗行为 | [职业派工](ModSDK/Automation.md) · [分步任务](ModSDK/WorkSteps.md) · [战斗接口](ModSDK/Combat.md) |
| 给 Rust 函数打补丁 | [源码补丁与加载顺序](ModSDK/SourcePatches.md) |
| 添加或覆盖翻译 | [语言包说明](locales/README.md) |

原生 DLL 和源码补丁能执行本机代码。请先审查来源，详见[安全说明](SECURITY.md)。

## Build and run

1. Install Git, PowerShell 7 and a stable Windows x64 Rust toolchain with a compatible linker. Clone the repository and run `pwsh -File .\scripts\build.ps1` from its root.
2. If Steam discovery misses your installation, copy `asset_paths.example.json` to `asset_paths.json` and set `game_assets` to the folder containing `mods/stonehearth.smod`.
3. Run `.\StonehearthRustRe.exe` for the client or `.\sh_server.exe` for a dedicated server. Use matching builds, assets and enabled mods on all peers. Only load native mods you trust.

## 参与和许可

请阅读[贡献指南](CONTRIBUTING.md)和[行为准则](CODE_OF_CONDUCT.md)。项目原创代码、文档、核心定义和自制示例资源采用 [MIT 许可](LICENSE)。Stonehearth 的名称、原版代码和游戏资源归相应权利人所有。仓库中的资源路径用于本机挂载，第三方依赖沿用各自的许可证。
