use sh_assets::i18n as lang;
use crate::{Citizen, CitizenRace, CombatEffect, GameWorld, JobId, RosterMember, SimEvent, TraitId};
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

//顺序与居民基础属性和神龛加值一致。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DevAttribute { Mind, Body, Spirit }

impl DevAttribute {
    //面板和操作反馈使用相同的属性名称。
    pub fn label(self) -> &'static str {
        lang::tr(match self {
            Self::Mind => "sim.campaigns_town.mind",
            Self::Body => "sim.campaigns_town.body",
            Self::Spirit => "sim.campaigns_town.spirit",
        })
    }

    //只编辑个人基础值，撤销神龛祝福后仍保留至少一点。
    pub fn base(self, c: &Citizen) -> u8 {
        c.unblessed_attributes()[self as usize]
    }

    //减点看基础值，加点还要给已经生效的神龛祝福留出空间。
    pub fn can_adjust(self, c: &Citizen, step: i8) -> bool {
        match step {
            -1 => self.base(c) > 1,
            1 => [c.mind, c.body, c.spirit][self as usize] < u8::MAX,
            _ => false,
        }
    }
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

    //石构助手由配方决定能力，幼崽的临时三维会在成年时被替换。
    pub fn dev_attribute_blocked(&self, c: &Citizen) -> Option<&'static str> {
        if c.race == CitizenRace::Construct { return Some(lang::tr("sim.dev_ops.construct_attributes")); }
        if self.is_child(c) { return Some(lang::tr("sim.dev_ops.child_attributes")); }
        None
    }

    //按执行时的实际数值逐点调整，体魄同时决定基础移速和生命上限。
    pub(super) fn dev_adjust_attribute(&mut self, id: u32, attribute: DevAttribute, step: i8) -> String {
        let Some(i) = self.citizens.iter().position(|c| c.id == id) else {
            return lang::trf("sim.dev_ops.citizens_off_site", &[format_args!("{id}")]);
        };
        let c = &self.citizens[i];
        if let Some(reason) = self.dev_attribute_blocked(c) { return reason.into(); }
        if !attribute.can_adjust(c, step) { return lang::tr("sim.dev_ops.attribute_limit").into(); }
        let c = &mut self.citizens[i];
        let value = match attribute {
            DevAttribute::Mind => &mut c.mind,
            DevAttribute::Body => &mut c.body,
            DevAttribute::Spirit => &mut c.spirit,
        };
        *value = value.saturating_add_signed(step);
        if attribute == DevAttribute::Body {
            c.move_speed = RosterMember::move_speed_for_body(c.body);
            self.refresh_citizen_health(i);
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        let c = &self.citizens[i];
        lang::trf("sim.dev_ops.attribute_set", &[format_args!("{}", c.name), format_args!("{id}"),
            format_args!("{}", attribute.label()), format_args!("{}", attribute.base(c))])
    }

    //添加时检查当前性格和互斥组，移除时只认目标实际持有的特性。
    pub(super) fn dev_edit_trait(&mut self, id: u32, uri: String, add: bool) -> String {
        let Some(i) = self.citizens.iter().position(|c| c.id == id) else {
            return lang::trf("sim.dev_ops.citizens_off_site", &[format_args!("{id}")]);
        };
        let Some(data) = self.resources.vanilla.as_ref() else { return lang::tr("sim.dev_ops.feature_directory_loaded").into() };
        let c = &mut self.citizens[i];
        let def = data.traits_thoughts.get_trait(&uri);
        let name = def.map_or(uri.as_str(), |d| d.display_name.as_str());
        let had_companion = c.has_companion_trait();
        let message = if add {
            let Some(def) = def else { return lang::trf("sim.dev_ops.feature_found", &[format_args!("{uri}")]) };
            if let Some(reason) = c.trait_conflict(data, def) {
                return lang::trf("sim.dev_ops.cannot_add", &[format_args!("{name}"), format_args!("{reason}")]);
            }
            let message = lang::trf("sim.dev_ops.already_add_feature", &[format_args!("{}", c.name), format_args!("{id}"), format_args!("{name}")]);
            if let Some(kind) = TraitId::ALL.into_iter().find(|t| t.uri() == uri) {
                c.traits.push(kind);
            } else {
                c.extra_traits.push(uri);
            }
            message
        } else {
            if !c.has_trait_uri(&uri) { return lang::trf("sim.dev_ops.trait_not_owned", &[format_args!("{name}")]); }
            c.remove_trait(&uri);
            if uri == "stonehearth:traits:glutton" {
                c.food_energy = c.food_energy.min(c.max_food_energy(self.resources.meal_rules()));
            }
            lang::trf("sim.dev_ops.trait_removed", &[format_args!("{}", c.name), format_args!("{id}"), format_args!("{name}")])
        };
        c.refresh_trait_effects(&self.resources);
        let has_companion = c.has_companion_trait();
        self.refresh_citizen_health(i);
        if had_companion != has_companion {
            let pet = self.wild_critters.iter().position(|w| w.pet_of == Some(id) && w.pet.is_some_and(|p| p.is_companion()));
            match (has_companion, pet) {
                (true, None) => self.spawn_companions_for(i..i + 1),
                (false, Some(wi)) => self.stop_pet_duties(wi),
                _ => {}
            }
        }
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
