# Stonehearth Rust 试玩版 0.1.26 安装指南

适用于 Windows x64。请先在本机安装正版《石炉》（Stonehearth），试玩版会从原版目录读取美术、音频、词典和建筑蓝图。原版和试玩版各自保留独立目录。

## 下载哪些文件

运行安装包即可试玩。已有试玩版可原地升级，想玩模组时再下载六模组整合包。

| 下载 | 用途 |
| --- | --- |
| [`StonehearthRustRe-0.1.26-win64-Setup.exe`](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.26/StonehearthRustRe-0.1.26-win64-Setup.exe) | 安装或更新客户端和独立服务端 |
| [`StonehearthRustRe-0.1.26-Mods-Plus-DragonRider-win64.zip`](https://github.com/chezhou9413/StonehearthRustRe/releases/download/v0.1.26/StonehearthRustRe-0.1.26-Mods-Plus-DragonRider-win64.zip) | ACE 社区扩展、自定义地图、萤火虫氏族、穗灯谷鼠族、精心准备和龙骑士（含风栖群岛） |

## 安装或更新试玩版

从旧版升级时，运行 0.1.26 安装包并选择「覆盖更新」。联机时请一起更新房主、客户端和独立服务端。

1. 关闭客户端和独立服务端。已有城镇请先把试玩版目录下的 `saves` 复制到其他位置备份。**0.1.26 使用存档格式 15，升级后请新建城镇。要继续玩 0.1.25 或更早版本的城镇，请保留对应旧版和配套模组。** 城镇产生地形变化后，备份或发送存档时请一起复制 `城镇名.shsave` 和同名的 `城镇名.regions` 目录。
2. 运行上表中的安装程序。在「定位原版资源」这一步，选择含有 `mods\stonehearth.smod` 的原版目录。可以在 Steam 库中右键 Stonehearth，选择「管理 → 浏览本地文件」找到它。
3. 首次安装时，给试玩版选一个单独的文件夹。升级时核对原来的试玩版位置，选择「覆盖更新」。安装程序会保留已有的语言偏好。进入游戏后，可在「设置 → 系统 → 界面语言」切换简体中文和英文。
4. 记下安装目录。下文的「试玩版目录」就是放有 `StonehearthRustRe.exe` 和 `sh_server.exe` 的文件夹。安装程序会保留存档、设置和玩家模组。如需更新模组，请继续下一步。

若没有自动识别原版，在 `StonehearthRustRe.exe` 旁检查 `asset_paths.json`，参照[配置示例](https://github.com/chezhou9413/StonehearthRustRe/blob/v0.1.26/asset_paths.example.json)将 `game_assets` 设为含有 `mods/stonehearth.smod` 的原版目录。

安装包附带的 [Chinese Translation](https://steamcommunity.com/sharedfiles/filedetails/?id=1359505430) 由 law 制作。游戏只使用包内的简体中文词典，无需单独启用。个人词典仍可放在 `locales` 目录。

## 导入原版建筑蓝图

在建造界面打开「建筑模板 → 导入原版」，勾选蓝图，点击「导入所选」。默认读取原版目录下的 `saved_objects/stonehearth/building_templates`。也可以拖入一个 JSON 文件或目录，或粘贴路径后点击「读取」。

导入的副本保存在试玩版的 `saves/templates`，从「自定义」中选用。删除副本不会影响原图。旧建造系统的图纸请先用原版的新建造工具打开并重新保存。提示缺少资源时，请先启用提供对应资源的重制版模组。

## 图形接口与帧率

Windows 默认使用 Vulkan。要直接用 DirectX 12 启动，可在开始菜单打开「Stonehearth Rust 试玩版 (DirectX 12)」。也可在游戏目录的 PowerShell 中运行 `.\StonehearthRustRe.exe --dx12` 或 `.\StonehearthRustRe.exe --vulkan`。这两种参数只影响当次运行。

在「设置 → 画面」里保存图形接口后，重启游戏生效。帧率上限默认 120 FPS，应用后即时生效。选择「不限帧」时仍保留垂直同步。

如果遇到卡顿，悬停在速度按钮上方的耗时条可查看各阶段用时。按 F11 打开当前日志，查找 `[gpu]` 可查看图形接口、显卡和驱动信息，以及取帧、提交和呈现耗时。

## 问题反馈

在主菜单点「反馈」，或点击城镇右上角日期下方的卷轴图标，也可按 Esc 进入「石炉反馈中心」。默认按 **F8** 可同时打开反馈窗口并截取当前游戏场景，快捷键可在设置中调整。截图保留场景光照和特效，排除界面。点击缩略图可放大或移除，点「提交反馈」后才会发送。

选择分类，填写描述及 QQ 号或邮箱。成功提交后，本机记住联系方式、分类及相关模组。点「清除预设」可清除这些信息。「我的反馈」按本机最近 100 个反馈编号查询公开状态和开发者备注。

- **提交后立即公开**的问题描述、版本、截图、图片和视频会显示在「反馈公示」。请检查画面和描述，避免带入私人信息。最多 12 个媒体文件，图片支持 PNG、JPEG 和 WebP，每张最多 15 MiB。视频支持 MP4 和 WebM，每段最多 100 MiB。全部附件合计最多 200 MiB。
- **仅开发者可见**的资料包括联系方式、系统环境、实际加载的模组和版本清单及最近 96 KiB 日志。反馈闪退可切换为上次日志。可另外附上一个本地存档，单机玩家和联机房主还可在提交时复制现场，不占用原存档槽。场景截图和提交时的世界可能相隔一段游戏时间。
- 场景压测结束后可勾选最近的压测报告。性能分析报告和它引用的时间线作为另一项，两项可同时勾选。结案满 30 天后清理视频、存档和诊断材料，继续保留文字、图片、状态和备注。

游戏内置反馈服务的专用证书，无需安装系统证书。[公示网页](https://110.42.63.59:18443/)需要浏览器单独信任专用证书。证书位于安装目录下的 `ModSDK/source/crates/sh_client/assets/feedback-ca.crt`，SHA-256 指纹为 `93ED32C176541F5D3B9EC7626EF697371175CEA1AB013348137E73E0BAA293E7`。如无法验证证书，请在游戏内查看公示。连接中断后可重提原草稿，或将诊断 ZIP 导出至 `logs/feedback` 私下分享给开发者。

## 解压和启用模组

安装程序会保留玩家模组。**使用六模组整合包时，请换用上表中的 0.1.26 版。** 本版更新了穗灯谷的守卫定义。

1. 关闭游戏和独立服务端。更新模组时，先将下方列出的同名旧文件夹移到 `mods` 以外备份。
2. 对整合包选择「全部提取」，将目标位置设为 **试玩版目录**。压缩包已包含 `mods` 文件夹。解压后核对以下路径，避免出现 `mods\mods`。

```text
试玩版目录
├─ StonehearthRustRe.exe
├─ sh_server.exe
└─ mods
   ├─ windroost
   │  └─ manifest.json
   ├─ stonehearth_ace
   │  ├─ manifest.json
   │  └─ bin\stonehearth_ace.dll
   ├─ extra_map_options
   │  ├─ manifest.json
   │  └─ bin\extra_map_options.dll
   ├─ swamp_goblins
   │  ├─ manifest.json
   │  └─ bin\swamp_goblins.dll
   ├─ reedfolk
   │  └─ manifest.json
   └─ prepare_carefully
      └─ manifest.json
```

3. 启动试玩版，在「模组管理」中点击「重新扫描」，启用想玩的模组。
4. ACE、自定义地图和萤火虫氏族均为 **0.1.1**，带有会在本机执行的 DLL。确认来源后，逐个勾选「信任此模组的原生代码」。穗灯谷鼠族 **0.3.1**、精心准备 **0.1.0** 和龙骑士 **0.6.0** 无需信任原生代码。
5. 保留本体默认顺序，在本体之后依次排列 **龙骑士 → ACE → 自定义地图 → 萤火虫氏族 → 穗灯谷鼠族 → 精心准备**。跳过未安装或未启用的项目。
6. 点击「保存并热重载」，确认没有错误后重新启动试玩版并新建世界。启用对应模组后，可在王国页选择「萤火虫氏族」或「穗灯谷」，在选址页打开「自定义地图」。启用「精心准备」后，在名册页编辑炉民的外观、属性和特性，在物资页选择物品和金币。ACE 的入门操作见 `mods\stonehearth_ace\README.md`。
7. 龙骑士 0.6.0 需要本包的客户端和服务端。按 F6 进入漫步，面向开阔平地按 Q 呼唤潮剪龙，按 Shift + Q 呼唤烬角龙。按 E 上鞍，骑乘烬角龙时按 R 切换扇形喷火和火球，鼠标左键攻击。两种攻击均可破坏地形和己方已完工建筑。从 0.4.0 以前的群岛版本升级时请新建群岛地图。详见 `mods\windroost\README.md`。

## 联机和常见问题

- **联机前**，房主、所有客机和独立服务端都使用本页同一批文件。各台电脑分别设置模组启用顺序和 DLL 信任。使用独立服务端时，先在同目录的客户端保存配置，关闭客户端后再启动 `sh_server.exe`。
- **联机人数**可在客户端建房时设为 2 至 16 人，包含房主。独立服默认不限同时在线人数，等同于 `--max-players 0`。需要限制为 16 位真人时使用 `--max-players 16`。除系统城镇外，每个独立服世界可分配 255 个玩家城镇编号。离线城镇保留编号，使用原名即可重连。
- **找不到模组**时，检查是否解压到了原版目录，或多套了一层带版本号的文件夹。以 ACE 为例，正确位置是 `mods\stonehearth_ace\manifest.json`。将 ZIP 留在 `mods` 中不会自动安装。
- **提示清单损坏或版本不符**时，在「关于 → 版本声明」核对存档格式 15、联机协议 47 和模组接口等级 13。即便版本号相同，也请确保联机各方使用同一批次的客户端、服务端和模组整合包。
- **下载中断或怀疑文件损坏**时，在下载文件夹打开 PowerShell，运行 `Get-FileHash -Algorithm SHA256 .\*.zip, .\*.exe`，将结果与[发布页](https://github.com/chezhou9413/StonehearthRustRe/releases/tag/v0.1.26)对应附件的 SHA-256 比对。
