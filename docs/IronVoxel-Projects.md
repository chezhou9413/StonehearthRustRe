# 用 IronVoxel 打开石炉重制版

## 工程入口

编译编辑器或游戏需要私有仓库访问权限，先按[源码构建说明](../README.md#从源码开始)将 `IronVoxel` 和游戏仓库放在同一父目录下。运行 `pwsh -File scripts/open-project.ps1`，或把根目录的 [StonehearthRustRe.ivproject](../StonehearthRustRe.ivproject) 拖到同版本编辑器。也可以直接执行 `ironvoxel-editor StonehearthRustRe.ivproject`。编辑器默认显示「3D 场景」。打开工程不会启动游戏或执行构建脚本。

## 播放和模拟

在 Windows 上，先保存改过的工程文件，再点顶栏「播放」或按 F6。编辑器会在后台构建本机客户端，同步工程的原生库，在工具栏下方运行石炉重制版。首次构建可能需要一些时间。游戏读取工程目录的资源配置、模组和存档。已安装试玩版有自己的数据目录。点击「停止」会请求游戏正常退出，然后返回编辑器。

按 F7 可在编辑器里临时模拟当前场景，再按一次恢复到模拟前的状态。按 F3 查看帧率、P95 帧耗时、绘制批次、三角形数和分区统计，也可导出 JSON。显卡支持时间戳查询时会显示 GPU 耗时。播放石炉时，顶栏显示游戏客户端上报的性能数据。

## 编辑场景

按住鼠标中键拖动旋转，滚轮缩放，WASD 平移，Page Up 和 Page Down 升降镜头。左键挖除，右键放置，数字键 1 至 6 换材质。按 E 放置或选择实体，按 G 指定目的地，Tab 循环切换地图，F5 保存。

在「场景」面板点「添加深井地图」可查看向下延伸至 Y = −2048 的螺旋栈道。用「焦点高度」跳转到指定深度，或用地图下拉框直接切回地表。F3 面板显示近、中、远景分区数量。独立游戏的调度、组队、市场和跨图事件接口见私有仓库的 `README.md`。

石炉的地图由游戏生成。编辑器初次打开工程会在 `.ironvoxel/StonehearthRustRe.ivworld` 创建独立场景，编辑内容和同名 `.regions` 分区只保存在本地，不会导入游戏或随发行包导出。

「模型库」可以搜索工程内的 `.qb` 模型。选中模型后拖动旋转、滚轮缩放，点击「重置视角」恢复默认角度。点击「放入当前场景」添加实例。在「物体」模式下用左键选择或沿地面拖动，按 R 旋转，按 Delete 删除。侧栏可调整位置、大小、颜色和重力，也可以复制物体。模拟时可点击「向上抛起」观察落地。

切换到「工程文件」，左栏可搜索客户端、服务端、模拟、核心数据、玩家模组和 ModSDK。普通文本可以修改，保存时检查外部改动与 JSON 语法。可搜索并只读查看已打包的定义。请在自己的扩展中覆盖定义。游戏的城镇存档由客户端读取，不能用编辑器的独立场景格式覆盖。

顶栏选择构建目标。`native` 表示本机。检查执行 Cargo 检查，构建生成优化版可执行文件，导出按工程清单把程序、核心原生库、核心定义和语言文件打进 ZIP。编辑器和命令行使用同一套导出器。导出不会自动覆盖已登记的试玩版。原有的 Windows 安装流程仍为 `pwsh -File scripts/package.ps1 -Install`。

## 命令行打包

以下命令在仓库根目录执行，使用本机 Rust 工具链。

```text
cargo run --release --locked --manifest-path ../IronVoxel/Cargo.toml -p ironvoxel-io --bin iv -- export StonehearthRustRe.ivproject native dist
```

也可以先安装对应的引擎工具，然后执行下列命令。最后的目录允许省略，默认写入项目旁的 StonehearthRustRe-Release。

```text
iv export StonehearthRustRe.ivproject x86_64-pc-windows-msvc dist
iv export StonehearthRustRe.ivproject x86_64-pc-windows-gnullvm dist
iv export StonehearthRustRe.ivproject x86_64-unknown-linux-gnu dist
iv export StonehearthRustRe.ivproject aarch64-apple-darwin dist
iv export StonehearthRustRe.ivproject x86_64-apple-darwin dist
```

| 平台 | 构建要求 | 包内布局 |
| --- | --- | --- |
| Windows x64 | MSVC 和 Windows SDK，或 LLVM-MinGW | StonehearthRustRe.exe、sh_server.exe 和 assets/core/bin/sh_core.dll |
| Linux | GCC 或 Clang、pkg-config、ALSA 开发库 | StonehearthRustRe、sh_server 和 assets/core/bin/sh_core.so |
| macOS | Xcode 命令行工具、对应架构的 Rust 编译目标和 macOS SDK | StonehearthRustRe.app、外置 sh_server 和 assets/core/bin/sh_core.dylib |

Windows 和 Linux 默认使用 Vulkan，macOS 使用 Metal。Windows 版石炉可在「设置 → 画面」中选择 DirectX 12，重启后生效。启动参数 `--dx12` 和 `--vulkan` 仅覆盖本次运行的选择。Linux 运行时需可用的 ALSA 设备，中文界面建议安装 fonts-noto-cjk。macOS 两种架构分别打包，保留 .app 和同级资源目录，公开分发前需要签名、公证。仅安装 Rust 的目标标准库不足以跨系统链接。

维护者可在 IronVoxel 私有仓库的 GitHub Actions 中选择 IronVoxel desktop packages，点击 Run workflow。每个目标生成两份独立产物，`IronVoxel-目标` 包含编辑器、命令行、观察服务端和许可文件，`StonehearthRustRe-目标` 包含游戏便携包。两份产物都不含引擎源码，工作流不会创建公开发布。

## 运行数据与模组

解压到可写目录。游戏会从原版只读加载美术、音频等资源。通过 `--game-assets` 参数、`STONEHEARTH_STEAM_DIR` 环境变量或游戏的路径设置选择本机资源。游戏不打包原版素材、存档、信任配置、个人路径与玩家模组。桌面便携包和开发用的完整源码工程分别保存。

`frontier` 是可选的旷野远行模组。默认城镇保留原边界。启用后允许镜头和漫步进入程序生成的外部区域，居民建造与派工仍在城内。完整安装步骤见 [模组说明](../mods/frontier/README.md)。原生模组和核心动态库需要按操作系统与 CPU 重新编译。联机仍校验原生库内容，建议所有联机方采用同平台同批次程序和相同模组。
