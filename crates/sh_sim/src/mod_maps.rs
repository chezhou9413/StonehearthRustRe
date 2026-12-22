use crate::{ClanDispatch, GameWorld, ModState, ResourceCatalog};
use ironvoxel::MapId;
use serde::{Deserialize, Serialize};
use sh_assets::{i18n as lang, native::Point};

//地图绑定实际的玩家操作入口，保证同一个模组在各个城镇分别保管居民。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub(crate) struct Link {
    pub owner: u8,
    pub action: String,
    pub map: MapId,
}

impl Link {
    //与模组的持久文本共用一个键，玩家被永久移除时一并清理。
    pub fn state_key(&self) -> String {
        format!("{}/{}", self.action, self.owner)
    }
}

//剧情使用低位任务编号。模组使用最高位和队内一名常驻成员的唯一编号。
pub(crate) fn map_id(first: u32) -> MapId {
    MapId(1 << 63 | u64::from(first))
}

impl ModState {
    //切换内容前必须仍有对应的操作入口，否则无法把居民送回城镇。
    pub fn check_maps(&self, resources: &ResourceCatalog) -> Result<(), String> {
        for link in &self.maps {
            if !resources.native.hooks(Point::Action).iter().any(|h|
                h.def.id == link.action && (link.owner == 0 || h.def.remote)) {
                return Err(lang::trf("sim.save.map_handler", &[format_args!("{}", link.action)]));
            }
        }
        Ok(())
    }
}

//在权威地图完成一步后交给模组，编号始终取自当前驻留队伍。
pub struct MapTick {
    pub slot: usize,
    pub owner: u8,
    pub leader: u32,
    pub members: usize,
    pub seconds: f32,
}

impl GameWorld {
    //每张地图累计自身的在线模拟时间，休眠与暂停都不会产生离线收益。
    pub fn advance_mod_maps(&mut self, due: &mut Vec<MapTick>) {
        let second = std::num::NonZeroU32::new(crate::calendar::FIXED_TICK_DT.recip().round() as u32).unwrap();
        for link in &self.mod_state.maps {
            let slots = self.resources.native.map_slots(&link.action);
            if slots.is_empty() || !self.players.iter().any(|p| p.player_id == link.owner && p.online) { continue; }
            let rate = ironvoxel::SimulationRate::Reduced(second);
            self.campaigns.expeditions.advance(link.map, crate::calendar::FIXED_TICK_DT, rate, |crew, seconds| {
                due.extend(slots.iter().map(|&slot| MapTick {
                    slot, owner: link.owner, leader: crew[0].id, members: crew.len(), seconds,
                }));
            });
        }
    }
}

//宿主先核对名单和归属，等整批费用通过再接管地图。
pub struct Travel {
    owner: u8,
    action: String,
    order: Order,
}

enum Order {
    Depart(Vec<u32>, String),
    Return(MapId, Vec<(u32, u32)>, u32),
}

impl GameWorld {
    //每个入口和城镇只持有一支队伍。居留者仍须能维持城镇。
    pub fn plan_departure(&self, owner: u8, action: &str, roster: &str, state: &str) -> Option<Travel> {
        let ids = serde_json::from_str::<Vec<u32>>(roster).ok()?;
        if state.is_empty() || ids.is_empty()
            || !self.players.iter().any(|p| p.player_id == owner && p.is_camp_placed)
            || self.mod_state.maps.iter().any(|l| l.owner == owner && l.action == action)
            || ids.iter().enumerate().any(|(i, id)| ids[..i].contains(id)
                || !self.citizens.iter().any(|c| c.id == *id && self.can_leave_town(owner, c)))
            || !self.citizens.iter().any(|c| c.owner == owner && !ids.contains(&c.id)
                && !self.is_temporary_ally(c) && c.race != crate::CitizenRace::Construct) {
            return None;
        }
        Some(Travel { owner, action: action.into(), order: Order::Depart(ids, state.into()) })
    }

    //只接受完整队伍。生命值在宿主按实际居民的上限约束。
    pub fn plan_return(&self, owner: u8, action: &str, roster: &str, xp: u32) -> Option<Travel> {
        let link = self.mod_state.maps.iter().find(|l| l.owner == owner && l.action == action)?;
        let crew = self.campaigns.expeditions.get(link.map)?;
        let health = serde_json::from_str::<Vec<(u32, u32)>>(roster).ok()?;
        if crew.len() != health.len() || !crew.iter().all(|c| c.owner == owner
            && health.iter().any(|&(id, hp)| c.id == id && hp > 0)) { return None; }
        Some(Travel { owner, action: action.into(), order: Order::Return(link.map, health, xp) })
    }

    //先结算整组迁移，再派发同一回调中的其它奖励。
    pub fn apply_travel(&mut self, travel: Travel) {
        let Travel { owner, action, order } = travel;
        match order {
            Order::Depart(ids, state) => {
                let crew = self.take_travelers(&ids);
                let map = map_id(crew[0].id);
                self.campaigns.expeditions.mount(map, crew).expect("外派居民不得同时留在城内");
                let link = Link { owner, action, map };
                self.mod_state.text.insert(link.state_key(), state);
                self.mod_state.maps.push(link);
            }
            Order::Return(map, health, xp) => {
                let index = self.mod_state.maps.iter().position(|l| l.map == map).expect("已核验地图归属");
                let link = self.mod_state.maps.swap_remove(index);
                self.mod_state.text.remove(&link.state_key());
                let crew = self.campaigns.expeditions.unmount(map).expect("已核验返城队伍");
                for mut c in crew {
                    let (_, hp) = health.iter().find(|(id, _)| *id == c.id).expect("已核验队员生命值");
                    c.hp = (*hp as f32).min(c.max_hp);
                    self.return_amberstone_volunteer(c, ClanDispatch::Mod { quest_id: 0, xp });
                }
            }
        }
        self.refresh_after_dispatch(owner);
    }
}
