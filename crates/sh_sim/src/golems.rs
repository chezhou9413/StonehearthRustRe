use sh_assets::i18n::ExpectText as _;
use serde::{Deserialize, Serialize};
use sh_assets::vanilla::items::GolemSpec;

use crate::{Citizen, GameWorld, ResourceId, SimEvent, storage::ItemQuality};

//收起魔像时按部署的那件成品返还品质和制作署名。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeployedGolem {
    pub kind: ResourceId,
    pub quality: ItemQuality,
    pub maker: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub component_id: Option<std::num::NonZeroU32>,
}

impl Citizen {
    //模型、派工和搬运从同一件成品读取编译好的职业定义。
    pub fn golem_spec(&self, world: &GameWorld) -> Option<GolemSpec> {
        let item = self.golem?;
        Some(world.resources.get(item.kind).meta.golem.expect_text("sim.golems.deployed_statue_must_have_corresponding"))
    }
}

impl GameWorld {
    //本城在岗地术师的名额相加，借调和远征期间暂不提供名额。
    pub fn town_max_golems(&self, owner: u8) -> usize {
        self.citizens.iter().filter(|c| c.owner == owner && c.working_for.is_none() && !self.on_expedition(c))
            .map(|c| usize::from(self.job_benefits(c).golems)).sum()
    }

    //先占用名额再派人搬运。取消蓝图或收起实物后名额自然释放。
    pub fn golem_slots(&self, owner: u8) -> (usize, usize) {
        let limited = |id: ResourceId| self.resources.get(id).meta.golem.is_some_and(|spec| spec.limited);
        let active = self.citizens.iter().filter(|c| c.owner == owner && c.golem.is_some_and(|item| limited(item.kind))).count();
        let pending = self.furniture.iter().filter(|f| f.owner == owner && !f.built
            && self.resources.find(&f.uri).is_some_and(limited)).count();
        (active + pending, self.town_max_golems(owner))
    }

    //可反复部署的奖励石虫没有上限标签。
    pub fn golem_limit_reached(&self, owner: u8, kind: ResourceId) -> bool {
        if !self.resources.get(kind).meta.golem.is_some_and(|spec| spec.limited) { return false; }
        let (used, max) = self.golem_slots(owner);
        used >= max
    }

    //收起前停止工作并释放矿格、采集点和搬运货位，工具和背包里的实物都留在现场。
    pub(crate) fn undeploy_golem(&mut self, owner: u8, citizen_id: u32) {
        let Some(i) = self.citizens.iter().position(|c| c.id == citizen_id && c.owner == owner) else { return };
        let Some(item) = self.citizens[i].golem else { return };
        self.stop_work(i);
        crate::survival_tasks::release_citizen_personal_locks(self, citizen_id);
        let cell = self.citizens.remove(i).cell_pos();
        let at = crate::scheduler::place_owned_resource(self, item.kind, cell, None, Some(owner));
        let dropped = &mut self.dropped_items[at];
        dropped.quality = item.quality;
        dropped.maker = item.maker;
        dropped.component_id = item.component_id.or(dropped.component_id);
        self.events.push(SimEvent::GolemUndeployed { pos: dropped.pos });
        self.refresh_player_summaries();
    }
}
