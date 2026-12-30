//! 石炉原生模组 ABI 1。只跨边界借用字节串和定长数值，不传递 Rust 容器或所有权。
use std::{ffi::c_void, marker::PhantomData};

//消息只携带词条和参数，交给查看公告或绘制控件的客户端选择语言。
pub fn message(key: &str, args: &[std::fmt::Arguments<'_>]) -> String {
    use std::fmt::Write;
    let mut text = format!("i18n({key}");
    let mut value = String::new();
    for arg in args {
        value.clear();
        value.write_fmt(*arg).unwrap();
        //字节长度允许参数包含括号、分隔符和嵌套的本地化消息。
        write!(text, "|{}:{value}", value.len()).unwrap();
    }
    text.push(')');
    text
}

pub const CONTINUE: i32 = 0;
pub const SKIP: i32 = 1;
pub const ERROR: i32 = -1;
pub const PREFIX: u32 = 1;
pub const POSTFIX: u32 = 2;
pub const EVENT: u32 = 3;
pub const SKIPPED: u32 = 1;
pub const STRENGTH: u32 = 2;
pub const LOADED: u32 = 4;

//世界命令的两段文本和一个整数由宿主当场复制。只读查询立即返回。
pub const LOG: u32 = 1;
pub const LOG_INFO: i64 = 0;
pub const LOG_WARN: i64 = 1;
pub const LOG_ERROR: i64 = 2;
pub const LOG_DEBUG: i64 = 3;
pub const NOTIFY: u32 = 2;
pub const GET: u32 = 3;
pub const SET: u32 = 4;
pub const DROP: u32 = 5;
pub const QUERY: u32 = 6;
pub const SEASON: u32 = 7;
pub const CITIZEN: u32 = 8;
pub const CAMP: u32 = 9;
pub const GONG: u32 = 10;
pub const PATCH_DEF: u32 = 11;
pub const AFTER: u32 = 12;
pub const BULLETIN: u32 = 13;
pub const PUT_TEXT: u32 = 14;

//宿主提供的接口等级，对应模组清单中的 native.min_api。
pub const API_LEVEL: u32 = 14;
//发送给执行城镇的短公告，持续时间为模拟秒，填零表示五秒。
pub const SHORT_BULLETIN: u32 = 370;
//动作回调中的受控创建、编辑和世界字幕。
pub const DEV_CREATE: u32 = 371;
pub const DEV_EDIT: u32 = 372;
pub const DEV_RULE: u32 = 373;
pub const SPAWN_UNIT: u32 = 374;
pub const WORLD_TEXT: u32 = 375;
//寻路结果只在本次回调有效，坐标采用站立格。
pub const ROUTE_FIND: u32 = 376;
pub const ROUTE_POINT: u32 = 377;
pub const CELL_INFO: u32 = 378;
pub const SELECT: u32 = 15;
pub const FIELD: u32 = 16;
pub const SELECT_NTH: u32 = 17;
pub const TAKE: u32 = 18;
pub const CHANGE_GOLD: u32 = 19;
pub const AWARD_XP: u32 = 20;
//对选中居民的本包需求提交有符号增量。
pub const NEED_ADD: u32 = 200;
//装备偏好按居民和物品指定，巡逻路线由本城小队编号指定。
pub const GEAR_PRIORITY: u32 = 300;
pub const PATROL_ROUTE: u32 = 301;
pub const START_WORK: u32 = 21;
pub const CANCEL_WORK: u32 = 22;
pub const CAN_WORK: u32 = 23;
pub const CANCEL_TIMER: u32 = 24;
pub const ENQUEUE_CRAFT: u32 = 25;
pub const UNLOCK_RECIPE: u32 = 26;
//在本镇居民身边安排登记过的敌对遭遇。
pub const SPAWN_ENCOUNTER: u32 = 360;
//传授本城尚未掌握的作物，参数为作物目录中的短键。
pub const UNLOCK_CROP: u32 = 361;
pub const TOWN_BULLETIN: u32 = 27;
//工作预览只返回状态，不执行寻路或占用货源。
pub const WORK_STATUS: u32 = 28;
//仅在工作完成回调中追加实物产出。
pub const WORK_PRODUCT: u32 = 29;
//方形区域水量、设备模式和农田生长修正。
pub const WATER_VOLUME: u32 = 220;
pub const WATER_DEVICE: u32 = 221;
//调整水管方向与长度，参数依次为家具编号、方向和管节数。
pub const WATER_PIPE: u32 = 362;
//按家具编号和品种键安排栽培。空键请求清盆，取种与采收由居民完成。
pub const PLANTER_SELECT: u32 = 363;
//切换选中居民的职业装备角色，按当前王国的角色标识校验。
pub const SET_EQUIPMENT_ROLE: u32 = 364;
//在岸边选点布置本包声明的鱼笼。参数为选点数组、鱼笼标识和捕兽师编号。
pub const FISH_TRAP_PLACE: u32 = 365;
//为已选居民累计 a 指定的称号统计，n 是本次完成的数量。
pub const TITLE_CREDIT: u32 = 366;
//邀请本包中允许手动开启的当季活动，a 为节庆标识。
pub const FESTIVAL_INVITE: u32 = 367;
pub const FARM_MODIFIER: u32 = 222;
//切换已安装配件的表现状态，或只读检查待放位置。
pub const FIXTURE_STATE: u32 = 280;
pub const FIXTURE_CAN_PLACE: u32 = 281;
//为本城尚未选择畜种的牧场指定物种。
pub const SET_PASTURE: u32 = 320;
pub const WORK_READY: i64 = 1;
pub const WORK_UNAVAILABLE: i64 = 2;
pub const WORK_ROLE: i64 = 3;
pub const WORK_NO_STATION: i64 = 4;
pub const WORK_BUSY: i64 = 5;
pub const WORK_BLOCKED: i64 = 6;
pub const WORK_MISSING_INPUT: i64 = 7;
pub const WORK_MANUAL: i64 = 8;
pub const WORK_DISABLED: i64 = 9;
pub const WORK_OFF_SHIFT: i64 = 10;
pub const WORK_COOLDOWN: i64 = 11;
pub const WORK_LIMIT: i64 = 12;
pub const WORK_SATISFIED: i64 = 13;
pub const WORK_CONDITION: i64 = 14;
pub const WORK_MISSING_FUEL: i64 = 15;

//组件服务使用当前选中的实体。跨包名称只读。
pub const COMP_HAS: u32 = 30;
pub const COMP_ATTACH: u32 = 31;
pub const COMP_REMOVE: u32 = 32;
pub const COMP_GET: u32 = 33;
pub const COMP_SET: u32 = 34;
pub const COMP_ADD: u32 = 35;
pub const COMP_TEXT: u32 = 36;
pub const ENTITY_CITIZEN: u32 = 1;
pub const ENTITY_BUILDING: u32 = 2;
pub const ENTITY_FURNITURE: u32 = 3;
pub const ENTITY_OBJECT: u32 = 4;
pub const COMP_ATTACHED: u32 = 1;
pub const COMP_UPDATED: u32 = 2;
pub const COMP_REMOVED: u32 = 3;
//自动派工查询只读，参数为工作局部名与本城居民编号。
pub const AUTO_STATUS: u32 = 37;
pub const AUTO_PRIORITY: u32 = 38;
pub const AUTO_WAIT: u32 = 39;
//战斗与分步工作的命令、查询和事件参数。
pub const CAST_SKILL: u32 = 40;
pub const SKILL_STATUS: u32 = 41;
pub const SKILL_WAIT: u32 = 42;
pub const STATUS_APPLY: u32 = 43;
pub const STATUS_REMOVE: u32 = 44;
pub const STATUS_STACKS: u32 = 45;
pub const STATUS_WAIT: u32 = 46;
pub const WORK_GOTO: u32 = 47;
pub const WORK_MOVE: u32 = 48;
pub const WORK_ABORT: u32 = 49;
//每个模组可为选中的本城居民登记一个有期限的集火目标。
pub const COMBAT_FOCUS: u32 = 50;
pub const ENTITY_HOSTILE: u32 = 5;
pub const STATUS_GAINED: u32 = 1;
pub const STATUS_REFRESHED: u32 = 2;
pub const STATUS_CLEARED: u32 = 3;
pub const STATUS_EXPIRED: u32 = 4;
pub const HIT_MELEE: u32 = 1;
pub const HIT_PROJECTILE: u32 = 2;
pub const HIT_SKILL: u32 = 3;
pub const HIT_PERIODIC: u32 = 4;
pub const HIT_OTHER: u32 = 5;
pub const HIT_REFLECT: u32 = 6;
pub const SKILL_READY: i64 = 1;
pub const SKILL_UNAVAILABLE: i64 = 2;
pub const SKILL_ROLE: i64 = 3;
pub const SKILL_COOLDOWN: i64 = 4;
pub const SKILL_TARGET: i64 = 5;
pub const SKILL_RANGE: i64 = 6;
pub const SKILL_BLOCKED: i64 = 7;
pub const SKILL_SILENCED: i64 = 8;
pub const SKILL_RECOVERY: i64 = 9;
//选中本城设备后启停，状态由 FIELD 的 machine_status 查询。
pub const MACHINE_ENABLE: u32 = 240;
pub const MACHINE_PULL: u32 = 241;
//切换设备配方，最后一个参数为从零开始的配方序号。
pub const MACHINE_RECIPE: u32 = 242;
pub const MACHINE_IDLE: i64 = 0;
pub const MACHINE_OFF: i64 = 1;
pub const MACHINE_RUNNING: i64 = 2;
pub const MACHINE_NO_POWER: i64 = 3;
pub const MACHINE_NO_INPUT: i64 = 4;
pub const MACHINE_NO_SPACE: i64 = 5;
pub const MACHINE_SATISFIED: i64 = 6;
pub const MACHINE_BUSY: i64 = 7;
//商人和委托命令只能使用本包定义。
pub const OPEN_MERCHANT: u32 = 260;
pub const START_DELIVERY: u32 = 261;
pub const SUBMIT_DELIVERY: u32 = 262;
pub const ABANDON_DELIVERY: u32 = 263;
pub const MAP_PROFILE: u32 = 340;
pub const MAP_CELLS: u32 = 341;
//地图操作限定在本包 action 内，宿主按入口和玩家核对整支队伍。
pub const MAP_DEPART: u32 = 342;
pub const MAP_RETURN: u32 = 343;
pub const MAP_COLUMNS: u32 = 344;
pub const MAP_SPANS: u32 = 345;

//空腔包含地板之上的格子，不包含顶板。水面为最高水格，零表示无水。
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MapSpan {
    pub x: u16,
    pub z: u16,
    pub floor: i16,
    pub ceiling: i16,
    pub water: i16,
    pub floor_material: u8,
    pub roof_material: u8,
    pub habitat: u8,
    pub reserved: u8,
}

//只在一次建图回调期间有效，列索引为 z * width + x。
#[repr(C)]
pub struct SpanMap {
    pub width: u32,
    pub depth: u32,
    pub origin_x: i32,
    pub origin_z: i32,
    pub surface: *const i32,
    pub water: *const i32,
    pub bottom: *const i32,
    pub context: *mut c_void,
    pub submit: unsafe extern "C" fn(*mut c_void, *const MapSpan, usize) -> i32,
}

impl SpanMap {
    //将区间批量复制到宿主，返回后可释放插件自己的缓冲区。
    pub unsafe fn append(&self, spans: &[MapSpan]) -> bool {
        unsafe { (self.submit)(self.context, spans.as_ptr(), spans.len()) == 1 }
    }

    //同时借用基岩上界、实体表面与水面数组。
    pub unsafe fn columns(&self) -> (&[i32], &[i32], &[i32]) {
        let len = self.width as usize * self.depth as usize;
        unsafe { (std::slice::from_raw_parts(self.bottom, len), std::slice::from_raw_parts(self.surface, len),
            std::slice::from_raw_parts(self.water, len)) }
    }
}

//地图图层以 64 × 64 列成批生成。距离为零的列属于原地图，不会被覆盖。
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MapColumn {
    pub distance: u32,
    pub edge: i32,
    pub height: i32,
    pub surface: u8,
    pub soil: u8,
    pub rock: u8,
    pub depth: u8,
}

//实例中心和完整边长以世界格计。相同非零编号的多个部件共用拾取结果。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct SceneBox {
    pub center: [f32; 3],
    pub size: [f32; 3],
    pub rgb: [u8; 3],
    pub id: u32,
}

