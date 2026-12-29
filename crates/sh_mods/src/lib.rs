use sh_assets::i18n as lang;
use std::sync::Arc;
use sh_assets::{AssetDatabase, native::{NativeMods, Point, Hook}};
use sh_mod_api::{Call, CONTINUE, LOADED};
use sh_sim::GameWorld;

mod events;
mod activity;
mod steps;
mod host;
mod inspect;
pub use inspect::Inspector;

//世界切换时清除临时通知，持久数据由存档恢复。
pub struct ModToast {
    pub title: String,
    pub body: String,
    remaining_secs: f32,
}

//单机和房主执行同一份处理器。客机只根据服务器同步的世界绘制。
pub struct ModRuntime {
    pub native: Arc<NativeMods>,
    toasts: Vec<ModToast>,
    pub last_dispatch_us: f32,
    pub total_calls: u64,
    listens: bool,
    history: activity::History,
}

impl ModRuntime {
    //入口已经在资源加载时校验并绑定，创建世界时不重新加载动态库。
    pub fn load(assets: &AssetDatabase) -> Self {
        let native = assets.resources.native.clone();
        let listens = native.bindings().any(|h| matches!(h.def.target, Point::DayStart | Point::DayPhase
            | Point::HarvestComplete | Point::ItemDelivered | Point::CropPlanted | Point::CropGrown
            | Point::CropHarvested | Point::FarmWaterChanged | Point::BuildingPlaced | Point::BuildingCompleted
            | Point::FurnitureBuilt | Point::SeasonChanged | Point::CitizenPromoted | Point::CraftCompleted
            | Point::CitizenLevelUp | Point::GearEquipped | Point::TownTierUp | Point::TownAlertToggled | Point::ShopTraded
            | Point::QuestAccepted | Point::QuestCompleted | Point::QuestFailed | Point::WeatherChanged | Point::ClericHealed | Point::Work));
        Self { native, listens, history: Default::default(), toasts: Vec::new(), last_dispatch_us: 0.0, total_calls: 0 }
    }

    //回调失败时放弃本次排队的命令和状态写入。
    fn run(&mut self, world: &mut GameWorld, hook: &Hook, mut call: Call<'_>) -> bool {
        let _timing = sh_assets::profile::function(concat!(module_path!(), "::run"));
        let owner = call.owner as u8;
        let mut host = host::Host::new(world, &hook.namespace, owner, call.actor);
        host.pos = call.pos;
        if hook.def.target == Point::Action { host.action = Some(&hook.def.id); }
        if hook.def.target == Point::Work { host.commands.start_products(call.actor); }
        if hook.def.target == Point::WorkStep {
            let Some(step) = steps::Transition::new(world, owner, call.actor, &hook.namespace) else { return false };
            host.commands.step = Some(step);
        }
        call.context = std::ptr::from_mut(&mut host).cast();
        call.service = Some(host::request);
        call.read = Some(host::read_text);
        call.tick = world.tick_count;
        let start = std::time::Instant::now();
        let ok = hook.invoke(&mut call) == CONTINUE;
        self.total_calls += 1;
        self.last_dispatch_us = start.elapsed().as_secs_f32() * 1_000_000.0;
        ok && host.finish().commit(world, self, owner)
    }

    //事件按筛选字段分发，命令和剧情只调用指定的 Def。
    fn emit(&mut self, world: &mut GameWorld, point: Point, subject: &str, mut call: Call<'_>) {
        if self.native.hooks(point).is_empty() { return; }
        let native = self.native.clone();
        for hook in native.hooks(point) {
            if !hook.def.subject.is_empty() && hook.def.subject != subject { continue; }
            call.tick = world.tick_count;
            self.run(world, hook, call);
        }
    }

    //按完整标识定位剧情或手动操作的处理器。
    fn named(&mut self, world: &mut GameWorld, owner: u8, point: Point, id: &str) {
        let native = self.native.clone();
        if let Some(hook) = native.hooks(point).iter().find(|h| h.def.id == id) {
            let mut call = Call::new(&hook.def.subject, 0.0);
            call.owner = owner.into();
            self.run(world, hook, call);
        } else { log::error!("{}", lang::trf("mods.lib.primary_mod_portal_found", &[format_args!("{point:?}"), format_args!("{id}")])); }
    }

    //开局事件。
    pub fn fire_world_init(&mut self, world: &mut GameWorld) {
        self.emit(world, Point::WorldInit, "", Call::new("", 0.0));
    }

    //读档和热重载用标记区分，避免重复发放物资。
    pub fn fire_world_loaded(&mut self, world: &mut GameWorld) {
        let mut call = Call::new("", 0.0);
        call.flags |= LOADED;
        self.emit(world, Point::WorldInit, "", call);
    }

    //界面只提供查询，不能在绘制时修改模拟。
    pub fn query(world: &GameWorld, owner: u8, key: &str, arg: &str) -> Option<i64> {
        host::Host::new(world, "", owner, 0).query(key, arg)
    }

    //接收联机或本地窗口提交的操作，执行前再次检查授权，避免重载后错用旧入口。
    fn actions(&mut self, world: &mut GameWorld) {
        if world.mod_state.actions.is_empty() { return; }
        let native = self.native.clone();
        for (owner, id, text, value) in std::mem::take(&mut world.mod_state.actions) {
            if let Some(h) = native.hooks(Point::Action).iter().find(|h| h.def.id == id && (owner == 0 || h.def.remote)) {
                let mut call = Call::new(&text, value as f64);
                call.owner = u32::from(owner);
                self.run(world, h, call);
            } else { log::warn!("{}", lang::trf("mods.lib.modular_operation_aborted", &[format_args!("{id}")])); }
        }
    }

    //模组管理器和自定义窗口使用同一入口。
    pub fn trigger_action(&mut self, id: &str, world: &mut GameWorld) {
        self.named(world, 0, Point::Action, id);
    }

    //只读展示当前通知，不逐帧复制文本。
    pub fn toasts_snapshot(&self) -> &[ModToast] { &self.toasts }

    //同一帧内按通知列表中的位置移除，重名提示互不影响。
    pub fn dismiss_toast(&mut self, index: usize) {
        self.toasts.remove(index);
    }

    //游戏暂停期间界面通知仍自然消退。
    pub fn update_toasts(&mut self, dt: f32) {
        self.toasts.retain_mut(|t| { t.remaining_secs -= dt; t.remaining_secs > 0.0 });
    }
}
