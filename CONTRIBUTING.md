# 参与 StonehearthRustRe

可以从复现问题、改进翻译、修正数据定义或提交代码开始。涉及多人协作的大改动，建议先在 [Issues](https://github.com/chezhou9413/StonehearthRustRe/issues) 说明希望改变的游戏行为。

## 在哪里修改

| 位置 | 内容 |
| --- | --- |
| [`crates/ironvoxel`](crates/ironvoxel/README.md) | 独立引擎工作区，包含体素世界、模拟与寻路、渲染、音频、资源读写和地图编辑器 |
| `assets/core` 和 `crates/sh_core` | 本体模组的规则、数据和原生处理器 |
| `crates/sh_assets` | 挂载、清单、定义合并及加载校验 |
| `crates/sh_sim` | 世界模拟、居民、工坊、战斗、存档 |
| `crates/sh_client` | 输入、场景提交、音源选择和游戏界面 |
| `crates/sh_net` 和 `crates/sh_server` | 联机同步与独立服务端 |
| `crates/sh_mod_api`、`crates/sh_mods` 和 `crates/sh_patch` | 原生接口、模组调度和源码补丁工具 |
| `ModSDK` | 独立的开发者工作区、C 头文件、手册和枪手示例 |

IronVoxel 的各个包共用引擎工作区的 `workspace.package.version`。游戏在根清单 `workspace.dependencies` 中同时指定路径和精确版本。`scripts/build.ps1` 按照各自的锁文件依次构建引擎与编辑器、游戏和 ModSDK 三个工作区。引擎不引用游戏包、原版资源目录或本体定义。独立服务端只引用核心与读写库。调整引擎依赖时，同时核对游戏和引擎的锁文件。

物品、配方、职业和可调整的规则优先使用带命名空间的定义。让高频模拟使用加载时编译好的数据。影响世界状态的操作由房主或独立服务端结算。

## 发行与兼容性

- 主工作区和独立 SDK 各自在 `Cargo.toml` 的 `workspace.package` 声明发行号。同步两处声明和各自的 `Cargo.lock`。安装包、主菜单、日志和性能报告读取构建版本。
- 核心包与示例包在各自的 `manifest.json` 中声明 `info.version`。需要原生接口的包在 `native.min_api` 声明最低接口等级。接口等级以 [Rust 定义](ModSDK/sh_mod_api/src/lib.rs) 的 `API_LEVEL` 为准。
- [存档格式](crates/sh_sim/src/save.rs)和[联机协议](crates/sh_net/src/protocol.rs)分别由 `SAVE_FORMAT_VERSION` 与 `NET_PROTOCOL_VERSION` 标识。改变读写格式或同步消息时，请同时核对读写双方。

## 打包试玩版

在 Windows 上安装 Inno Setup，将 `ISCC.exe` 加入 PATH 或用 `-Iscc` 指定完整路径。在仓库根目录执行以下命令。

```powershell
pwsh -File .\scripts\package.ps1
```

安装包输出到项目同级的 `StonehearthRustRe-Release` 目录。只分发安装包，玩家自行指定原版资源。要同步覆盖本机已登记的试玩版，先关闭游戏和独立服务端，再追加 `-Install`。安装程序保留存档、设置、玩家模组和信任配置。

## 提交前

从项目根目录执行以下命令。编译检查不需要原版游戏资源。

```powershell
$env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'StonehearthRustRe/target'
cargo check --locked --workspace
cargo check --locked --workspace --manifest-path crates/ironvoxel/Cargo.toml
cargo check --locked --workspace --manifest-path ModSDK/Cargo.toml
```

- PR 说明变更前后的行为以及验证范围。涉及存档、联机或原生接口时说明兼容性影响。
- 游戏与独立 SDK 通过各自的 Cargo 清单编译同一份 `ModSDK/sh_mod_api/src/lib.rs`。更新原生接口时核对 C 头文件和受影响的示例。
- 项目原创内容采用 [MIT](LICENSE) 许可。`assets/core/definitions` 下的三份原版玩法定义包单独标明来源。提交第三方内容前请确认授权范围。请勿上传完整游戏归档、本机媒体、第三方模组、私人存档、日志原件或本机编译产物。
- 报告安全问题请使用[私密渠道](SECURITY.md)。