//仅在本次绘制内借用方块数组，宿主提交绘制前复制数据。
#[repr(C)]
pub struct SceneView {
    pub focus: [f32; 3],
    pub width: f32,
    pub yaw: f32,
    pub pitch: f32,
    pub aspect: f32,
    pub blocks: *const SceneBox,
    pub count: usize,
}
pub const INVALID: i64 = i64::MIN;

//建图参数仅在 map_profile 回调期间借用，尺寸单位为瓦片。
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MapProfile {
    pub tiles: u8,
    pub lakes: u8,
    pub valleys: u8,
    pub octaves: u8,
    pub plains_percent: f32,
    pub persistence: f32,
    pub bandlimit: f32,
    pub aspect_ratio: f32,
    pub relief: f32,
    pub rock_shift: i32,
    pub land_density: f32,
    pub water_density: f32,
}

//高程和地形带由宿主生成。厚度为零表示虚空，最大值表示延伸到基岩。
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct MapCell {
    pub elevation: i32,
    pub terrain: u8,
    pub water: u8,
    pub thickness: u16,
}

//绘制阶段的界面命令。文本使用 UTF-8，控件状态按窗口与局部键隔离。
pub const UI_LABEL: u32 = 100;
pub const UI_HEADING: u32 = 101;
pub const UI_BUTTON: u32 = 102;
pub const UI_CHECKBOX: u32 = 103;
pub const UI_SLIDER: u32 = 104;
pub const UI_INPUT: u32 = 105;
pub const UI_PROGRESS: u32 = 106;
pub const UI_SEPARATOR: u32 = 107;
pub const UI_IMAGE: u32 = 108;
pub const UI_ACTION: u32 = 109;
pub const UI_SPACE: u32 = 110;
pub const UI_COLOR: u32 = 111;
pub const UI_SECTION: u32 = 112;
pub const UI_OPEN: u32 = 113;
pub const UI_ICON_BUTTON: u32 = 114;
pub const UI_CAN_ACTION: u32 = 115;
pub const UI_TOOLTIP: u32 = 116;
pub const UI_COMBO: u32 = 117;
pub const UI_RESET: u32 = 118;
pub const UI_MAP_PICK: u32 = 119;
pub const UI_SCENE: u32 = 120;
pub const UI_BUTTONS: u32 = 121;
//网格每行依次为资源键、图像、标题、品质与拖放角色，以制表符分隔。
pub const UI_GRID: u32 = 122;
pub const UI_PAGE: u32 = 123;
pub const UI_PLACEMENT: u32 = 124;
pub const UI_GRID_DROP: i64 = 256;
pub const UI_DEBUG: u32 = 128;
pub const UI_REMOTE: u32 = 8;
//面板事件只通知客户端，不向模拟端提交命令。
pub const UI_PANEL_OPENED: u32 = 16;
pub const UI_PANEL_CLOSED: u32 = 32;
pub const UI_WIDGET_CLICKED: u32 = 64;

