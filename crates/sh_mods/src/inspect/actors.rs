use super::Inspector;
use sh_sim::{WildCritter, LivestockAnimal, calendar::FIXED_TICK_DT};

//枚举结果与对应的管理面板使用相同的动物和访客编号。
#[derive(Clone, Copy)]
pub(super) enum Actor<'a> {
    Wild(&'a WildCritter),
    Livestock(&'a LivestockAnimal),
    Visitor { id: u32, pos: [f32; 3], moving: bool, model: &'a str, name: &'a str, activity: &'a str },
}

impl Actor<'_> {
    //与按实物编号选择使用同一套可见对象。
    fn id(self) -> u32 {
        match self {
            Self::Wild(a) => a.id, Self::Livestock(a) => a.id, Self::Visitor { id, .. } => id,
        }
    }
}

impl<'a> Inspector<'a> {
    //一次面板绘制只按当前类别筛选一次，翻页不逐行重做视野检测。
    fn visible_actors(&self, kind: &str) -> Option<&[Actor<'a>]> {
        let w = self.world;
        let index = match kind { "wildlife" => 0, "pet" => 1, "livestock" => 2, "visitor" => 3, _ => return None };
        Some(self.actors[index].get_or_init(|| match kind {
            "wildlife" | "pet" => w.wild_critters.iter().filter(|c|
                (kind != "pet" || c.pet_of.is_some() || c.pet_combat().is_some()) &&
                w.mod_wildlife_visible(self.owner, c)).map(Actor::Wild).collect(),
            "livestock" => w.livestock.iter().filter(|c|
                w.pasture_zones.iter().any(|z| z.id == c.pasture_id && z.owner == self.owner))
                .map(Actor::Livestock).collect(),
            _ => w.visiting_guests().filter_map(|(id, pose)| {
                let info = w.visitor_info(id)?;
                (info.owner == self.owner).then_some(Actor::Visitor {
                    id, pos: pose.position, moving: pose.moving, model: info.model, name: info.name, activity: info.activity,
                })
            }).collect(),
        }))
    }

    //与按序号读取共用本次查询的目录。
    pub fn actor_count(&self, kind: &str) -> Option<i64> {
        Some(self.visible_actors(kind)?.len() as i64)
    }

    //所属城镇和视野限制同样适用于直接按编号查询。
    pub(super) fn actor(&self, kind: &str, nth: bool, n: i64) -> Option<Actor<'a>> {
        let actors = self.visible_actors(kind)?;
        if nth { return actors.get(usize::try_from(n).ok()?).copied(); }
        let id = u32::try_from(n).ok()?;
        actors.iter().copied().find(|a| a.id() == id)
    }

    //计时器按游戏分钟或真实模拟毫秒标明单位。
    pub(super) fn actor_field(&self, actor: Actor<'a>, key: &str) -> Option<i64> {
        let w = self.world;
        let r = &w.resources;
        let minutes = |v: f32| (v.max(0.0) * 60.0).ceil() as i64;
        let (id, pos, moving) = match actor {
            Actor::Wild(c) => (c.id, c.pos, c.moving),
            Actor::Livestock(c) => (c.id, c.pos, c.moving),
            Actor::Visitor { id, pos, moving, .. } => (id, pos, moving),
        };
        Some(match key {
            "id" => id.into(), "moving" => moving.into(), "x" => pos[0].floor() as i64,
            "y" => pos[1].floor() as i64, "z" => pos[2].floor() as i64,
            _ => match actor {
                Actor::Wild(c) => match key {
                    "growth_minutes" => minutes(c.growth_left), "renewal_minutes" => minutes(c.wool_left),
                    "master" => c.pet_of.unwrap_or(0).into(),
                    "owner" => c.summoned_by.or_else(|| c.pet_combat().map(|p| p.owner)).or_else(|| w.citizens.by_id(c.pet_of?).map(|v| v.owner))?.into(),
                    "aquatic" => (matches!(c.kind, sh_sim::CritterKind::Aquatic { .. })
                        || c.mod_critter(r).is_some_and(|d| d.aquatic)).into(),
                    "can_attack" => c.pet_combat().is_some().into(),
                    "hp" | "max_hp" if c.aquatic_health(r).is_some() => {
                        let (hp, max) = c.aquatic_health(r)?;
                        if key == "hp" { hp.into() } else { max.into() }
                    }
                    _ => {
                        let p = c.pet_combat()?;
                        let cfg = c.companion_rules(r);
                        match key {
                            "hp" => p.hp.ceil() as i64, "max_hp" => p.max_hp.ceil() as i64,
                            "attack_x10" => (p.power * 10.0).round() as i64, "armor_x10" => (p.armor * 10.0).round() as i64,
                            "level" => p.level.into(), "max_level" => cfg.max_level().into(), "xp" => p.exp.into(),
                            "xp_next" => cfg.levels.get(usize::from(p.level - 1)).copied().unwrap_or(0).into(),
                            "enemy" => w.hostiles.by_id(p.last_target).filter(|m| w.mod_enemy_visible(self.owner, m)).map_or(0, |m| m.id).into(),
                            "interval_ms" => ((cfg.cooldown.max(cfg.duration) / p.attack_speed / FIXED_TICK_DT).ceil() * (1000.0 * FIXED_TICK_DT)) as i64,
                            "cooldown_ms" => (p.next_hit.saturating_sub(w.tick_count) as f32 * (1000.0 * FIXED_TICK_DT)) as i64,
                            "reach_x10" => (cfg.reach * 10.0).round() as i64,
                            "radius_x10" => (cfg.radius * 10.0).round() as i64,
                            "targets" => cfg.targets as i64,
                            _ => return None,
                        }
                    }
                },
                Actor::Livestock(c) => match key {
                    "pasture" => c.pasture_id.into(), "owner" => self.owner.into(), "species" => c.kind.index() as i64,
                    "growth_minutes" => minutes(c.growth_left), "renewal_minutes" => minutes(c.renewal_left),
                    "hp" => c.hp.into(), "max_hp" => c.stage(r).animal.as_ref()?.health.into(),
                    "calories" => c.calories.round() as i64, "malnourished" => c.malnourished(r).into(),
                    "improved_care" => c.improved_care.into(), "stray" => c.stray.into(),
                    "slaughter" => c.slaughter_marked.into(), _ => return None,
                },
                Actor::Visitor { .. } if key == "owner" => self.owner.into(),
                _ => return None,
            }
        })
    }

    //模型名与游戏当前生长阶段保持一致。
    pub(super) fn actor_text(&self, actor: Actor<'a>, key: &str) -> Option<&'a str> {
        let w = self.world;
        let r = &w.resources;
        Some(match (actor, key) {
            (Actor::Wild(c), "name") => c.species_name(r),
            (Actor::Wild(c), "model") => c.kind.wild_model(w),
            (Actor::Wild(c), "uri") => &c.mod_critter(r)?.entity,
            (Actor::Livestock(c), "name") => c.kind.label(),
            (Actor::Livestock(c), "model") => c.stage(r).default_model(),
            (Actor::Livestock(c), "status") => c.climate_label()?,
            (Actor::Visitor { name, .. }, "name") => name,
            (Actor::Visitor { model, .. }, "model") => model,
            (Actor::Visitor { activity, .. }, "status") => activity,
            _ => return None,
        })
    }
}
