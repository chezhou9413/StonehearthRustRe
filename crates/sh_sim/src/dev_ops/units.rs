use crate::{Citizen, CombatEffect, GameWorld, JobId, SimEvent, TraitId};
use crate::combat::MonsterKind;

//指令只保存单位类别和稳定编号，执行前重新定位实体。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevUnit {
    Citizen(u32),
    Hostile(u32),
    WildCritter(u32),
    Livestock(u32),
    Traveler(u32),
}

impl GameWorld {
    //只列出王国已启用的职业，扩展职业和本体职业共用目录。
    pub fn dev_job_available(&self, c: &Citizen, job: JobId) -> bool {
        job == JobId::Worker || self.job_definition(c.owner, job)
            .is_some_and(|d| d.display_order > 0 && d.talisman_resource.is_some())
    }

    //跳过信物领取和前置等级，保留正常的换装、工坊交接和职业进度。
    pub(super) fn dev_force_job(&mut self, id: u32, job: JobId) -> String {
        let Some(i) = self.citizens.iter().position(|c| c.id == id) else {
            return format!("居民 #{id} 已离场");
        };
        let c = &self.citizens[i];
        if JobId::from_index(&self.resources, job.index()) != Some(job) || !self.dev_job_available(c, job) {
            return "当前王国没有该职业定义或工具".into();
        }
        if let Err(reason) = self.job_change_allowed(c, job) { return reason; }
        if let Err(reason) = self.change_job_immediately(i, job) { return reason; }
        self.refresh_player_summaries();
        let c = &self.citizens[i];
        format!("{} #{id} 已强制转职为{}", c.name, self.job_display_name(c.owner, job))
    }

    //按定义键保存特性，立即刷新派生效果和伴宠。
    pub(super) fn dev_add_trait(&mut self, id: u32, uri: String) -> String {
        let Some(i) = self.citizens.iter().position(|c| c.id == id) else {
            return format!("居民 #{id} 已离场");
        };
        let Some(data) = self.resources.vanilla.as_ref() else { return "特性目录尚未加载".into() };
        let Some(def) = data.traits_thoughts.get_trait(&uri) else { return format!("未找到特性 {uri}") };
        let c = &mut self.citizens[i];
        if let Some(reason) = c.trait_conflict(data, def) {
            return format!("无法添加「{}」：{reason}", def.display_name);
        }
        let message = format!("已为 {} #{id} 添加特性「{}」", c.name, def.display_name);
        let companion = uri == TraitId::AnimalCompanion.uri();
        if let Some(kind) = TraitId::ALL.into_iter().find(|t| t.uri() == uri) {
            c.traits.push(kind);
        } else {
            c.extra_traits.push(uri);
        }
        c.refresh_trait_effects(&self.resources);
        self.refresh_citizen_health(i);
        if companion { self.spawn_companions_for(i..i + 1); }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        message
    }

    //永久死亡与测试重伤分开处理。居民和敌军走各自的死亡结算。
    pub(super) fn dev_kill_unit(&mut self, target: DevUnit) -> String {
        let missing = "目标已经离场或死亡";
        let (id, pos) = match target {
            DevUnit::Citizen(id) => {
                let Some(i) = self.citizens.iter().position(|c| c.id == id) else { return missing.into() };
                let c = &self.citizens[i];
                if self.on_expedition(c) { return "远征队员不能在城内处决".into(); }
                if c.golem.is_some() { return "石构助手请使用回收指令".into(); }
                crate::survival_tasks::handle_citizen_permanent_death(self, i);
                self.spatial.battle_citizens.rebuild(&self.citizens, |c| c.id);
                (id, None)
            }
            DevUnit::Hostile(id) => {
                let Some(m) = self.hostiles.iter_mut().find(|m| m.id == id && m.hp > 0.0) else {
                    return missing.into();
                };
                if m.kind == MonsterKind::TitanGary {
                    let hp = m.hp;
                    self.damage_titan(hp);
                } else {
                    m.hp = 0.0;
                    self.resolve_fallen_hostiles(&Default::default());
                }
                (id, None)
            }
            DevUnit::WildCritter(id) => {
                let Some(i) = self.wild_critters.iter().position(|w| w.id == id) else { return missing.into() };
                if let Some(owner) = self.pet_owner(&self.wild_critters[i]) {
                    self.release_pet(owner.owner, id);
                }
                let w = self.wild_critters.swap_remove(i);
                self.reconcile_animal_work();
                (id, Some(w.pos.into()))
            }
            DevUnit::Livestock(id) => {
                let Some(i) = self.livestock.iter().position(|a| a.id == id) else { return missing.into() };
                let a = self.livestock.swap_remove(i);
                self.reconcile_animal_work();
                (id, Some(a.pos.into()))
            }
            DevUnit::Traveler(id) => {
                let Some(i) = self.travelers.iter().position(|t| t.id == id) else { return missing.into() };
                (id, Some(self.remove_traveler(i).pos))
            }
        };
        if let Some(pos) = pos {
            self.events.push(SimEvent::Combat(CombatEffect::Defeat { pos, actor: Some(id) }));
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        format!("已杀死单位 #{id}")
    }
}
