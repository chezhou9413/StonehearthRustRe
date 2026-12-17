mod blessings;
mod cheer;
mod letters;
mod progression;
mod stock;
mod trials;

pub(crate) use letters::TownLetter;
pub use progression::TownStep;

use crate::combat::MonsterKind;
use crate::ecology::BulletinKind;
use crate::world::GameWorld;

//晋升庆典绑定当时选择的实体，避免同名纪念碑全部获得祝福。
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct TownCeremony {
    at: f32,
    target: u32,
    hearth: bool,
    uri: String,
}

impl GameWorld {
    //只保护晋升时已选中的那一座纪念碑，其他同名摆件仍可收起和搬迁。
    pub fn ceremony_monument(&self, id: u32) -> bool {
        self.campaigns.ceremonies.iter().any(|c| !c.hearth && c.target == id)
    }

    //整栋拆除也会移走图纸中的固定配件，需等本次庆典完成。
    pub fn ceremony_in_building(&self, site: u32) -> bool {
        self.campaigns.ceremonies.iter().any(|c| !c.hearth && self.furniture.iter()
            .any(|f| f.id == c.target && f.building_id == Some(site)))
    }

    //试炼、镜头定位和庆典选用同一件仍在原位的纪念碑。
    pub fn trial_monument(&self, owner: u8, uri: &str) -> Option<&crate::PlacedFurniture> {
        self.furniture.iter().find(|f| f.owner == owner && f.built && f.uri == uri && !f.should_restock
            && !self.fixture_relocating(f.id) && !self.dismantling_fixture(f))
    }

    //把庆典、灯光和粒子锚定在同一件实物上。
    pub(crate) fn schedule_ceremony(&mut self, owner: u8, tier: u8, path: u8, center: glam::Vec3) -> glam::Vec3 {
        let trial = self.town_trial(owner, tier, path);
        let (target, pos) = if tier == 2 {
            let Some(prop) = self.props.iter().find(|p| p.kind == crate::PropKind::Firepit
                && p.owner == owner) else { return center };
            (prop.id, prop.pos)
        } else {
            let Some(monument) = self.trial_monument(owner, &trial.old_facility_uri) else { return center };
            (monument.id, monument.pos)
        };
        let uri = trial.new_facility_uri.clone();
        self.campaigns.ceremonies.push(TownCeremony { at: self.sim_time + 10.25, target, hearth: tier == 2, uri });
        pos
    }

    //使用与原版纪念碑粒子相同的模拟时钟，在第 10.25 秒更换模型或点亮神龛。
    pub(crate) fn step_ceremonies(&mut self) {
        while let Some(i) = self.campaigns.ceremonies.iter().position(|c| self.sim_time >= c.at) {
            let change = self.campaigns.ceremonies.swap_remove(i);
            if change.hearth {
                if let Some(prop) = self.props.iter_mut().find(|p| p.id == change.target) {
                    if let Some(id) = self.resources.find(&change.uri) {
                        prop.scale = self.resources.get(id).scale;
                    }
                    prop.fire = crate::firepit::FireState::from_entity(&self.resources, &change.uri);
                    prop.hearth_uri = Some(change.uri);
                }
            } else if let Some(f) = self.furniture.iter_mut().find(|f| f.id == change.target && f.built) {
                f.uri = change.uri;
                f.init_storage(&self.resources);
            }
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
            self.ledger.mark_dirty();
        }
    }

    //只登记已成交金额，利息、宝物及任务赠金不计为交易。
    pub(crate) fn record_town_trade(&mut self, owner: u8, buy: bool, total: u32) {
        let city = &mut self.town_mut(owner).town_progression;
        let value = if buy { &mut city.trade_spent } else { &mut city.trade_earned };
        *value = value.saturating_add(total);
        if owner == 0 {
            self.town_progression = city.clone();
        }
    }

