use sh_assets::vanilla::items::{Attachments, Pavise, WorkTool};
use crate::{Citizen, CitizenTask, GameWorld, GearSlot, HeldTool};

impl Citizen {
    //取用已经编译的套件，不在模拟或渲染时解析物品别名。
    pub fn attachments<'a>(&self, world: &'a GameWorld, slot: GearSlot) -> Option<&'a Attachments> {
        let item = self.gear.slot(slot)?;
        Some(&world.resources.get(item.resource).meta.equipment.as_ref()?.attachments)
    }

    //挖地基和移栽使用铲子，采石与开矿使用镐。
    pub fn kit_tool<'a>(&self, world: &'a GameWorld, tool: HeldTool) -> Option<&'a WorkTool> {
        let kit = self.attachments(world, GearSlot::Tools)?;
        match tool {
            HeldTool::Axe => kit.axe.as_deref(),
            HeldTool::Hammer => kit.hammer.as_deref(),
            HeldTool::Pickaxe => kit.pick.as_deref(),
            HeldTool::Shovel => kit.shovel.as_deref(),
            _ => None,
        }
    }

    //镐的动作数据给出绝对播放倍率，其余动作使用相对倍率。
    pub(crate) fn tool_speed(&self, world: &GameWorld, tool: HeldTool) -> f32 {
        let Some(item) = self.kit_tool(world, tool) else { return 1.0 };
        if tool == HeldTool::Pickaxe { item.speed / world.resources.construction_rules().mine_speed } else { item.speed }
    }

    //只有停下交战时盾牌才立在地上。收盾或脱离战斗后立即解除增益。
    pub fn pavise<'a>(&self, world: &'a GameWorld) -> Option<&'a Pavise> {
        if !self.gear.deployed || !matches!(self.task, CitizenTask::Fight { target: Some(_), .. })
            || self.is_incapacitated() { return None; }
        self.attachments(world, GearSlot::Pavise)?.pavise.as_deref()
    }
}

impl GameWorld {
    //活蜂巢和休眠蜂巢都使用养蜂装备。
    pub fn harvesting_hive(&self, c: &Citizen) -> bool {
        let CitizenTask::Harvest { node_id, .. } = c.task else { return false };
        if self.wildlife.hives.contains_key(&node_id) { return true; }
        let Some(rule) = self.resources.activities.gathering.as_ref().and_then(|g| g.hive.as_ref()) else { return false };
        let Some(node) = self.harvest_node(node_id) else { return false };
        let map = &self.resources.vanilla.as_ref().unwrap().landmarks.gathering;
        matches!(node.kind, crate::HarvestKind::Flora { species, .. }
            if [&rule.dead, &rule.live].into_iter().any(|uri| map.get(uri) == Some(&species)))
    }

    //部署和收起由所属玩家指挥，战斗结束时收起实物。
    pub(crate) fn deploy_pavise(&mut self, owner: u8, id: u32, deploy: bool) {
        let Some(index) = self.citizens.iter().position(|c| c.id == id && c.owner == owner) else { return };
        let c = &self.citizens[index];
        if deploy && (c.is_incapacitated() || !matches!(c.task, CitizenTask::Fight { target: Some(_), .. })
            || c.attachments(self, GearSlot::Pavise).is_none_or(|a| a.pavise.is_none())) { return; }
        let c = &mut self.citizens[index];
        if deploy { c.path.clear(); }
        c.gear.deployed = deploy;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
