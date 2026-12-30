use crate::i18n::{self as lang, ExpectText as _};
use crate::error::{AssetError, Result};
use serde::{Deserialize, Serialize};
pub use sh_mod_api as abi;
use abi::{Call, Handler};

mod load;
pub(crate) use load::stamp;
mod services;
mod work;
pub mod automation;
pub use work::WorkPlan;
pub mod source;
mod order;
pub use order::{PatchOrder, patch_order};

//只有本包清单可以声明可执行文件，数据补丁不能指定其他包的加载路径。
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NativeManifest {
    pub library: String,
    pub defs: String,
    #[serde(default)] pub min_api: u32,
}

//固定入口在载入时转成数组下标，热路径不做字符串查找。
#[derive(Clone, Copy, Debug, Eq, PartialEq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
#[repr(usize)]
pub enum Point {
    Experience, CareerThreshold, Damage, CraftTime, MiningYield, CraftYield, Promotion,
    Definition, WorldInit, DayStart, DayPhase, SlowTick, HarvestComplete, ItemDelivered,
    CropPlanted, CropGrown, CropHarvested, FarmWaterChanged, BuildingPlaced, BuildingCompleted,
    FurnitureBuilt, SeasonChanged, CitizenPromoted, CraftCompleted, CraftBatchCompleted,
    CitizenLevelUp, GearEquipped, TownTierUp, TownAlertToggled, ShopTraded,
    QuestAccepted, QuestCompleted, QuestFailed, WeatherChanged, ClericHealed, Work,
    Story, Timer, Action, ComponentChanged, WorkPlanner, AttackDamage, SkillCast, StatusChanged, CombatHit, CombatPlanner, WorkStep, NeedChanged,
    MapProfile, MapFeatures, PlanterTended, JobAllowed, CitizenAttribute, Ui, MapTick, MapColumns,
    //居民属性、食物和机关品质的数值补丁。
    MaxHp, MoveSpeed, AttackSpeed, AttackRange, ArmorPierce,
    FoodShelfLife, FoodSatiety, FoodBuffDuration, GizmoAmmo, GizmoDamage, GizmoRange,
    CitizenActivity, HostileActivity, MapSpans, FixedStep,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Phase { Prefix, Postfix, #[default] Event }

//工时使用固定模拟步，取料和移动耗时单独计算。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkDef {
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub steps: Vec<WorkStep>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub auto: Option<automation::AutoWork>,
    pub ticks: std::num::NonZeroU32,
    #[serde(default)] pub min_level: u8,
    #[serde(default)] pub animation: WorkAnimation,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub station: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub load_gizmo: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub inputs: Vec<WorkItem>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")] pub outputs: Vec<WorkItem>,
}

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkItem {
    pub item: String,
    pub count: std::num::NonZeroU32,
}

//每个步骤可覆盖时长与动作，结束时由本包处理器选择下一步。
#[derive(Clone, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct WorkStep {
    pub id: String,
    #[serde(default)] pub ticks: Option<std::num::NonZeroU32>,
    #[serde(default)] pub animation: Option<WorkAnimation>,
    #[serde(default)] pub handler: Option<String>,
}

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum WorkAnimation { #[default] Fiddle, Work, Saw }

//关联窗默认跟随选中对象，也可由玩家开关或仅从包内按钮打开。
#[derive(Default, Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum Visibility { #[default] Auto, Manual, Hidden }

//同一 DLL 可通过多份 Def 在不同阶段复用同一处理器。
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub id: String,
    pub target: Point,
    pub method: String,
    #[serde(default)] pub phase: Phase,
    #[serde(default)] pub priority: i32,
    #[serde(default)] pub before: Vec<String>,
    #[serde(default)] pub after: Vec<String>,
    #[serde(default)] pub subject: String,
    #[serde(default)] pub params: [f64; 4],
    #[serde(default)] pub label: String,
    #[serde(default)] pub description: String,
    #[serde(default)] pub panel: String,
    #[serde(default)] pub remote: bool,
    #[serde(default)] pub visibility: Visibility,
    #[serde(default, skip_serializing_if = "Option::is_none")] pub work: Option<WorkDef>,
}

impl Binding {
    //独立窗、场景以及选择手动打开的关联窗共用客户端开关。
    pub fn switchable(&self) -> bool {
        self.target == Point::Ui && (matches!(self.panel.as_str(), "window" | "scene")
            || (self.visibility != Visibility::Auto && matches!(self.panel.as_str(),
                "workshop" | "citizen" | "hostile" | "building" | "furniture" | "object")))
    }

