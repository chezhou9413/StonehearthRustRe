# StonehearthRustRe

[![Windows ModSDK](https://github.com/chezhou9413/StonehearthRustRe/actions/workflows/check.yml/badge.svg)](https://github.com/chezhou9413/StonehearthRustRe/actions/workflows/check.yml) [![License MIT](https://img.shields.io/badge/license-MIT-blue)](LICENSE)

一个非官方的《石炉》Rust 重实现项目，面向 Windows x64。玩家可以建设聚落、安排居民转职和生产、指挥队伍战斗，也可以与其他玩家联机经营城镇。项目仍在开发，玩法和存档与原版存在差异。

**编译游戏需要私有引擎 IronVoxel 的访问权限。运行客户端和独立服务端都需要本机的合法 Stonehearth 安装。** 使用试玩版或独立 ModSDK 无需引擎源码。核心模组自带玩法定义。本机安装提供美术、音频、词典和建筑蓝图。项目与原作开发商和发行商无隶属关系。

An unofficial Rust reimplementation for Windows x64. Building the game requires access to the private IronVoxel repository. Playing or hosting requires your own Stonehearth installation. Choose English during setup or open **Settings → System → Language** in the game.

**[Download the playtest](https://github.com/chezhou9413/StonehearthRustRe/releases/latest)** · [English installation guide](docs/Install-en.md) · [Build and run](#build-and-run) · [Help with translations](locales/README.md)

## 参加试玩

**[下载最新版安装包](https://github.com/chezhou9413/StonehearthRustRe/releases/latest)** · [安装指南和可选模组](docs/Install-zh-CN.md) · [反馈问题](https://github.com/chezhou9413/StonehearthRustRe/issues)

运行以 `win64-Setup.exe` 结尾的 Windows x64 安装包。可选模组包二选一，`Mods-win64.zip` 包含 ACE 社区扩展、自定义地图、萤火虫氏族、穗灯谷鼠族和[精心准备](mods/prepare_carefully/README.md)，`Mods-Plus-DragonRider-win64.zip` 还包含龙骑士和风栖群岛。直接解压到 `StonehearthRustRe.exe` 所在目录，压缩包已包含 `mods` 文件夹。

1. 准备 Windows x64 和本机安装的 Stonehearth，运行试玩版安装包。向导中先选择含有 `mods/stonehearth.smod` 的原版目录，再单独选择试玩版安装目录。
2. 从开始菜单打开「Stonehearth Rust 试玩版」，新建城镇。联机时让所有参与者使用同一安装包，并核对模组及加载顺序。
3. 在主菜单点「反馈」，或在游戏内按 Esc 选择「问题反馈」。填写复现步骤并预览，确认后即可提交，无需登录 GitHub。描述、版本和勾选的环境信息会公开，所选日志仅供开发者查阅，保留 30 天。重启后选「上次闪退」可附带上一次日志。无法联网时可以导出 ZIP，分享前请核对隐私信息。性能问题可另附同一次采集的 `profile-*.json` 和 `profile-*.jsonl`。

### 试玩版 0.1.22 · 建造、仓储与 ACE 种植

**如果 0.1.22 在 63% 处加载失败，请重新下载安装包，选择「同版本修复」，或使用更新后的便携版。** 0.1.22 模组整合包无需重下。

**从 0.1.21 或更早版本升级到存档格式 14 时需要新建城镇。** 请先备份 `saves`。要继续玩格式 13 的城镇，请保留旧版游戏和配套模组。使用旧版 ACE 时请另行更新本版整合包。联机协议为 42，房主、客户端和独立服务端请一起升级，使用相同的模组和加载顺序。

- 未开启 ACE 时，萤火虫氏族的「流萤集市」配方能正确识别「盆栽猫尾草」，出发车和宠物食盆也能正常加载。修复启用 ACE 后鱼肉和宠物粮因缺少居民分餐动作而加载失败的问题。
- 修正屋顶高度、组合家具支撑判断和部分工作台朝向。工人会优先砌好手边能施工的方块。点选树冠下的居民和物品更方便。
- 捕兽者收笼时分别结算捕兽收获和猎物掉落，两项仍有可能都为空。额外收获技能只加成前者，驯服的猎物会成为宠物。
- ACE 按王国开放初始作物，按城镇晋升路线解锁图纸。修复栽培盆专用种子无法解锁植物、部分花盆植株错位和收获奖励缺失的问题。
- 堆场、箱柜和工坊补给箱按各自的筛选条件收货。修复宠物无法吃专用饲料、牧人取料后无法返回牧场的问题。
- 修正配方的金币用量和结算，改善弓箭手训练时的站位，减少治疗动作被自动索敌打断的情况。
- 房主可以设置每座城镇的人口上限。直连被拒绝时，游戏会提示检查端口和房间状态。
- 单机 Esc 菜单静止后暂停持续重绘。游戏内反馈支持 Windows 手动代理，连接超时时可复制不含日志的公开摘要，打开 GitHub 手动提交。

### 试玩版 0.1.21 · 游戏内反馈、剧情、联机与建造

- 琥珀石氏族兔人加入城镇时会显示本地化姓名。读档时会修正仍显示翻译键的兔人姓名。
- 启用 ACE 时，接受老可汗的挑战即可解锁侦察大锣。已经在等这面锣的城镇读档后会补发配方。由 4 级铁匠使用高级砧制作，任务窗口会标明所需工作台。
- 主菜单和 Esc 菜单可直接提交问题或建议，无需 GitHub 账号。提交后可复制编号或查看进度。
- 上次运行记录到程序异常时，重启会提示是否反馈。提交前可预览摘要、选择是否附带环境信息和日志，也可以导出 ZIP。
- 修正从 0.1.19 更新时误报降级的问题。
- 亡灵墓地、哥布林营地等据点会检查整片地面和驻军落脚点，避免营地跨在两层台地上或陷进水沟。
- 哥布林索贡来信会说明期限、交货和拒绝的后果。收起后可以重新打开清单，交货时会复核本城可用物资。
- 联机时，私人任务由收信城镇答复，各玩家可分别关闭战斗提醒。玩家离线时，商队回访和部分剧情的等待计时暂停。
- 修正工作台、桌柜和箱子的朝向。降低建造、放置和挖掘时的网格亮度，分墙时标出两侧距离，退出设计器后隐藏未开工的预设。
- 新画或拉伸的同类方块可与相邻结构连成一体。炉民步幅随实际移动距离变化，减少滑步。
- 城镇库存排除未拾取的野外物资、遗迹陈设和未开启的宝箱。工坊可定位成熟作物、野生资源和已选种的种植容器，果树的采摘与砍伐分别结算。

### 试玩版 0.1.19 · 大型城镇联机、战斗与制作

**版本号仍为 0.1.19，联机协议已升至 40。** 在「关于 → 版本声明」中仍看到协议 39 的玩家，请重新下载安装包或便携版。房主、客户端和独立服务端须一起更新。格式 13 的存档和已安装的 0.1.19 模组整合包可继续使用。

- 大型城镇的地图数据分段传输，修复加入房间时提示网络帧超出安全上限的问题。减少建筑、工单、植物和城镇日志的重复传输。
- 炉民和敌人追击后出手时，模型、弹道和命中特效按同一时间播放。近战命中时再次检查距离和遮挡。
- 修正已有材料却显示缺料的情况。制作面板会区分已领取或预留、待入库和暂不可领取的材料。

#### 狩猎、制作与建造

- 选中北方联盟弓箭手，右键点击可狩猎的动物即可追猎，无需划区。选中动物可查看追猎者或无法出动的原因。
- ACE 捕兽区可按当地物种选择更多猎物。收陷阱、牧场屠宰和击败部分怪物可获得骨材。纺织工的纺锤可以使用任意骨头。
- 补齐 ACE 配方中的通用材料名称和图标，修正普通布卷、羽毛、谷物、面粉、禽肉、草药等物品无法用于对应配方的问题。
- 修复动物在视野边缘反复消失、地形透视空白或旧隧道不显示的问题。
- 修路时工人会接着开挖附近的路基。修复工匠反复取料不生产的问题，改善有桥时的过河路线。
- 补齐木匠的宠物床配方，修正草药师实验台朝向和草药壶内植株位置。家具可以放在地毯上，ACE 农田收获的草可用于制床。
- 修复萤火虫氏族沼泽缺少专属植物、驯兽师交战时原地踏步的问题。

### 试玩版 0.1.18 · 安装更新与 ACE 龙的战斗动作

**遇到升级被拦截或 ACE 龙在战斗中分体的玩家，请重新下载本页的安装包或便携版。** 本次修复沿用联机协议 38。联机时请同步更新房主、客户端和独立服务端。已有的龙骑士 0.6.0 和精心准备 0.1.0 可以继续使用。

- 修正安装器对单独存放的原版资源包的误判。升级遇到目录冲突时，会提前显示原因和两个目录的位置。
- 修正 ACE 铜龙、火龙、冰龙和自然龙在成熟及成年阶段误用幼龙骨架的问题。战斗待机、追击和抓击使用对应的龙动作。
- 工人不再自动前往敌营搬木料。使用「拾取物品」（默认 Shift + L）框选营地物资和被抢走的货物，部分物品也能单独点选。拆掉敌方堆场后，货物仍留在原地。
- 修复个别炉民饱食度很低却一直待命的问题。站位被家具或植株挡住时会先找出口，选中炉民可以查看等待进食的原因。
- 建筑蓝图、落地模型和放置框共用家具的实际尺寸和旋转基准，修正了桌椅、货架等配件的偏移和格线重叠。选中旅客、商人、魔像和植物时显示对应外观。
- 在「设置 → 画面」可将界面缩放至 60% 至 200%。调整联机大厅排版，改善远程控制时的视角漂移和进入地图时的闪烁。
- 开局人数按名册生效。[精心准备](mods/prepare_carefully/README.md) 支持调整开局物资、金币、炉民外观、属性与特性。回到以前的职业时会恢复该职业的等级和剩余经验。
- 启用 ACE 后，选中石烤炉、窑炉或锻炉即可勾选允许补充的燃料。石烤炉默认使用柴火，点击「恢复默认」可恢复各炉具自己的选择。
- 启用[龙骑士](ModSDK/examples/windroost/README.md)后，按 F6 漫步，面向开阔平地按 Shift + Q 呼唤烬角龙，按 E 上鞍。按 R 切换扇形喷火和火球，鼠标左键攻击。两种攻击都能点燃敌人、破坏地形和己方已完工建筑。

远距离搬移家具时，工人会沿梯子和跨层通路送达。用采集工具框选已放置的木材、石料、黏土或麦捆堆，工人会分批拆出原料。货架和篮筐会显示实际存放的物品。

选中动物时，左下角显示对应的模型。修正北方联盟冬季工人服缺少外套和发型、果树采收后变成巨大原木的问题。

取消工程或拆除整栋建筑后，工人挖掉的地块会按原材质回填。地基挖出的土石留作回填，普通采矿仍会掉落物资。

**升级前请备份存档，升级后请新建城镇。** 本版使用存档格式 13，模组接口等级仍为 11。格式 12 的城镇请用对应旧版继续游玩。

### 试玩版 0.1.17 · 家具摆放、分层采集与寻路

摆放家具时左键拖动可成排放置，右键拖动可旋转镜头。右击待放家具可撤单，右击空地退出。修正了占地格线重叠和部分货架、木质工作架、工程师工作台的朝向。调整房间时会显示长、宽、高，再次点击等高直墙的分段柱可合并墙段。

框选采集只选中起点所在地层的采集物。城镇库存上限可在「设置 → 玩法」调整或取消。储存区设为不收货后，尚未搬走的物品仍计入库存。

存档列表可显示城镇截图。宠物优先使用宠物床，跟随主人时会按实际楼层寻路。修复了队员在梯顶换令后卡住、炉民在水中难以选中和城镇晋升时缺少庆祝的问题。

**联机协议已升至 34。** 请将客户端和独立服务端一起更新到 0.1.17。存档格式仍为 12，模组接口等级仍为 11。深井地图的操作见[工程指南](docs/IronVoxel-Projects.md)。

### 试玩版 0.1.16 · 原版蓝图导入、炮楼配件与农田派工

第二次构建仍显示 0.1.16。打开「建造 → 建筑模板 → 导入原版」，勾选玩家蓝图后即可从「自定义」中选用。可直接拖入 JSON 文件或文件夹。副本保存在 `saves/templates`，原图保持不变。

Windows 安装包和便携版附带 law 制作的 [Chinese Translation](https://steamcommunity.com/sharedfiles/filedetails/?id=1359505430)。游戏只加载简体中文词典。自行打包时，`scripts/package.ps1` 会从 `STONEHEARTH_STEAM_DIR` 或 `asset_paths.json` 指向的 Steam 库读取已订阅的汉化包。

炮楼和旅店压测的施工队可以接手门窗与家具安装。更新后点击「重新测试」，让施工队按新分工进场。选中炮楼时，名称会按当前语言显示。

农民按实际田格距离接活，优先在脚下和相邻格连续翻土、播种。远处农民还在赶路时，附近的农民可以接手。临近到达或已经开工的任务保留给原来的农民。

### 试玩版 0.1.15 · 地形预加载与建造体验

旋转镜头时会提前准备焦点周围的地表、水面和挖掘切层，优先显示画面中央的地形。调整了树木换季、道路预览和室内光照。Windows 玩家可在「设置 → 画面」选择 Vulkan 或 DirectX 12，重启游戏后生效。

放置菜单支持连续输入和多关键词搜索。退出搜索后可以用 WASD 移动镜头，也可以用快捷键旋转家具。选中可移动的植物或容器后，默认按 Shift+M 搬移、Shift+U 收起。单人玩家和联机房主可在「设置 → 游戏玩法」将每座城镇的人口上限调整至 1000。

使用龙骑士联机时，旁观者看到的飞行、转向和拍翼会连续播放。骑手、名牌和掠水水花跟随同一套姿态。

**升级前请备份存档。** 本版采用 IronVoxel 1.0.0-rc.1，使用存档格式 12、联机协议 33 和模组接口等级 11。转移城镇时请同时复制 `.shsave` 文件和同名的 `.regions` 目录。原有格式 11 城镇需用对应旧版打开。联机各方请在「关于 → 版本声明」核对协议和模组。

外派队伍由引擎独立调度。模组场景可独占画面，使用返回键即可重新查看城镇，队员仍留在原来的地图。打开开发者工具的「性能分析」，开始采集后选择 IronVoxel 页签，可以查看地形内存、显存、GPU 绘制耗时、寻路与外派人数。

### 试玩版 0.1.14 · 房屋改建与成排摆放

选中保留设计图的已竣工房屋，点击「改建房屋」即可开孔、改墙或补砌。确认前可查看拆除和新砌的格数。

摆放家具时，左键拖动可按库存成排摆放，右键拖动可旋转镜头。右击待放家具可取消该订单，右击空地退出。点击搜索栏或按 Ctrl+F 输入搜索词，按 Esc 保留筛选结果并返回地图。

启用 ACE 后，可在「设置 → ACE」调整自动制作、任务专仓、采集和种植等选项。本版修复了选择觅食工具后将鼠标移入地图时的闪退。

### 试玩版 0.1.13 · 城镇图鉴与储物箱链接

按 Esc 从游戏菜单打开城镇图鉴，或使用默认快捷键 J。点击条目中的链接可查看相关材料和配方，再返回上一页。普通储物箱可以批量链接、同步筛选条件并汇总库存。快捷键可在设置中调整。

### 简体中文、英文和模组翻译

安装向导支持简体中文和英文。已有玩家可以在「设置 → 系统 → 界面语言」切换语言，独立服务端可使用 `sh_server.exe --language en` 显示英文日志。

模组可以自带词典，覆盖清单、物品、任务和原生 DLL 面板。制作语言包请参阅[翻译说明](locales/README.md)和[模组多语言指南](ModSDK/Localization.md)。

联机时请让房主、客机和独立服务端使用同一批安装包、模组文件和加载顺序。整合包的安装和启用步骤见[玩家安装指南](docs/Install-zh-CN.md)。

### 大型城镇性能优化

居民派工、搬运和寻路会共享计算结果，施工和水流会复用未变化区域的记录。夜间灯光按屏幕区域计算。

特别感谢 Alviun 在《石炉》模组 [All Of the Compute（AOC）](https://steamcommunity.com/sharedfiles/filedetails/?id=3783969029) 中公开的[优化方案](https://github.com/Alviun/all-of-the-compute)，尤其是减少重复寻路、仓储筛选和水体计算的思路。试玩版已内置这些优化，无需另装 AOC。

### 更新已安装的试玩版

关闭客户端和独立服务端，直接运行新的安装包。向导会显示当前 Windows 用户已安装的版本、安装包版本和覆盖位置。核对路径后选择「覆盖更新」即可，无需先卸载。版本号相同时可选择「同版本修复」，安装包版本较低时会另行提示确认降级。

更新会替换程序、核心玩法和 Mod SDK，保留存档、个人设置、玩家模组和信任配置。更新前请备份重要存档。主菜单「关于 → 版本声明」列出当前存档格式、联机协议、模组接口等级和核心模组版本，便于排查兼容性问题。

## 从源码开始

准备 Git、PowerShell 7 和支持 Rust 2024 的 Windows x64 稳定版 Rust 工具链。使用 MSVC 工具链时请安装 Visual Studio Build Tools 的「使用 C++ 的桌面开发」工作负载和 Windows SDK。将两个仓库克隆到同一父目录下，保留 `IronVoxel` 的大小写。编译时无需原版游戏资源。

```powershell
git clone https://github.com/chezhou9413/StonehearthRustRe.git
git clone https://github.com/chezhou9413/IronVoxel.git
Set-Location StonehearthRustRe
pwsh -File .\scripts\build.ps1
```

[构建脚本](scripts/build.ps1)按各自的锁文件依次编译 IronVoxel 和编辑器、游戏主工作区、ModSDK，把客户端、服务端、核心玩法 DLL、枪手示例 DLL 和源码补丁工具放到各自的运行目录。编译缓存位于 `%LOCALAPPDATA%\StonehearthRustRe\target`。重新构建前请关闭正在使用这些文件的程序。

可将 [StonehearthRustRe.ivproject](StonehearthRustRe.ivproject) 拖到 IronVoxel 编辑器，查看并编辑游戏源码、资源定义和模组，检查工程并导出当前平台的发行包。打包命令与各平台依赖见[工程指南](docs/IronVoxel-Projects.md)。

仅开发原生模组时，可在游戏仓库根目录执行 `cargo build --release --locked --workspace --manifest-path ModSDK/Cargo.toml`，独立构建接口库和枪手示例。工程目录、接口维护和安装包制作见[开发指南](CONTRIBUTING.md)。

### 指定原版安装

从常用 Steam 库自动发现主包时，可直接启动。安装在其他位置时，复制 [配置示例](asset_paths.example.json) 为 `asset_paths.json`，将 `game_assets` 改为包含 `mods/stonehearth.smod` 的游戏安装目录。也可单次传入 `--game-assets`。详见[只读资源挂载](docs/外部资源挂载.md)。

```powershell
.\StonehearthRustRe.exe
```

### 联机

```powershell
.\sh_server.exe --port 27550 --difficulty normal
```

客户端建房可选 2 至 16 人，包含房主。独立服默认不限制同时在线人数，也可以用 `--max-players 0` 明确选择不限，或用 `--max-players 16` 限制为 16 位真人。系统城镇不占在线名额。每个独立服世界有 255 个玩家城镇编号，离线城镇保留编号，使用原名重连即可回到自己的城镇。实际承载人数取决于地图空间、机器性能和网络带宽。

房主新建房间时可以选择和平、普通或困难，全员共用同一难度。独立服务端的 `--difficulty` 依次对应 `peaceful`、`normal`、`hard`，默认普通。已有城镇开放联机时沿用该世界的难度。客机在线时房主打开菜单会继续游戏，需要暂停时请使用速度栏。

在客户端的「多人联机」中分别填写域名或 IP 和端口，也可直接粘贴 `play.example.com:27550` 或 `127.0.0.1:27550`。内网穿透使用 TCP，加入方填写穿透服务提供的公网域名和公网端口。各端应使用同一提交构建的程序、相同的原版资源、模组 DLL 和加载顺序。更新后无法加载旧存档时请保留备份并新建地图。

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

1. Install Git, PowerShell 7 and a stable Windows x64 Rust toolchain with a compatible linker. Clone `chezhou9413/StonehearthRustRe` and the private `chezhou9413/IronVoxel` into sibling directories. Run `pwsh -File .\scripts\build.ps1` from the game repository. The standalone ModSDK builds without IronVoxel.
2. If Steam discovery misses your installation, copy `asset_paths.example.json` to `asset_paths.json` and set `game_assets` to the folder containing `mods/stonehearth.smod`.
3. Run `.\StonehearthRustRe.exe` for the client or `.\sh_server.exe` for a dedicated server. Use matching builds, assets and enabled mods on all peers. Only load native mods you trust.

## 参与和许可

请阅读[贡献指南](CONTRIBUTING.md)和[行为准则](CODE_OF_CONDUCT.md)。项目原创代码、文档、原创定义和自制示例资源采用 MIT 许可。[核心定义包](assets/core/definitions)中的 Stonehearth 原版 JSON 不在本项目 MIT 许可范围内。可阅读[中文参考译文](LICENSE.zh-CN.txt)和[英文许可原文](LICENSE)。分发项目副本或实质性部分时请保留原版权及许可声明。

Stonehearth 的名称、原版代码和游戏资源归相应权利人所有。项目的 MIT 许可不授予分发原版资源的权利。第三方依赖和外部模组沿用各自的许可。主菜单「关于」中可分别查看 Rust 版的权限说明、开源声明和原版第三方声明。
