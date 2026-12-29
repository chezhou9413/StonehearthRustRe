use std::collections::BTreeMap;

//定时器保留发起城镇、居民和自定义文本，读档后仍按完整定义名派发。
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ModTimer {
    pub id: String,
    pub owner: u8,
    pub actor: u32,
    pub text: String,
}

//只保存命名空间、持久数据和回调标识，不保存 DLL 地址或线程状态。
#[derive(Default, Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct ModState {
    //服务端保管地图与回调的关联，客户端只接收地图内容和外派居民。
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(crate) maps: Vec<crate::mod_maps::Link>,
    //文本与计数器随世界快照同步，定时器和待处理操作只在权威端保存。
    #[serde(skip)]
    pub text: BTreeMap<String, String>,
    #[serde(skip)]
    pub labels: Vec<crate::mod_labels::Label>,
    #[serde(skip)]
    pub components: crate::mod_components::Store,
    #[serde(skip)]
    pub(crate) needs: crate::mod_needs::State,
    //截止步数以居民和工作槽位为键。工作目录顺序由存档加载器校验。
    #[serde(skip)]
    pub work_cooldowns: BTreeMap<u32, BTreeMap<usize, u64>>,
    #[serde(skip)]
    pub battle: crate::mod_combat::State,
    //按产生顺序派发战斗、需求与生产通知，回调产生的事件留到下一步。
    pub notices: Vec<crate::mod_combat::Notice>,
    pub component_events: Vec<crate::mod_components::Change>,
    pub actions: Vec<(u8, String, String, i64)>,
    pub timers: BTreeMap<u64, Vec<ModTimer>>,
    pub stories: Vec<(u8, String)>,
    //已送到工作点的原料由权威端保管，客户端只同步任务中的送达数量。
    pub work_inputs: BTreeMap<u32, Vec<crate::storage::CarriedItem>>,
}

impl crate::GameWorld {
    //整笔账单先核对物资，物资结算成功后再同步金币。
    pub fn settle_mod_cost(&mut self, owner: u8, items: &[(crate::ResourceId, u32)], gold: Option<u32>) -> bool {
        if !items.is_empty() && !self.pay_physical_items(owner, items) { return false; }
        if let Some(value) = gold { self.set_player_gold(owner, value); }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        true
    }

    //经验通过现有倍率、等级上限、成长和升级事件结算。
    pub fn mod_experience(&mut self, owner: u8, id: u32, amount: u32) {
        if let Some(i) = self.owned_citizen_index(owner, id) {
            self.award_experience(i, amount as f32, false);
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //校验时把当前回调内已提交的工单也计入队列长度。
    pub fn can_queue_mod_craft(&self, owner: u8, job: crate::JobId, recipe: &str, count: u32, pending: usize) -> bool {
        (1..=crate::blueprint_restock::MAX_BATCHES).contains(&count)
            && self.workshops[job.index()].count(owner) + pending < self.resources.workshop_rules().max_orders
            && self.workshop_recipe(owner, job, recipe).is_some()
    }

    //只允许传授本王国尚未学会的手动解锁配方。
    pub fn can_learn_mod_recipe(&self, owner: u8, id: &str) -> bool {
        self.learnable_recipe_job(owner, id).is_some_and(|job| self.workshop_recipe(owner, job, id).is_none())
    }

    //世界事件赠礼与剧情物资使用同一收货规则。
    pub fn mod_supplies(&mut self, owner: u8, item: crate::ResourceId, count: usize) {
        let radius = self.resources.vanilla.as_ref().unwrap().embark.gift_radius;
        self.land_supplies(owner, radius, &[(item, count, Default::default())]);
    }
}