    //隐藏入口的窗口仍允许本包通过 UI_OPEN 唤起。
    pub fn listed(&self) -> bool {
        self.visibility != Visibility::Hidden && self.switchable()
    }
}

//宿主保留库句柄，回调只能通过仍在使用的内容目录调用。
#[derive(Debug)]
pub struct Hook {
    pub namespace: String,
    pub def: Binding,
    handler: Handler,
}

impl Hook {
    //每次仅拷贝固定大小的参数，插件不会得到宿主对象的所有权。
    pub fn invoke(&self, call: &mut Call<'_>) -> i32 {
        let mut frame = *call;
        frame.id = self.def.id.as_str().into();
        frame.params = self.def.params;
        frame.phase = match self.def.phase {
            Phase::Prefix => abi::PREFIX, Phase::Postfix => abi::POSTFIX, Phase::Event => abi::EVENT,
        };
        let _span = crate::profile::hook(&self.def.id);
        let code = services::invoke(self, &mut frame);
        if (code != abi::CONTINUE && !(code == abi::SKIP && self.def.phase == Phase::Prefix))
            || !frame.input.is_finite() || !frame.result.is_finite() {
            log::error!("{}", lang::trf("assets.native.native_rebate_returns_invalid_result", &[format_args!("{}", self.def.id), format_args!("{code}")]));
            return abi::ERROR;
        }
        call.input = frame.input;
        call.result = frame.result;
        code
    }
}

//入口表和动态库由资源快照共同持有，切换数据后等待最后一个旧引用释放。
#[derive(Debug, Default)]
pub struct NativeMods {
    groups: Vec<Vec<Hook>>,
    map_slots: std::collections::HashMap<String, Vec<usize>>,
    libraries: Vec<libloading::Library>,
    work_slots: std::collections::HashMap<String, std::collections::HashMap<String, usize>>,
    pub packages: Vec<(String, String, u64)>,
    pub stamp: u64,
}

impl NativeMods {
    //返回已经排好序的回调，空表不分配内存。
    #[inline]
    pub fn hooks(&self, point: Point) -> &[Hook] {
        self.groups.get(point as usize).map_or(&[], Vec::as_slice)
    }

    //返回当前行动所绑定的后台地图系统，空表表示只响应玩家指令。
    pub fn map_slots(&self, action: &str) -> &[usize] {
        self.map_slots.get(action).map_or(&[], Vec::as_slice)
    }

    //工作只允许本包发起或取消，模拟步中直接按已解析的序号访问。
    pub fn work_slot(&self, ns: &str, key: &str) -> Option<usize> {
        self.work_slots.get(ns)?.get(key).copied()
    }

    //为界面显示实际顺序，避免另做一套排序。
    pub fn bindings(&self) -> impl Iterator<Item = &Hook> {
        self.groups.iter().flatten()
    }

    //还原基础地形依赖建图回调顺序、参数、动态库内容和群系默认选项。
    pub(crate) fn map_stamp(&self, options: &[crate::map_options::MapOption]) -> u64 {
        let generators: Vec<_> = self.bindings().filter(|h| matches!(h.def.target, Point::MapProfile | Point::MapFeatures | Point::MapSpans))
            .map(|h| {
                let package = self.packages.iter().find(|p| p.0 == h.namespace).expect_text("assets.native.echo_must_belong_loaded_package");
                (package.2, &h.def)
            }).collect();
        let data = serde_json::to_vec(&(options, generators)).expect_text("assets.native.construction_chart_definition_verified");
        load::stamp(0xcbf29ce484222325, &data)
    }

    //前置可修改输入或替代计算，第一次替代后跳过剩余前置。后置按确定顺序组成结果链。
    #[inline]
    pub fn numeric(&self, point: Point, mut call: Call<'_>, subject: &str, original: impl FnOnce(f64) -> f64) -> f64 {
        let hooks = self.hooks(point);
        if hooks.is_empty() { return original(call.input); }
        let accepts = |h: &Hook| h.def.subject.is_empty() || h.def.subject == subject;
        let mut i = 0;
        while i < hooks.len() && hooks[i].def.phase == Phase::Prefix {
            let h = &hooks[i];
            if call.flags & abi::SKIPPED == 0 && accepts(h) && h.invoke(&mut call) == abi::SKIP {
                call.flags |= abi::SKIPPED;
            }
            i += 1;
        }
        if call.flags & abi::SKIPPED == 0 { call.result = original(call.input); }
        for h in &hooks[i..] {
            if accepts(h) { h.invoke(&mut call); }
        }
        call.result
    }
}

//将错误定位到具体模组、入口或排序约束。
fn invalid(text: impl Into<String>) -> AssetError { AssetError::Definition(text.into()) }
