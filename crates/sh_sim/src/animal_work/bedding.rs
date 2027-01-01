use glam::{IVec3, Vec3};
use sh_assets::{defs::ResourceCatalog, vanilla::{pasture::PastureSize, weather::WeatherKind}};

use super::{GameWorld, HerdAction, LivestockAnimal, PastureZone};
use crate::{VoxelWorld, pathfinder::pasture_path};

//每轮在栏内为寝具收集可走入的格子，同一张床的不同入口共用一个预约。
struct Bed {
    id: u32,
    size: PastureSize,
    access: Vec<IVec3>,
    mount: Vec3,
    yaw: f32,
    warm: bool,
}

impl LivestockAnimal {
    //在途和睡眠都保留寝具编号及动物实际进出的地面格。
    pub(super) fn bed(&self) -> Option<(u32, IVec3)> {
        match self.activity {
            HerdAction::ToBed { bed, cell } | HerdAction::Sleeping { bed, cell, .. } => Some((bed, cell)),
            _ => None,
        }
    }

    //选中面板只把已经上床的动物视为入睡。
    pub fn sleeping(&self) -> bool {
        matches!(self.activity, HerdAction::Sleeping { .. })
    }

    //仅带睡眠保暖效果的寝具可以挡寒。
    pub(crate) fn has_warm_bed(&self) -> bool {
        matches!(self.activity, HerdAction::Sleeping { warm: true, .. })
    }

    //选中面板区分自行前往寝具和跟随牧羊人。
    pub fn going_to_bed(&self) -> bool {
        matches!(self.activity, HerdAction::ToBed { .. })
    }

    //蛋、饥饿和等待屠宰的动物不占用寝具。
    fn bed_size(&self, resources: &ResourceCatalog) -> Option<PastureSize> {
        if self.stray || self.hp == 0 || self.slaughter_marked { return None; }
        let stats = self.stage(resources).animal.as_ref()?;
        if self.calories <= stats.hungry { return None; }
        stats.size
    }
}

impl GameWorld {
    //按牧场归属、家具朝向和栏内高度筛选入口，壁挂小窝可从下方进入。
    fn pasture_beds(&self, p: &PastureZone) -> Vec<Bed> {
        let mut beds = Vec::new();
        for &i in &self.spatial.pasture_beds {
            let f = &self.furniture[i];
            if f.owner != p.owner || f.should_restock || f.reserved_by.is_some()
                || !p.contains(f.cell.with_y(p.center.y)) || self.dismantling_fixture(f)
                || f.cell.y > p.center.y + 1 && self.terrain.fixture_support_at(f.cell - IVec3::Y) { continue; }
            let Some(spec) = f.shape(&self.resources) else { continue };
            let Some(bed) = &spec.pasture_bed else { continue };
            let rotate = spec.work_cell_transform(f.yaw);
            let access: Vec<_> = bed.access.iter().map(|&d| f.cell + rotate(d))
                .filter(|&c| p.contains(c) && !self.terrain.pasture_barriers.contains(&c)
                    && self.terrain.is_walkable(c.x, c.y, c.z)).collect();
            if access.is_empty() { continue; }
            beds.push(Bed {
                id: f.id, size: bed.size, access, mount: f.mounted_position(&self.resources),
                yaw: f.yaw, warm: spec.sleeping_cover > 0,
            });
        }
        beds
    }

    //吹哨和逐只安置时，跳过已经被同栏动物预约的寝具。
    fn vacant_beds(&mut self, p: &PastureZone) -> Vec<Bed> {
        self.sync_rest_fixtures();
        let mut beds = self.pasture_beds(p);
        if beds.is_empty() { return beds; }
        for a in &self.livestock {
            if a.pasture_id == p.id && let Some((id, _)) = a.bed() {
                beds.retain(|b| b.id != id);
            }
        }
        beds
    }