    //每日按各城炉火触发祝福与利息，荣耀挑战只检查本次召出的波次。
    pub(crate) fn step_town_bonuses(&mut self) {
        let day = self.calendar.total_day();
        let hour = self.calendar.hour;
        for owner in 0..self.towns.len() as u8 {
            let city = &self.town(owner).town_progression;
            let Some(path) = city.tier2_hearth else { continue };
            let due = city.next_bonus_day <= day;
            let wave = city.glory_wave;
            match path {
                0 if due && hour >= crate::calendar::SUNRISE_HOUR => {
                    self.begin_cheer_day(owner);
                    self.town_mut(owner).town_progression.next_bonus_day = day + 1;
                }
                0 => {
                    self.pulse_cheer_day(owner);
                    continue;
                }
                1 if due && hour >= 18.0 => {
                    let balance = self.shop_gold(owner);
                    let interest = (balance / 20).min(300);
                    self.set_player_gold(owner, balance.saturating_add(interest));
                    self.town_mut(owner).town_progression.next_bonus_day = day + 1;
                    if interest > 0 {
                        let id = self.push_bulletin(BulletinKind::Info, "巧匠之炉 · 今日利息".into(),
                            format!("今日已入账 {interest} 金币。"), None, Vec::new());
                        if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) { b.recipient = Some(owner); }
                    }
                }
                2 if wave.is_some_and(|id| !self.hostiles.iter().any(|h| h.wave_id == id)) => {
                    let city = &mut self.town_mut(owner).town_progression;
                    city.glory_wave = None;
                    city.glory_level += 1;
                    let level = city.glory_level;
                    let id = self.push_bulletin(BulletinKind::LevelUp, "荣耀挑战成功".into(),
                        format!("荣耀升至 {level} 级，城镇净值加成提高到 {level}00。"), None, Vec::new());
                    if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) {
                        b.recipient = Some(owner);
                        b.expires_at = Some(self.sim_time + 2.0 * crate::calendar::SIM_SECONDS_PER_HOUR);
                    }
                }
                _ => continue,
            }
            if owner == 0 {
                self.town_progression = self.town(0).town_progression.clone();
            }
            self.refresh_player_summaries();
        }
    }

    //荣耀等级的各个二进制位分别对应一组亡灵，组合成本次挑战阵容。
    pub(crate) fn glory_challenge(&mut self, owner: u8, abandon: bool) {
        use MonsterKind::*;
        let city = &self.town(owner).town_progression;
        if city.tier2_hearth != Some(2) {
            return;
        }
        if abandon {
            let Some(id) = city.glory_wave else { return };
            self.hostiles.retain(|h| h.wave_id != id);
            self.town_mut(owner).town_progression.glory_wave = None;
        } else {
            let level = city.glory_level;
            if city.glory_wave.is_some() || level > 511 {
                return;
            }
            let Some((_, near_hearth)) = self.town_arrival(owner) else {
                let id = self.push_bulletin(BulletinKind::Info, "暂时无法开启挑战".into(),
                    "请先在炉火周边清理出可供挑战者站立的空地。".into(), None, Vec::new());
                if let Some(b) = self.bulletins.iter_mut().find(|b| b.id == id) { b.recipient = Some(owner); }
                return;
            };
            let origin = near_hearth.to_array();
            let mut squad = Vec::new();
            let mut add = |mask: u16, kind: MonsterKind, min: u32, max: u32| {
                if level & mask != 0 {
                    let count = min + self.next_rand_u32() % (max - min + 1);
                    squad.extend(std::iter::repeat_n(kind, count as usize));
                }
            };
            add(1, Zombie, 1, 1);
            add(2, Skeleton, 1, 1);
            add(4, Zombie, 0, 1);
            add(4, Skeleton, 1, 1);
            add(4, WolfSkeleton, 1, 1);
            add(8, Necromancer, 1, 1);
            add(8, Zombie, 1, 2);
            add(16, Necromancer, 1, 1);
            add(16, Zombie, 1, 1);
            add(16, SkeletonGiant, 1, 1);
            add(32, Necromancer, 1, 1);
            add(32, Zombie, 1, 1);
            add(32, SkeletonGiant, 1, 2);
            add(64, WolfSkeleton, 1, 2);
            for (mask, min, max) in [(64, 2, 3), (128, 3, 5), (256, 5, 8)] {
                add(mask, Necromancer, 1, 1);
                for kind in [Zombie, Skeleton, SkeletonGiant] {
                    add(mask, kind, min, max);
                }
            }
            let wave = self.spawn_town_squad(Some(owner), origin, &squad, squad.len());
            self.town_mut(owner).town_progression.glory_wave = Some(wave);
        }
        if owner == 0 {
            self.town_progression = self.town(0).town_progression.clone();
        }
    }
}
