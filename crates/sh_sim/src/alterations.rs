use glam::{IVec3, Vec3};
use sh_assets::encounters::alterations::Alter;
use crate::{GameWorld, ResourceId, nav::FailureCooldowns, scheduler::{collect_adjacent_cells_for_node, interrupt_citizen_task}};

mod work;
mod devices;
use sh_assets::encounters::devices::Device;
mod completion;
pub use work::Work;

//采集点与家具共用世界实体编号，只在本次派工或施工期间保留下标。
#[derive(Clone, Copy)]
enum Site { Node(usize), Fixture(usize) }

impl Site {
    //抵达和结束时重新检查脚下位置，避免隔墙操作。
    fn goals(self, w: &GameWorld) -> Vec<IVec3> {
        match self {
            Self::Node(i) => collect_adjacent_cells_for_node(&w.terrain, &w.harvest_nodes[i]),
            Self::Fixture(i) => w.installation_stands(&w.furniture[i]),
        }
    }

    //施工、音效和掉落都以同一目标定位。
    fn position(self, w: &GameWorld) -> Vec3 {
        match self { Self::Node(i) => w.harvest_nodes[i].pos, Self::Fixture(i) => w.furniture[i].pos }
    }

    //禁止与采集、移栽或搬走家具同时施工。
    fn available(self, w: &GameWorld, owner: u8, worker: Option<u32>, action: &Alter<ResourceId>) -> bool {
        match self {
            Self::Node(i) => {
                let n = &w.harvest_nodes[i];
                !n.depleted && !n.uproot && !n.clear_permanently && n.harvest_owner.is_none() && n.reserved_by == worker
                    && n.planted_by.is_none_or(|p| p == owner)
                    && n.kind.landscape(&w.resources, w.biome).is_some_and(|v| v.uri == action.source)
                    && (action.stop.is_none() || w.growing_saplings.iter().any(|s| s.id == n.id && s.owner == Some(owner)))
            }
            Self::Fixture(i) => {
                let f = &w.furniture[i];
                f.owner == owner && f.uri == action.source && f.built && !f.should_restock && f.reserved_by == worker
                    && f.activity.is_none() && !w.dismantling_fixture(f) && !w.fixture_relocating(f.id)
            }
        }
    }

    //只有任务持有人会释放自己的预约。
    fn worker(self, w: &mut GameWorld) -> &mut Option<u32> {
        match self {
            Self::Node(i) => &mut w.harvest_nodes[i].reserved_by,
            Self::Fixture(i) => &mut w.furniture[i].reserved_by,
        }
    }
}

impl GameWorld {
    //火药装置等实物安装成功后只提交一次，取消后不会自动重下指令。
    pub(crate) fn start_automatic_alteration(&mut self, idx: usize) {
        self.install_egg_basket(idx);
        let f = &self.furniture[idx];
        let actions = &self.resources.encounters.alterations;
        if let Some(&n) = actions.fixtures.get(&f.uri).and_then(|v| v.iter().find(|&&n| actions.options[n as usize].auto)) {
            let (owner, id) = (f.owner, f.id);
            self.town_mut(owner).story.gm.alterations.insert(id, n);
        }
    }

    //目标类型来自服务端定义，客户端不能提交原料、产物或奖励。
    fn alteration_site(&self, id: u32, landscape: bool) -> Option<Site> {
        if landscape { self.harvest_index.ids.get(id).map(Site::Node) }
        else { self.furniture.iter().position(|f| f.id == id).map(Site::Fixture) }
    }

    //选中实体时只展示本城当前能下达的指令。
    pub fn alteration_choices(&self, owner: u8, id: u32) -> &[u16] {
        let actions = &self.resources.encounters.alterations;
        if actions.options.is_empty() { return &[]; }
        let (site, options) = if let Some(i) = self.harvest_index.ids.get(id) {
            let n = &self.harvest_nodes[i];
            let Some(land) = n.kind.landscape(&self.resources, self.biome) else { return &[] };
            (Site::Node(i), actions.landscape.get(&land.uri))
        } else {
            let Some(site @ Site::Fixture(i)) = self.alteration_site(id, false) else { return &[] };
            (site, actions.fixtures.get(&self.furniture[i].uri))
        };
        let Some(options) = options else { return &[] };
        if !site.available(self, owner, None, &actions.options[options[0] as usize]) { return &[]; }
        if let Site::Fixture(i) = site {
            let f = &self.furniture[i];
            match &actions.options[options[0] as usize].device {
                Some(Device::Concert { .. }) if self.town_celebrating(owner) => return &[],
                Some(Device::Market { .. }) if f.stall_cooldown_hours > 0.0 || self.device_locked(f) => return &[],
                _ => {}
            }
        }
        options
    }

    //等待指定生长阶段的树木仍可从面板撤销决定。
    pub fn alteration_order(&self, owner: u8, id: u32) -> Option<u16> {
        self.town(owner).story.gm.alterations.get(&id).copied()
    }

    //取消时释放正在前往的居民，已取出的布料交给搬运流程。
    pub(crate) fn request_alteration(&mut self, owner: u8, id: u32, order: Option<u16>) {
        if let Some(index) = order {
            if self.alteration_order(owner, id).is_some() || !self.alteration_choices(owner, id).contains(&index)
                || self.towns.iter().any(|t| t.story.gm.alterations.contains_key(&id)) { return; }
            let res = self.resources.clone();
            if let Some(device) = &res.encounters.alterations.options[index as usize].device {
                match device {
                    Device::Weather { .. } => {}
                    Device::Recycler => {
                        if !self.furniture.iter().any(|f| f.id == id && f.recycling.is_some()) { return; }
                    }
                    _ => return self.operate_device(owner, id, index, device),
                }
            }
            self.cooldowns.forget(FailureCooldowns::pack_id(24, id));
            self.town_mut(owner).story.gm.alterations.insert(id, index);
        } else {
            if self.town_mut(owner).story.gm.alterations.remove(&id).is_none() { return; }
            if let Some(f) = self.furniture.iter_mut().find(|f| f.id == id && f.owner == owner) { f.recycling = None; }
            if let Some(i) = self.citizens.iter().position(|c| c.owner == owner
                && matches!(c.task, crate::CitizenTask::Alter(work) if work.id == id)) {
                interrupt_citizen_task(self, i, false);
            }
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //预定阶段到了就停止演化。树木自然进入下一阶段时取消过期的立即修剪任务。
    pub(crate) fn stop_growth_at(&mut self, owner: u8, id: u32, kind: crate::HarvestKind) -> bool {
        let Some(index) = self.alteration_order(owner, id) else { return false };
        let action = &self.resources.encounters.alterations.options[index as usize];
        let Some(stage) = kind.landscape(&self.resources, self.biome) else { return false };
        let reached = action.stop.as_ref() == Some(&stage.uri);
        if reached || action.stop.as_ref().is_none_or(|s| *s == action.source) {
            self.town_mut(owner).story.gm.alterations.remove(&id);
        }
        reached
    }
}
