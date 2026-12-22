# IronVoxel 1.0.0-rc.1

IronVoxel 是一个 Rust 体素游戏引擎。整个目录构成独立 Cargo 工作区，带有锁文件、着色器、MIT 许可和跨平台工程编辑器、命令行工具和无窗口服务端。引擎不依赖游戏代码、原版资源目录或游戏定义包。

## 打开游戏工程

将 `.ivproject` 拖到编辑器可执行文件，或执行 `ironvoxel-editor 路径/游戏.ivproject`。打开工程默认进入「3D 场景」。已声明 `scene` 的工程使用该场景，首次打开时创建缺失的场景文件。没有声明 `scene` 时，编辑器在工程的 `.ironvoxel` 目录中建立独立工作场景，不纳入游戏导出。

「模型库」显示工程目录中的 `.qb` 模型，拖动旋转、滚轮缩放。切换到「工程文件」可在左栏按相对路径筛选源码、资源和模组。普通 UTF-8 文件可编辑保存，归档内的定义和工程描述只读。构建之前确认工程可信，Cargo 构建会执行工程的构建脚本。

```text
iv new LanternTrail ironvoxel
iv check LanternTrail/LanternTrail.ivproject
iv build LanternTrail/LanternTrail.ivproject
iv export LanternTrail/LanternTrail.ivproject native dist
iv measure
```

第二个参数 `ironvoxel` 指本引擎源码目录。新工程自带源码、锁文件、示例事件脚本和游戏入口。客户端、服务端、工具、原生库和运行资源由清单声明。可选的 `scene` 随同名分区目录导出。`native` 选择本机目标，跨系统构建需要对应的链接器和 SDK。

- Windows x64 支持 MSVC 和 gnullvm，使用 ZIP 分发客户端和依赖库。
- Linux 支持 x64 和 ARM64。Debian 构建机需要系统编译工具、pkg-config 和 libasound2-dev。用户环境需要图形驱动、ALSA 和中文字体。
- macOS 支持 Apple Silicon 和 Intel。安装 Xcode 命令行工具及对应的 Rust 目标。导出 ZIP 含 .app、同级资源和可选的服务端，请保持目录结构。公开分发前由发行者签名和公证。

## 打开世界编辑器

Windows 使用 `ironvoxel-editor.exe`，Linux 和 macOS 使用 `ironvoxel-editor`。Windows、Linux 使用 Vulkan，macOS 使用 Metal。Linux 的中文面板需要安装 Noto CJK 或文泉驿正黑。默认打开工作目录的 `world.ivworld`，首次打开时新建地表和地下两张地图。也可以把 `.ivworld` 拖到程序上，或从命令行指定文件名。

地表是山谷，地下是开顶的通道和岩柱。各地图按 64 格见方的立体区域加载，三个轴都支持负坐标。在「场景」面板点「添加深井地图」，可创建带有螺旋栈道、石桥和中央石柱的深井。井底位于 Y = −2048。每次添加都会分配独立的地图编号和存储目录，已建的地图可以直接从下拉框选择。

| 操作 | 输入 |
| --- | --- |
| 旋转、平移、缩放 | 按住中键拖动、WASD、滚轮 |
| 升降镜头、跳到指定高度 | Page Up / Page Down、场景面板的「焦点高度」 |
| 挖除、沿表面放置一格 | 左键、右键 |
| 选择草地、砂岩、页岩、赤陶、积雪、松木 | 数字键 1 至 6 |
| 撤销一次编辑 | Z |
| 在鼠标处放置勘探员或选择已有勘探员 | E |
| 指定步行目标，指定脚下可停止 | G |
| 按地图编号循环切换，各自保留相机和撤销栈 | Tab |
| 将另一张地图选中的勘探员迁到鼠标处 | T |
| 取消选择、移除当前地图的选中角色 | Esc、Delete |
| 显示区域统计 | F3 |
| 保存全部地图、镜头和实体 | F5 |

将鼠标移到地面按 E，再指向远处按 G。金色方块标出选中角色和终点，青色点标出当前规划的路线。按 Tab 切到另一张图，原图上的队伍仍会前进。将鼠标移到有两格净空的地面按 T，角色保留编号、朝向和里程，原图的移动指令结束。跨图失败时原队伍不变。

