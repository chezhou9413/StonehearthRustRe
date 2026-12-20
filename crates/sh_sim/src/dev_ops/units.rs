use sh_assets::i18n as lang;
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
            return lang::trf("sim.dev_ops.citizens_off_site", &[format_args!("{id}")]);
        };
        let c = &self.citizens[i];
        if JobId::from_index(&self.resources, job.index()) != Some(job) || !self.dev_job_available(c, job) {
            return lang::tr("sim.dev_ops.definition_tool_profession_current_kingdom").into();
        }
        if let Err(reason) = self.job_change_allowed(c, job) { return reason; }
        if let Err(reason) = self.change_job_immediately(i, job) { return reason; }
        self.refresh_player_summaries();
        let c = &self.citizens[i];
        lang::trf("sim.dev_ops.forced_transfer", &[format_args!("{}", c.name),
                    format_args!("{id}"),
                    format_args!("{}", self.job_display_name(c.owner, job))])
    }

    //按定义键保存特性，立即刷新派生效果和伴宠。
    pub(super) fn dev_add_trait(&mut self, id: u32, uri: String) -> String {
        let Some(i) = self.citizens.iter().position(|c| c.id == id) else {
            return lang::trf("sim.dev_ops.citizens_off_site", &[format_args!("{id}")]);
        };
        let Some(data) = self.resources.vanilla.as_ref() else { return lang::tr("sim.dev_ops.feature_directory_loaded").into() };
        let Some(def) = data.traits_thoughts.get_trait(&uri) else { return lang::trf("sim.dev_ops.feature_found", &[format_args!("{uri}")]) };
        let c = &mut self.citizens[i];
        if let Some(reason) = c.trait_conflict(data, def) {
            return lang::trf("sim.dev_ops.cannot_add", &[format_args!("{}", def.display_name), format_args!("{reason}")]);
        }
        let message = lang::trf("sim.dev_ops.already_add_feature", &[format_args!("{}", c.name), format_args!("{id}"), format_args!("{}", def.display_name)]);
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
        let missing = lang::tr("sim.dev_ops.target_out_dead");
        let (id, pos) = match target {
            DevUnit::Citizen(id) => {
                let Some(i) = self.citizens.iter().position(|c| c.id == id) else { return missing.into() };
                let c = &self.citizens[i];
                if self.on_expedition(c) { return lang::tr("sim.dev_ops.expeditioners_cannot_executed_city").into(); }
                if c.golem.is_some() { return lang::tr("sim.dev_ops.stone_assistant_please_use_recycling").into(); }
                crate::survival_tasks::settle_deaths(self, &[i], crate::survival_tasks::DeathCause::Forced);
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
        lang::trf("sim.dev_ops.killed_unit", &[format_args!("{id}")])
    }
}