//长度按 UTF-8 字节数计算，指针只在当前回调内有效。
#[derive(Clone, Copy)]
#[repr(C)]
pub struct Text<'a> {
    ptr: *const u8,
    len: usize,
    borrow: PhantomData<&'a str>,
}

impl<'a> From<&'a str> for Text<'a> {
    fn from(value: &'a str) -> Self {
        Self { ptr: value.as_ptr(), len: value.len(), borrow: PhantomData }
    }
}

impl<'a> Text<'a> {
    //调用方须保证字符串在借用期间保持有效。
    pub unsafe fn read(self) -> Option<&'a str> {
        if self.len == 0 { return Some(""); }
        if self.ptr.is_null() || self.len > isize::MAX as usize { return None; }
        std::str::from_utf8(unsafe { std::slice::from_raw_parts(self.ptr, self.len) }).ok()
    }
}

pub type Service = unsafe extern "C" fn(*mut c_void, u32, Text<'_>, Text<'_>, i64) -> i64;
pub type ReadText = unsafe extern "C" fn(*mut c_void, Text<'_>, *mut u8, usize) -> usize;
pub type Handler = unsafe extern "C" fn(*mut Call<'_>) -> i32;
pub type Bind = unsafe extern "C" fn(u32, Text<'_>) -> Option<Handler>;

//每次调用使用独立栈帧。宿主只采纳允许该阶段写入的字段。
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Call<'a> {
    pub phase: u32,
    pub flags: u32,
    pub owner: u32,
    pub actor: u32,
    pub tick: u64,
    pub pos: [f32; 3],
    pub level: u32,
    pub input: f64,
    pub result: f64,
    pub args: [f64; 4],
    pub params: [f64; 4],
    pub subject: Text<'a>,
    pub id: Text<'a>,
    pub context: *mut c_void,
    pub service: Option<Service>,
    pub read: Option<ReadText>,
}

impl<'a> Call<'a> {
    //构造一次无额外分配的调用。
    pub fn new(subject: &'a str, input: f64) -> Self {
        Self { phase: EVENT, flags: 0, owner: 0, actor: 0, tick: 0, pos: [0.0; 3],
            level: 0, input, result: input, args: [0.0; 4], params: [0.0; 4], subject: subject.into(), id: "".into(),
            context: std::ptr::null_mut(), service: None, read: None }
    }

    //仅在宿主的 map_profile 回调中使用，不得跨回调持有或重复借用。
    pub unsafe fn map_profile(&mut self) -> Option<&mut MapProfile> {
        let ptr = unsafe { self.send(MAP_PROFILE, "", "", 0) };
        if ptr == INVALID { return None; }
        unsafe { (ptr as *mut MapProfile).as_mut() }
    }

    //按行借用整张特征图，长度由宿主提供。回调结束后借用失效。
    pub unsafe fn map_cells(&mut self) -> Option<&mut [MapCell]> {
        let ptr = unsafe { self.send(MAP_CELLS, "", "", 0) };
        if ptr == INVALID { return None; }
        Some(unsafe { std::slice::from_raw_parts_mut(ptr as *mut MapCell, self.args[0] as usize * self.args[1] as usize) })
    }

    //仅在 map_columns 回调内使用，列号按 Z 行、X 列递增。
    pub unsafe fn map_columns(&mut self) -> Option<&mut [MapColumn]> {
        let ptr = unsafe { self.send(MAP_COLUMNS, "", "", 0) };
        if ptr == INVALID { return None; }
        Some(unsafe { std::slice::from_raw_parts_mut(ptr as *mut MapColumn, 64 * 64) })
    }

    //主地图实际高度与可写的空腔区间批次。
    pub unsafe fn map_spans(&self) -> Option<&SpanMap> {
        let ptr = unsafe { self.send(MAP_SPANS, "", "", 0) };
        if ptr == INVALID { return None; }
        Some(unsafe { &*(ptr as *const SpanMap) })
    }

    //正交相机的角度用弧度表示。点击返回拾取编号，悬停返回其负值。
    pub unsafe fn scene(&self, key: &str, focus: [f32; 3], width: f32, yaw: f32, pitch: f32,
        aspect: f32, blocks: &[SceneBox]) -> i64 {
        let view = SceneView { focus, width, yaw, pitch, aspect, blocks: blocks.as_ptr(), count: blocks.len() };
        unsafe { self.send(UI_SCENE, key, "", std::ptr::from_ref(&view) as i64) }
    }

    //读取宿主复制的文本。@ 访问控件，冒号访问选中对象，其余键访问本包状态。
    pub unsafe fn read_string(&self, key: &str) -> Option<String> {
        let read = self.read?;
        let len = unsafe { read(self.context, key.into(), std::ptr::null_mut(), 0) };
        let mut out = vec![0; len];
        if len > 0 && unsafe { read(self.context, key.into(), out.as_mut_ptr(), len) } != len { return None; }
        String::from_utf8(out).ok()
    }

    //按本城居民编号选中，失败后没有选中对象。
    pub unsafe fn select_citizen(&self, id: u32) -> bool {
        unsafe { self.send(SELECT, "citizen", "", id.into()) == 1 }
    }

    //按事件传来的种类和编号重新选择本城实体。
    pub unsafe fn select_entity(&self, kind: u32, id: u32) -> bool {
        let name = match kind {
            ENTITY_CITIZEN => "citizen", ENTITY_BUILDING => "building",
            ENTITY_FURNITURE => "furniture", ENTITY_OBJECT => "object",
            ENTITY_HOSTILE => "hostile", _ => return false,
        };
        unsafe { self.send(SELECT, name, "", id.into()) == 1 }
    }

    //查询当前实体的组件，可用完整名称读取其他包的数据。
    pub unsafe fn has_component(&self, name: &str) -> bool {
        unsafe { self.send(COMP_HAS, name, "", 0) == 1 }
    }

    //读取组件数值，未挂载或字段不存在时返回空值。
    pub unsafe fn component(&self, name: &str, field: &str) -> Option<i64> {
        let value = unsafe { self.send(COMP_GET, name, field, 0) };
        (value != INVALID).then_some(value)
    }

    //按目录身份选中物品、作物、职业或本包工作。
    pub unsafe fn select_def(&self, kind: &str, key: &str) -> bool {
        unsafe { self.send(SELECT, kind, key, 0) == 1 }
    }

    //目录遍历从零开始，配方需要指定职业别名。
    pub unsafe fn select_nth(&self, kind: &str, job: &str, index: usize) -> bool {
        let Ok(n) = i64::try_from(index) else { return false };
        unsafe { self.send(SELECT_NTH, kind, job, n) == 1 }
    }

    //无效字段与合法的零值分开表示。
    pub unsafe fn field(&self, name: &str) -> Option<i64> {
        let value = unsafe { self.send(FIELD, name, "", 0) };
        (value != INVALID).then_some(value)
    }

    //仅在本次宿主回调内写日志，宿主自动附加包名和绑定标识。
    pub unsafe fn log(&self, level: i64, message: &str) -> bool {
        unsafe { self.send(LOG, message, "", level) == 1 }
    }

    //仅在宿主发起的回调中调用，不得保存上下文或从其他线程使用。
    pub unsafe fn send(&self, op: u32, a: &str, b: &str, n: i64) -> i64 {
        let Some(service) = self.service else { return INVALID };
        unsafe { service(self.context, op, a.into(), b.into(), n) }
    }
}

//只公开作者列出的函数，检查版本入口与帧长度。独立插件不得让异常越过 ABI 边界。
#[macro_export]
macro_rules! handlers {
    ($($name:literal => $function:path),+ $(,)?) => {
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn sh_mod_bind_v1(size: u32, name: $crate::Text<'_>) -> Option<$crate::Handler> {
            if size as usize != std::mem::size_of::<$crate::Call>() { return None; }
            match unsafe { name.read() }? {
                $($name => Some($function),)+
                _ => None,
            }
        }
    };
}