前台以每秒 20 步模拟。后台有移动任务时每四步集中执行，逐步处理路径和占位，没有任务时休眠。区域按镜头和行进中的角色加载。闲置角色随区域存盘，选中角色保留到取消选择或切换选择。旧编辑点已经离开视野时，撤销会把镜头移回并等待加载完成。

星号表示还有待保存的体素或角色变化。离开区域会后台写回地形。按 F5 或关闭窗口会保存整个项目。`world.ivworld` 保存种子、地图时钟、镜头、驻留实体和休眠索引，`world.regions` 保存地形编辑与休眠实体。备份或转移时请一起复制。当前场景格式为 3。第二版场景需用 IronVoxel 0.7.0 打开。第一版 `.ivworld` 地图需用 0.3.0 编辑器打开，旧版 `.ivxl` 地图需用 0.1.0 编辑器打开。

## 选择模块

| 包 | 主要接口 |
| --- | --- |
| [ironvoxel](src/lib.rs) | `Entities`、`Dense`、`Schedule`、`WorldManager`、`Stream`、`Journal`、`RegionIndex`、`World`、`ChunkGrid`、`Chunk`、射线、表面合并、空间索引、角色碰撞、分层寻路、固定步长、后台加载、QB 模型、骨骼动画和补丁排序 |
| [ironvoxel-render](render/src/lib.rs) | 窗口循环、Vulkan、DirectX 12 和 Metal 设备、相机、分区地形缓存、GPU 时间戳和实例、阴影、光照、水面反射、粒子和后处理 |
| [ironvoxel-io](io/src/lib.rs) | 只读 ZIP 资源包、虚拟路径、定义合并、实体分区、区域版本、原子存档、压缩校验和网络帧 |
| [ironvoxel-audio](audio/src/lib.rs) | Ogg Vorbis 解码、48 kHz 立体声重采样、循环音、音量渐变、多总线混音、WinMM、ALSA 和 CoreAudio 输出 |
| [ironvoxel-editor](editor/src/main.rs) | 使用公共接口实现的独立地图工具，可参考[场景提交](editor/src/view.rs)和[地图读写](editor/src/map.rs) |

## 独立构建

在本目录执行。只需无窗口模拟时，可以只编译核心库和读写库。

```powershell
cargo build --workspace --release --locked
cargo build --release --locked -p ironvoxel -p ironvoxel-io
```

新游戏可复制整个源码目录到项目旁边，按需选择下列依赖。宿主自己的 Cargo.lock 锁定最终依赖版本。

```toml
[dependencies]
ironvoxel = { path = "../ironvoxel", version = "=1.0.0-rc.1" }
ironvoxel-render = { path = "../ironvoxel/render", version = "=1.0.0-rc.1" }
ironvoxel-io = { path = "../ironvoxel/io", version = "=1.0.0-rc.1" }
ironvoxel-audio = { path = "../ironvoxel/audio", version = "=1.0.0-rc.1" }
glam = "0.29"
```

## 建立地图并生成表面

```rust
use glam::IVec3;
use ironvoxel::{Chunk, ChunkGrid, World};
use ironvoxel_render::terrain::solid_mesh;

let grid = ChunkGrid { x: 4, y: 2, z: 4 };
let mut world = World::generate(grid, |[_, y, _]| Chunk::Uniform(u8::from(y == 0)));
world.replace_cell(IVec3::new(12, 16, 8), 1);
let mesh = solid_mesh(&world, grid.index(0, 1, 0), 0, |_| [0.2, 0.6, 0.15]);
```

`World<Chunk<T>>` 适用于一种材质值表示一格的地图。需要同时保存水位、地质等数据时，传入自己的区块类型作为 `World<T>` 的参数。使用 `ChunkSamples` 和 `greedy_mesh` 提供自己的可见面、合并和顶点生成规则。

## 坐标与更新

