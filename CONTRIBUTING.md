# 参与 StonehearthRustRe

可以从复现问题、改进翻译、修正数据定义或提交代码开始。涉及多人协作的大改动，建议先在 [Issues](https://github.com/chezhou9413/StonehearthRustRe/issues) 说明希望改变的游戏行为。

## 在哪里修改

| 位置 | 内容 |
| --- | --- |
| `assets/core` 和 `crates/sh_core` | 本体模组的规则、数据和原生处理器 |
| `crates/sh_assets` | 挂载、清单、定义合并及加载校验 |
| `crates/sh_sim` | 世界模拟、居民、工坊、战斗、存档 |
| `crates/sh_client` | 窗口、输入、渲染、声音和界面 |
| `crates/sh_net` 和 `crates/sh_server` | 联机同步与独立服务端 |
| `crates/sh_mod_api`、`crates/sh_mods` 和 `crates/sh_patch` | 原生接口、模组调度和源码补丁工具 |
| `ModSDK` | 独立的开发者工作区、C 头文件、手册和枪手示例 |

物品、配方、职业和可调整的规则优先使用带命名空间的定义。让高频模拟使用加载时编译好的数据。影响世界状态的操作由房主或独立服务端结算。

## 提交前

从项目根目录执行以下命令。编译检查不需要原版游戏资源。

```powershell
$env:CARGO_TARGET_DIR = Join-Path $env:LOCALAPPDATA 'StonehearthRustRe/target'
cargo check --locked --workspace
cargo check --locked --workspace --manifest-path ModSDK/Cargo.toml
```

- PR 说明变更前后的行为以及验证范围。涉及存档、联机或原生接口时说明兼容性影响。
- 更新原生接口时同步 `crates/sh_mod_api/src/lib.rs` 和 `ModSDK/sh_mod_api/src/lib.rs`，核对 C 头文件和受影响的示例。CI 检查两份 Rust 接口是否一致。
- 只提交有权按 [MIT](LICENSE) 分发的内容。原版素材使用资源路径引用。请勿上传游戏归档、解包文件、第三方模组、私人存档、日志原件或本机编译产物。
- 报告安全问题请使用[私密渠道](SECURITY.md)。
