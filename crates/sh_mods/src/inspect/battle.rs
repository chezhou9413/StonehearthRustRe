use sh_mod_api::{SKILL_READY, SKILL_STATUS, SKILL_WAIT, STATUS_STACKS, STATUS_WAIT};
use sh_sim::mod_combat::Unit;
use super::{Inspector, Selected};

impl<'a> Inspector<'a> {
    //仅在枚举时收集一次本城可见敌人，选中失败时由外层统一清空。
    pub fn hostiles(&self) -> &[&'a sh_sim::HostileUnit] {
        self.hostiles.get_or_init(|| self.world.hostiles.iter()
            .filter(|m| self.world.mod_enemy_visible(self.owner, m)).collect())
    }

    //局部名默认属于执行包，技能和状态可以通过完整标识跨包查询。
    fn ability_key(&self, name: &str) -> String {
        if name.contains(':') { name.to_owned() } else { format!("{}:{name}", self.ns) }
    }

    //技能槽来自双方共用的已编译目录。
    pub(crate) fn skill_slot(&self, name: &str) -> Option<usize> {
        self.world.resources.abilities.skill_ids.get(&self.ability_key(name)).copied()
    }

    //直接附加、清除仅允许操作本包状态。跨包效果由技能定义显式引用。
    pub(crate) fn status_slot(&self, name: &str, write: bool) -> Option<usize> {
        if write && name.split_once(':').is_some_and(|(ns, _)| ns != self.ns) { return None; }
        self.world.resources.abilities.status_ids.get(&self.ability_key(name)).copied()
    }

    //只有居民和可见敌人可以作为状态目标。
    pub(crate) fn unit(&self) -> Option<Unit> {
        match self.selection? {
            Selected::Citizen(c) => Some(Unit::citizen(c.id)),
            Selected::Hostile(m) => Some(Unit::hostile(m.id)),
            _ => None,
        }
    }

    //技能查询以选中居民为施法者，状态查询读取选中的居民或敌人。
    pub(super) fn battle_field(&self, op: u32, name: &str, n: i64) -> Option<i64> {
        let w = self.world;
        match op {
            SKILL_STATUS => Some(w.plan_mod_skill(self.owner, self.citizen()?.id, self.skill_slot(name)?, n.try_into().ok()?)
                .map_or_else(|code| code, |_| SKILL_READY)),
            SKILL_WAIT => Some(w.mod_state.battle.wait(self.citizen()?.id, self.skill_slot(name)?, w.tick_count) as i64),
            STATUS_STACKS | STATUS_WAIT => {
                let (stacks, left) = w.mod_state.battle.status(self.unit()?, self.status_slot(name, false)?, w.tick_count);
                Some(if op == STATUS_STACKS { stacks.into() } else { left as i64 })
            }
            _ => None,
        }
    }
}