- `Chunk<T>` 存储 16 × 16 × 16 格数据。均匀区块仅存一个值，第一次写入不同值时展开。批量修改后调用 `compact()` 收拢均匀区块。`pack_rows()` 还可压缩同材质连续行，支持逐格和整行读取，写入不同值时展开。
- `ChunkGrid` 描述有限地图的区块数。`locate` 以世界格坐标返回区块编号和局部坐标，越界返回 `None`。坐标参数按 X、Y、Z 传入，内存沿 X 连续，再按 Z 排行、Y 分层。
- `ChunkSamples` 的局部采样范围为每轴 `-1..=16`。编辑体素后，`mesh_chunks` 给出会采到该格的所有区块，包括跨边角的遮蔽采样。
- `trace_cells` 用世界单位限制射线长度，按穿越顺序调用命中判断，返回第一个命中格、进入面的法线和距离。
- `World::generate` 并行生成区块，编号与任务完成次序无关。`WorldId` 仅标识本次运行中的地图，切图时用于使缓存失效。
- `replace_cell` 自动登记受影响的区块。自定义区块直接修改数据后调用 `invalidate`。渲染器先调用 `Terrain::invalidate` 接收变化，所有消费者读取完毕后调用 `World::finish_sync`。
- `Terrain::sync` 按 4 × 4 × 4 区块划分区域。用 `Views::focus` 和 `preload_radius` 指定镜头焦点与水平预取半径。首次加载按 `has_surface` 排除无表面的区块，已驻留区块的变更仍会交给网格生成器。主视图、阴影和镜像独立裁剪，离开镜头的实体仍可模拟。

## 0.4 实体与系统

[实体组件](src/ecs.rs) 使用跨图共享的 `Ids` 分配持久编号。用 `component_set!` 声明组件布局，项目需要开启 `serde` 的 `derive` 功能。每种组件类型对应唯一的稀疏列。下例中的 `query` 只遍历同时具有体力和背包的角色。

```rust
use glam::IVec3;
use ironvoxel::ecs::{Entities, Ids};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Energy(u16);
#[derive(Clone, Debug, Serialize, Deserialize)]
struct Pack(Vec<String>);
ironvoxel::component_set! { struct Parts { energy: Energy, pack: Pack } }

let mut ids = Ids::default();
let mut town = Entities::<Parts>::default();
let id = town.spawn(&mut ids, IVec3::new(-4, 12, 3));
town.attach(id, Energy(80)).unwrap();
town.attach(id, Pack(vec!["torch".into()])).unwrap();
for (id, energy, pack) in town.query::<Energy, Pack>() {
    println!("{id} {} {}", energy.0, pack.0.len());
}
```

通过 `get_mut` 就地编辑，`detach` 摘下单项组件，`despawn` 清除整个实体。单独使用 `Column` 时可以用 `changes` 和 `apply` 同步增删差量。反序列化后用 `validate` 检查重复编号和无主组件。保存时要一并保存全局 `Ids`，防止再次分配休眠实体的编号。

[Schedule](src/ecs/schedule.rs) 依次执行准备、模拟和收尾系统，同一阶段按注册顺序执行。系统接收当前地图的可写引用和 `Step`，地图之间的迁移在两次调度之间完成。参考编辑器的[移动系统](editor/src/map/actors.rs)。

## 0.5 多地图与迁移

- [WorldManager](src/maps.rs) 用 `MapId` 管理地图，零号留给主地图。`mount` 拒绝重复编号，`unmount` 交回原有数据。每张地图的时钟支持全速、按步数合并和休眠，低频结算会保留未消费的时间。
- `WorldManager::pair_mut` 同时借用源图和目标图。调用 `Entities::transfer` 时提供一组编号与目标格，并用回调核对落点。全组通过后才转移位置和全部组件。主存档可用 `try_map` 分离需要持久化的数据和运行时资源。
- 成组存放的实体可以用 `ecs::Dense::transfer`，目标表按源行号倒序接收成员。实体实现 `Entity` 并提供持久编号。整组通过来源、目标和重复编号检查后才移动。宿主负责清理原地图的路径和预约，并确定目标落点。

## 0.6 开放地图与分区加载

