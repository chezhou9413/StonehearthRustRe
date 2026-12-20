use super::*;
use crate::{BulletinKind, survival::add_defined_thought};

impl Citizen {
    //缓存键只记录状态下标，解除后重新使用角色自己的着色。
    pub fn condition_appearance(&self, resources: &ResourceCatalog) -> Option<usize> {
        self.buffs.conditions.iter().find_map(|s| resources.sleep_rules().health.special.as_ref()?.conditions[s.id]
            .appearance.is_some().then_some(s.id))
    }

    //无限时的想法跟随病症，其余想法按自己的时长消退。
    fn condition_thought(&mut self, resources: &ResourceCatalog, key: &str) {
        let thoughts = &resources.vanilla.as_ref().unwrap().traits_thoughts;
        if let Some(index) = thoughts.find_thought(key) {
            add_defined_thought(self, thoughts.get_thought(index), f32::MAX);
        }
    }

    //药品、净化和自然痊愈共用退出逻辑。只有自然到期才会附加后续病症。
    pub(super) fn end_condition(&mut self, resources: &ResourceCatalog, k: usize) {
        let state = self.buffs.conditions.remove(k);
        let def = &resources.sleep_rules().health.special.as_ref().unwrap().conditions[state.id];
        if def.erase_thought && let Some(key) = &def.thought { self.thoughts.retain(|t| &t.key != key); }
        if let Some(key) = &def.cured_thought { self.condition_thought(resources, key); }
    }
}

impl GameWorld {
    //重复受伤只刷新层数和计时，首次出现时才提醒、统计并申请药品。
    pub(super) fn condition_started(&mut self, i: usize, def: &Ailment) {
        let c = &mut self.citizens[i];
        if let Some(key) = &def.thought { c.condition_thought(&self.resources, key); }
        let owner = c.owner;
        if let Some(key) = &def.bulletin {
            let title = sh_assets::i18n::resolve_text(key).replace("[name(i18n_data.entity)]", &c.name);
            let body = format!("{} · {}", c.name, def.label);
            self.push_bulletin_for(owner, BulletinKind::Alert, title, body, None, vec![]);
        }
        if let Some(stat) = &def.gained_stat { self.record_stat(i, stat, 1); }
        let Some(item) = def.supply.as_deref().and_then(|uri| self.resources.find(uri)) else { return };
        let Some(r) = self.blueprint_recipe(owner, item, None) else { return };
        let mut stock = self.physical_stock(owner);
        self.add_pending_products(owner, None, &mut stock);
        let needed = self.citizens.iter().filter(|c| c.owner == owner && c.conditions(&self.resources)
            .any(|(d, _, _)| d.supply == def.supply)).count();
        if (stock[item.0 as usize] as usize) < needed {
            let (job, recipe) = (r.job, r.id.clone());
            self.enqueue_building_batches(owner, job, &recipe, 1);
        }
    }

    //净化同时解除现有效果和阻止短时间内重复施加，对应职业照料不再等待。
    pub(crate) fn purify_conditions(&mut self, i: usize, hours: f32) {
        let c = &mut self.citizens[i];
        c.buffs.ward_until = self.tick_count + ticks(hours);
        let Some(rules) = self.resources.sleep_rules().health.special.as_ref() else { return };
        let blocked = &self.resources.tonics().blocked;
        for k in (0..c.buffs.conditions.len()).rev() {
            if blocked.contains(&rules.conditions[c.buffs.conditions[k].id].uri) { c.end_condition(&self.resources, k); }
        }
        c.buffs.medical_rest_until = 0;
        self.refresh_citizen_health(i);
    }
}
