use sh_assets::i18n::ExpectText as _;
use crate::{GameWorld, PlacedFurniture, ResourceId, BulletinKind, storage::ItemQuality};
use sh_assets::encounters::devices::Device;
use std::collections::BTreeMap;

impl PlacedFurniture {
    //放置、切换、搬迁和重建导航时只增减本座屏障覆盖的格子。
    pub(crate) fn sync_barrier(&self, terrain: &mut crate::voxel_world::VoxelWorld, res: &crate::ResourceCatalog, present: bool) {
        if self.charge != 0 { return; }
        let Some((_, Device::Barrier { radius, height, .. })) = res.encounters.alterations.device(&self.uri) else { return };
        let r = i32::from(*radius);
        for x in -r..=r {
            for z in -r..=r {
                for y in 0..i32::from(*height) {
                    let cell = self.cell + glam::IVec3::new(x, y, z);
                    let map = &mut terrain.hostile_barriers;
                    if present { *map.entry(cell).or_default() += 1; }
                    else if let Some(n) = map.get_mut(&cell) {
                        *n -= 1;
                        if *n == 0 { map.remove(&cell); }
                    }
                }
            }
        }
    }
}

impl GameWorld {
    //材料送达后保留实际充能进度，最后一次由玩家另行指示施法。
    pub(super) fn operate_weather_device(&mut self, idx: usize, fuel: ResourceId, stages: u8, blocked: &[String]) -> bool {
        let f = &mut self.furniture[idx];
        if f.charge < stages {
            f.charge += 1;
            return f.charge == stages;
        }
        f.charge = 0;
        let (owner, pos, cell) = (f.owner, f.pos, f.cell);
        let current = self.weather_definition(self.weather);
        if blocked.contains(&current.uri) {
            self.drop_gathered_items(owner, cell, vec![(fuel, ItemQuality::Normal); stages as usize]);
            self.push_bulletin_for(owner, BulletinKind::Info, "i18n(sim.alterations.weather_protected)".into(),
                "i18n(sim.alterations.current_weather_unalterable_charge_material)".into(), None, Vec::new());
            self.bulletins[0].focus_pos = Some(pos.to_array());
            return true;
        }
        let roll = self.next_rand_u32();
        let forecast = &self.resources.vanilla.as_ref().unwrap().ecology.biome(self.biome).season_config(self.season).forecast;
        if let Some((kind, variant)) = forecast.alternative((self.weather, self.weather_events.variants[0]), roll) {
            self.set_weather_variant(kind, variant);
        }
        true
    }

    //正在使用的乐器、调候中的台座和营业中的商铺不能被收起。
    pub fn device_locked(&self, f: &PlacedFurniture) -> bool {
        let Some((_, device)) = self.resources.encounters.alterations.device(&f.uri) else { return false };
        match device {
            Device::Weather { .. } => self.alteration_order(f.owner, f.id).is_some(),
            Device::Concert { .. } => self.ceremony_monument(f.id),
            Device::Market { .. } => self.traders.iter().any(|t| t.stall == Some(f.id)),
            _ => false,
        }
    }

    //场景按已同步的阶段选择模型，仓库内仍采用原来的图标形态。
    pub fn device_model<'a>(&'a self, f: &PlacedFurniture) -> Option<&'a str> {
        match self.resources.encounters.alterations.options[f.device_action? as usize].device.as_ref()? {
            Device::Weather { models, .. } if f.charge > 0 => Some(&models[f.charge as usize - 1]),
            Device::Market { closed, .. } if f.stall_cooldown_hours > 0.0 => Some(closed),
            Device::Barrier { inactive, .. } if f.charge != 0 => Some(inactive),
            _ => None,
        }
    }

    //即时命令在房主处确定商人、聚会范围和屏障状态，其余交由居民领料。
    pub(super) fn operate_device(&mut self, owner: u8, id: u32, index: u16, device: &Device) {
        let idx = self.furniture.iter().position(|f| f.id == id).unwrap();
        match device {
            Device::Concert { ceremony, radius, .. } => {
                if self.town_celebrating(owner) { return; }
                self.start_concert(owner, idx, ceremony, index, *radius);
            }
            Device::Market { shops, .. } => {
                let tier = self.city_tier(owner).clamp(1, 3) as usize - 1;
                self.invite_merchant(owner, &shops[tier], id);
            }
            Device::Barrier { .. } => {
                let f = &mut self.furniture[idx];
                f.sync_barrier(&mut self.terrain, &self.resources, false);
                f.charge ^= 1;
                f.sync_barrier(&mut self.terrain, &self.resources, true);
            }
            _ => return,
        }
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //面板只列出可出售、未预约且确有还原配方的公共库存。
    pub fn recycling_stock(&self, owner: u8) -> BTreeMap<ResourceId, u32> {
        let mut stock = BTreeMap::new();
        let table = &self.resources.encounters.alterations.recovery[self.player_kingdom(owner) as usize];
        self.visit_stored_stock(owner, |id, _, n, _| {
            if table.contains_key(&id) { *stock.entry(id).or_default() += n; }
        });
        stock
    }

    //预览和结算使用同一份城镇配方表。
    pub fn recycling_parts(&self, owner: u8, item: ResourceId) -> &[(ResourceId, u16)] {
        &self.resources.encounters.alterations.recovery[self.player_kingdom(owner) as usize][&item]
    }

    //一次只准投入一件成品，按家具编号校验权限，材料清单由本城配方决定。
    pub(crate) fn request_recycling(&mut self, owner: u8, id: u32, item: ResourceId) {
        let Some(idx) = self.furniture.iter().position(|f| f.id == id && f.owner == owner) else { return };
        let Some((index, Device::Recycler)) = self.resources.encounters.alterations.device(&self.furniture[idx].uri) else { return };
        if self.alteration_order(owner, id).is_some() || !self.alteration_choices(owner, id).contains(&index)
            || !self.recycling_stock(owner).contains_key(&item) { return; }
        self.furniture[idx].recycling = Some(item);
        self.request_alteration(owner, id, Some(index));
    }

    //粉碎机侧面排出原材料，旋转和搬迁后仍以当前落点为准。
    pub(super) fn finish_recycling(&mut self, idx: usize) {
        let f = &mut self.furniture[idx];
        let item = f.recycling.take().expect_text("sim.alterations.workers_have_handed_over_items");
        let (owner, cell, yaw) = (f.owner, f.cell, f.yaw);
        let delta = glam::Vec3::new(yaw.cos(), 0.0, -yaw.sin()).round().as_ivec3();
        let parts = self.recycling_parts(owner, item);
        let drops = parts.iter().flat_map(|&(id, n)| std::iter::repeat_n((id, ItemQuality::Normal), n as usize)).collect();
        self.drop_gathered_items(owner, cell + delta, drops);
    }
}