- [Stream](src/stream.rs) 以 64 × 64 × 64 格为一个区域。实现 `RegionSource`，让生成器根据种子和绝对格坐标计算各个区块。`request` 接收按优先级排列的区域集合，既可以包含镜头附近的区域，也可以包含远处需要模拟的区域。
- 使用 `Interest::merge` 合并多个观察者的区域，同级需求按最近距离排序。`request_bounded` 限制区域数量，编辑器每张图最多请求 160 个区域。每张图最多同时执行四个加载和两个写回任务。主线程每帧通过 `poll` 指定接收数量。`loaded().cell` 返回 `None` 表示尚未加载，不能当作已知可行走地面。编辑边界时会同步标记相邻的面、棱和角。
- [PagedTerrain](render/src/terrain/paged.rs) 以区域局部坐标上传网格，平移量相对整数锚点计算。镜头投影和拾取使用相同锚点。渲染之后只释放超出需求范围的网格。
- [RegionStore](io/src/regions.rs) 按地图编号、种子、坐标和版本校验区域。独立编辑可用 `write_edits`，整图存档用 `snapshot` 保存发生变化的区域，再原子提交包含版本列表的主存档。只有主存档成功提交后才能清理旧版本。
- [EntityRegions](io/src/entity_regions.rs) 将闲置实体的全部组件写入不可变分区。索引只保留编号和版本。加载时校验归属，写入失败会归还该组实体，主存档提交成功后调用 `collect` 清理旧版本。地形后台保存和实体分区读写分开执行，实体分区在地图同步时读写。
- [Hierarchy](src/navigation/hierarchy.rs) 在带符号的粗网格上找路标，地表采样和代价交给宿主。编辑器在行进方向的已加载窗口内分段使用 A* 细搜，不将未知地块视为空气。局部路线不通时角色会停下，需要重新指定目标。

## 冒险队与经营模拟

- [Decisions](src/ai/decisions.rs) 以持久实体编号安排思考时间。用 `schedule` 改期，`wake` 提前唤醒，`cancel` 取消。每次 `plan` 最多处理与缓存槽一样多的实体，按到期时间和编号提交结果。规划阶段只读世界，写入、争抢同一件商品或招募同一个人时由宿主依次复核。决定完成后由宿主安排下次思考。
- [Memories](src/ai/social.rs) 在查询时按经过的世界步数计算心情和单向信任，容量耗尽时先清理过期记录。把资格、偏好和关系折算成每个岗位的候选分数交给 `form_team`，返回的名单与岗位一一对应。它优先凑齐不重复的成员，不能保证全队总分最高。跨队预约在接收名单时处理。
- [Market](src/economy.rs) 按实体编号保管资金和库存。商家调用 `list` 锁定待售物品，顾客用 `cheapest` 比价，`buy` 重新检查挂单和双方余额，`cancel` 退回未售库存。生产定义加载时调用 `Recipe::new` 合并重复项，`produce` 先核对整批材料和产物容量。世界存档保存市场、决策表、记忆以及宿主定义的商品编号映射。
- [Schedule::run_fixed](src/ecs/schedule.rs) 每次传入相同的固定步长，独立地图并行执行。低频地图到期时逐步补算。可合并时间的系统仍可用 `run`。跨图交接前对两张地图分别调用 `flush`，再用 `pair_mut` 和 `transfer` 迁移。
- [Calendar](src/maps/calendar.rs) 使用整数世界步号。每步运行地图系统后调用 `dispatch_until`，按时刻和登记顺序交付事件。接收事件会先清算目标图的积压。休眠图只处理事件，地形无需驻留，但地图状态需要挂载。只有整段时间内所有地图都无需模拟时，才能直接跳到 `next_tick`。存档时将日程和地图一起保存。
- [远征负载](io/src/measure/expedition.rs) 演示以上接口如何衔接。`iv measure` 的 `expedition-1024x16` 包含 1,024 名候选人、256 支四人队、16 张后台地图和一座城镇，结算材料寄售、批量生产和装备回购。计时包括复制市场与决策表、创建地图及结算，不包含图形、完整生活 AI、寻路或战斗。

## 0.7 宿主接入与区域同步

引擎的五个包在工作区共用一个版本。宿主将所需模块锁定为同一版本，使用 `ironvoxel::VERSION` 在界面和联机握手中报告实际引擎版本。只运行模拟的服务端无需引入渲染、音频和编辑器。