    //牧人和同行动物已确认能抵达普通落点，寝具也必须在同一连通区域。
    pub(super) fn shepherd_bed_destination(&mut self, p: &PastureZone, start: IVec3, destination: IVec3) -> Option<IVec3> {
        let size = p.definition(&self.resources)?.stages.adult.animal.as_ref()?.size?;
        self.vacant_beds(p).into_iter().filter(|b| b.size == size).flat_map(|b| b.access)
            .filter(|&c| self.topology.are_connected(destination, c))
            .min_by_key(|&c| (c - start).length_squared())
    }

    //牧人完成安置动作后由牲畜走完栏内路段，白天抵达寝具就恢复活动。
    pub(super) fn settle_at_bed(&mut self, p: &PastureZone, id: u32) {
        let Some(i) = self.livestock.iter().position(|a| a.id == id && a.pasture_id == p.id) else { return };
        let mut beds = self.vacant_beds(p);
        self.livestock[i].send_to_bed(p, &self.resources, &self.terrain, &mut beds);
    }
}

impl LivestockAnimal {
    //用一次栏内寻路从同体型的空床里选出真正可达的一张。
    fn send_to_bed(&mut self, p: &PastureZone, resources: &ResourceCatalog, terrain: &VoxelWorld, beds: &mut Vec<Bed>) {
        if beds.is_empty() || self.activity != HerdAction::Roam { return; }
        let Some(size) = self.bed_size(resources) else { return };
        let start = Vec3::from_array(self.pos).floor().as_ivec3();
        let goals: Vec<_> = beds.iter().filter(|b| b.size == size).flat_map(|b| b.access.iter().copied()).collect();
        if goals.is_empty() { return; }
        let Some(path) = pasture_path(terrain, start, &goals, p) else { return };
        let cell = *path.last().unwrap();
        let index = beds.iter().position(|b| b.size == size && b.access.contains(&cell)).unwrap();
        let bed = beds.swap_remove(index).id;
        self.stop_for(HerdAction::ToBed { bed, cell });
        self.path = path.into();
    }
}

impl GameWorld {
    //分栏错开检查。先保留有效预约，天亮、断路或搬走寝具时释放，再安排空闲的动物。
    pub(super) fn assign_pasture_beds(&mut self, pi: usize, members: impl Iterator<Item = usize> + Clone) {
        let rest = self.calendar.is_night || self.weather.is_wet() || self.weather.is_cold()
            || matches!(self.weather, WeatherKind::Sandstorm | WeatherKind::Sandy);
        if !members.clone().any(|i| self.livestock[i].bed().is_some()
            || rest && self.livestock[i].activity == HerdAction::Roam) { return; }
        self.sync_rest_fixtures();
        let p = &self.pasture_zones[pi];
        let mut beds = self.pasture_beds(p);
        let mut notify = false;
        for i in members.clone() {
            let a = &mut self.livestock[i];
            let Some((bed, cell)) = a.bed() else { continue };
            let valid = beds.iter().position(|b| b.id == bed && b.access.contains(&cell)
                && Some(b.size) == a.bed_size(&self.resources));
            if let Some(index) = valid {
                if !a.path.is_empty() {
                    beds.swap_remove(index);
                    continue;
                }
                if rest && (a.sleeping() || Vec3::from_array(a.pos).floor().as_ivec3() == cell) {
                    let target = beds.swap_remove(index);
                    if !a.sleeping() {
                        a.stop_for(HerdAction::Sleeping { bed, cell, warm: target.warm });
                        a.pos = target.mount.to_array();
                        a.yaw = target.yaw;
                    }
                    continue;
                }
            }
            a.stop_for(HerdAction::Roam);
            a.idle_timer = 1.0;
            notify |= a.wool_ready(&self.resources) || a.slaughter_marked;
        }
        if rest && !beds.is_empty() {
            for i in members {
                self.livestock[i].send_to_bed(p, &self.resources, &self.terrain, &mut beds);
                if beds.is_empty() { break; }
            }
        }
        if notify { self.request_job(p.owner, super::JobId::Shepherd); }
    }
}
