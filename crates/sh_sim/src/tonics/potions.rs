use super::*;
use crate::entity::{CitizenTask, HumanAppearanceSpec};
use sh_assets::vanilla::{construction::CelebrationAction, tonics::{Potion, Tonic}};

impl Citizen {
    //同时喝下不同属性的药水时先累加层数，最后统一限制属性下限。
    pub(crate) fn potion_attribute(&self, resources: &ResourceCatalog, slot: usize, base: u8) -> f32 {
        let mut value = i32::from(base);
        for b in &self.buffs.active {
            if let BuffKind::Potion(item) = b.kind
                && let Potion::Enhance { add, .. } = &resources.tonics().potions[&item] {
                value += i32::from(add[slot]) * b.stacks as i32;
            }
        }
        if value == i32::from(base) { f32::from(base) } else { value.clamp(1, 255) as f32 }
    }

    //加速期间同时限制最大生命值，到期时由常规生命结算恢复。
    pub(crate) fn potion_haste(&self, resources: &ResourceCatalog) -> (f32, f32) {
        let (mut rate, mut cap) = (1.0, f32::INFINITY);
        for b in &self.buffs.active {
            if let BuffKind::Potion(item) = b.kind
                && let Potion::Haste { speed, hp_cap } = resources.tonics().potions[&item] {
                rate *= speed;
                cap = cap.min(f32::from(hp_cap));
            }
        }
        (rate, cap)
    }

    //不打断撤离和倒地状态，构装体不饮用药水。
    pub fn potion_target(&self, owner: u8) -> bool {
        self.owner == owner && self.race != CitizenRace::Construct && !self.is_incapacitated()
            && !matches!(self.task, CitizenTask::DepartTown { .. })
    }
}

impl GameWorld {
    //选定居民前保留一次使用权，读档或网络延迟不会让同一瓶重复生效。
    pub fn appearance_pending(&self, owner: u8) -> bool {
        self.town(owner).story.gm.appearance_pending
    }

    //保留种族和性别，按居民使用的模型组重新抽取外观。
    pub(crate) fn resolve_appearance(&mut self, owner: u8, id: Option<u32>) {
        if !self.appearance_pending(owner) { return; }
        if let Some(id) = id {
            let Some(i) = self.citizens.iter().position(|c| c.id == id && c.potion_target(owner)) else { return };
            let roll = self.next_rand_u32() as usize;
            let c = &mut self.citizens[i];
            let old = c.appearance_id;
            c.appearance_id = match c.race {
                CitizenRace::Human => {
                    let female = HumanAppearanceSpec::decode(old).is_female;
                    HumanAppearanceSpec::decode(HumanAppearanceSpec::CUSTOM_FLAG | (roll & 0xfffe) | usize::from(female)).encode()
                }
                CitizenRace::Custom(_) => old.wrapping_add(2),
                CitizenRace::Goblin => HumanAppearanceSpec::CUSTOM_FLAG | (roll & 255),
                CitizenRace::Orc => (old ^ 1) & 1,
                CitizenRace::Rabbit => (old + 1 + roll % 3) % 4,
                CitizenRace::Construct => unreachable!(),
            };
            self.events.push(SimEvent::TonicUsed { pos: c.pos, kind: TonicKind::Energy as u8 });
        }
        self.town_mut(owner).story.gm.appearance_pending = false;
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //确认营地有合法站位后才消耗传送药水。
    pub(super) fn can_use_potion(&self, owner: u8, rule: &Potion) -> bool {
        if !self.citizens.iter().any(|c| c.potion_target(owner)) { return false; }
        match *rule {
            Potion::Appearance => !self.appearance_pending(owner),
            Potion::Recall { radius, .. } => self.recall_cells(owner, radius).next().is_some(),
            _ => true,
        }
    }

    //按距离从近到远取营地周围的站位，居民较多时共用落点。
    fn recall_cells(&self, owner: u8, radius: u8) -> impl Iterator<Item = glam::IVec3> + '_ {
        let center = self.player_camp(owner).floor().as_ivec3();
        (1..=i32::from(radius)).flat_map(move |r| (-r..=r).flat_map(move |x| (-r..=r)
            .filter(move |z| x.abs().max(z.abs()) == r).map(move |z| (center.x + x, center.z + z))))
            .filter_map(move |(x,z)| {
                let (at, _) = self.encounter_ground(x, z)?;
                let cell = glam::Vec3::from(at).floor().as_ivec3();
                self.teleport_standable(cell).then_some(cell)
            })
    }

    //房主统一扣除药水，所有居民共享本次施放的时长和返回范围。
    pub(super) fn apply_potion(&mut self, owner: u8, tonic: Tonic) {
        let resources = self.resources.clone();
        let rule = &resources.tonics().potions[&tonic.item];
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        if matches!(rule, Potion::Appearance) {
            self.town_mut(owner).story.gm.appearance_pending = true;
            return;
        }
        let mut cells = match *rule {
            Potion::Recall { radius, .. } => self.recall_cells(owner, radius).collect::<Vec<_>>(),
            _ => Vec::new(),
        }.into_iter().cycle();
        let duration = tonic.hours * crate::calendar::SIM_SECONDS_PER_HOUR;
        for i in 0..self.citizens.len() {
            if !self.citizens[i].potion_target(owner) { continue; }
            let mut fx = TonicKind::Energy;
            match rule {
                Potion::Enhance { .. } | Potion::Haste { .. } => {
                    let buffs = &mut self.citizens[i].buffs;
                    let kind = BuffKind::Potion(tonic.item);
                    if let Some(b) = buffs.active.iter_mut().find(|b| b.kind == kind) {
                        b.remaining_secs = duration;
                        if let Potion::Enhance { limit, .. } = rule { b.stacks = (b.stacks + 1).min(u32::from(*limit)); }
                    } else {
                        buffs.apply(kind, duration, 0);
                    }
                    if matches!(rule, Potion::Haste { .. }) { fx = TonicKind::Courage; }
                    self.refresh_citizen_health(i);
                }
                Potion::Joy { thought, calories } => {
                    crate::scheduler::interrupt_citizen_task(self, i, false);
                    let dance = [CelebrationAction::EmoteDanceHandsup, CelebrationAction::EmoteDanceShuffle,
                        CelebrationAction::EmoteDanceThemonkey][self.next_rand_u32() as usize % 3];
                    let c = &mut self.citizens[i];
                    let catalog = &resources.vanilla.as_ref().unwrap().traits_thoughts;
                    let def = catalog.get_thought(catalog.find_thought(thought).unwrap());
                    crate::survival::add_defined_thought(c, def, def.duration_hours.unwrap());
                    c.food_energy = f32::from(*calories);
                    c.task = CitizenTask::Dance { duration: resources.construction_rules().completion.durations[dance as usize] };
                    c.set_anim(crate::build_scheduler::completion::animation(dance), true);
                }
                Potion::Forget => {
                    let baseline = self.happiness_baseline();
                    let c = &mut self.citizens[i];
                    c.thoughts.clear();
                    c.happiness = baseline;
                    c.morale_target = baseline;
                }
                Potion::Recall { sleepiness, .. } => {
                    crate::scheduler::interrupt_citizen_task(self, i, false);
                    self.finish_teleport(i, cells.next().unwrap());
                    self.citizens[i].sleepiness = f32::from(*sleepiness);
                    continue;
                }
                Potion::Appearance => unreachable!(),
            }
            self.events.push(SimEvent::TonicUsed { pos: self.citizens[i].pos, kind: fx as u8 });
        }
    }
}