- 对每个实体都具有的字段，可以用 [Dense](src/ecs/dense.rs) 连续存放整行，通过 `by_id`、`by_id_mut` 按持久编号查找。入表后不得直接修改编号。读档通过 `from_rows` 或反序列化重建索引并拒绝重复编号。`remove` 保留相对次序，`swap_remove` 以末行填空，`extract_if` 批量取出符合条件的行。
- 已持有主地图的宿主可以用 [Schedule::run_one](src/ecs/schedule.rs) 按准备、模拟、收尾三个阶段推进单步。每个阶段按系统注册顺序执行。外派地图继续按各自的时钟累计模拟时间。
- [RegionIndex](src/stream/index.rs) 按区域组织候选对象。`candidates` 接受查询中心和半径平方，返回与查询球相交的区域中的对象和原始插入顺序。宿主需检查实际距离、归属和可达性，可用插入顺序处理评分相同的任务。
- [Journal](src/stream/journal.rs) 按 64 × 64 × 64 格分区记录每格的最终状态。克隆快照时共享分区，后续编辑仅复制仍在共享的受影响分区。慢连接可以通过 `merge` 按先后顺序合并待发改动。
- `Journal::batches` 按区域和区内格号排序。接收方调用 `RegionBatch::apply` 并提供坐标范围和载荷检查，整批通过后才写入世界。无窗口服务端可以通过 `World::consume_dirty` 限制每步处理的脏区块数量。

## 模拟、显示与扩展接口

- [行为树](src/ai.rs)的选择节点在第一个运行中或已成功的子节点停下。序列只在全部成功时完成。任务按优先级、距离和插入次序选择，`claim` 和 `release` 按持有者管理预约。
- [分区地形](render/src/terrain/paged.rs)按相机与区域中心的距离分近、中、远三档。中远景分别按 2 格和 4 格边长合并区块内部体素，保留一格外壳，换档时分批替换旧网格。碰撞、寻路和射线始终查询原始体素，精细编辑时请拉近镜头。F3 面板与导出的 `terrain_lod` 记录有网格的各档区域数。深井的雾顶使用相对锚点的高度，雾深和消光系数由 `FrameUniforms` 指定。
- [物理](src/physics/body.rs)支持轴对齐包围盒扫掠和反弹，角色移动使用 `Character`。
- [扩展目录](io/src/sdk.rs)读取场景同名的 `.mods/<namespace>/mod.json`。接口为 1，组件为具名整数。事件支持 set、add、input、require、floor、limit，按目录顺序执行。资源通过 `namespace:key` 读取。示例见[模板脚本](template/world.mods/trail/mod.json)。
- 场景面板编辑名称、调色板和光照。实体面板编辑朝向、颜色、动态点光和扩展组件。资源面板可重载扩展。调试面板支持暂停和单步。事件包含 spawn、arrive、transfer 和 activate。
- 用 `ironvoxel-server world.ivworld 127.0.0.1:41730` 打开已有场景的只读模拟。使用 [Client](io/src/replication.rs) 和 [Snapshot](editor/src/map/host.rs) 订阅地图与区域，单次最多 128 个地址，每次同步提交完整订阅集合，服务端只发变化的区域。默认监听本机，未提供公网认证或加密。观察服务不回写原工程。
- `iv measure` 在发布版测量实体查找、批量更新、分区快照和地形批次应用。输出 31 轮中位数和第 95 百分位。窗口、显卡与具体游戏内容的性能需要单独评估。

## 独立三维视口

[viewport](render/src/viewport.rs) 可以在主场景以外显示独立的体素模型和地图。用 `camera` 构造正交投影，调用 `Viewport::draw` 把一组带中心、边长和颜色的 `Block` 绘制到独立颜色与深度附件。返回的纹理可直接合成到界面。每个同帧绘制的视口使用独立的 `Viewport`，跨帧复用。

调用 `pick` 时使用同一矩阵和视口内的鼠标坐标，按最近命中的方块序号查询宿主自己的实体或地格编号。窗口尺寸和指针坐标使用相同单位。

## 接入运行循环

客户端通过 `ironvoxel_render::run` 驱动窗口事件，创建 `Display` 和 `Scene`。用 `FrameUniforms::camera` 设置相机，再提交光照、实例和 `DrawList`。启动或运行中启用 SMAA 时，创建场景就要提供两张查找表。完全禁用 SMAA 可传 `None`。

模拟通过 `FixedStep::advance` 按预算推进。独立服务端可从 `run_headless` 启动，无需窗口、图形设备和声卡。游戏实现 `Navigation` 与 `Collision`，决定通行代价、哪些格阻挡角色，以及如何判定脚下支撑。

存档由游戏指定四字节标识、版本、元数据和正文类型。网络库负责分帧和压缩，消息结构、同步范围、玩法规则和资源授权由宿主决定。
