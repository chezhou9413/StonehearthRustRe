use crate::i18n as lang;
use glam::{IVec3, Vec3};

use super::items::{FixtureRegions, FurnitureSpec};
use crate::defs::ResourceCatalog;

const MIDDLE: Vec3 = Vec3::new(0.5, 0.0, 0.5);

//窗框只在墙的正反两面提供挂点，宽度按旋转后的实际开口计算。
#[derive(Clone, Copy, Debug)]
pub struct WindowFrame {
    pub min: IVec3,
    pub end: IVec3,
    pub axis: IVec3,
}

impl WindowFrame {
    //切口的上界不占格。
    pub fn contains(self, cell: IVec3) -> bool {
        cell.cmpge(self.min).all() && cell.cmplt(self.end).all()
    }

    //保持鼠标命中的高度，沿墙面将窗帘中心线对齐窗框。
    pub fn align(self, hit: IVec3, normal: IVec3, spec: &FurnitureSpec) -> IVec3 {
        let Some(angle) = wall_rotation(normal) else { return hit };
        if self.axis != normal.abs() { return hit; }
        let (lo, hi) = spec.fixture_bounds(angle);
        let along = normal.cross(IVec3::Y).abs();
        let center = (self.min + self.end - lo - hi) / 2;
        hit + along * (center - hit)
    }
}

//门扇和守卫装置共用可破坏物件模板中的耐久与维修工时。
#[derive(Debug, Clone, Copy, serde::Serialize)]
pub struct FixtureDurability {
    pub health: f32,
    pub work_units: u32,
}

impl FixtureDurability {
    //模板省略维修工时的物件每轮使用一次扳手。
    pub(super) fn read(doc: &serde_json::Value) -> Option<Self> {
        let siege = doc["entity_data"].get("stonehearth:siege_object")?;
        let health = doc["components"]["stonehearth:attributes"]["max_health"]["value"].as_f64()? as f32;
        let units = siege.get("repair_work_units").map_or(Some(1), |v| v.as_u64())?;
        let work_units = u32::try_from(units).ok()?;
        (health.is_finite() && health > 0.0 && work_units > 0).then_some(Self { health, work_units })
    }
}

//门扇的感应范围、锁定命令和动画表来自叠加各层模板后的实体组件。
#[derive(Debug, Clone)]
pub struct DoorSpec {
    pub radius: f32,
    pub allow_larger: bool,
    pub allow_critters: bool,
    pub lockable: bool,
    pub durability: Option<FixtureDurability>,
    pub rig: String,
}

impl DoorSpec {
    //只有带感应器的门会自动开合，普通门不提供锁定命令。
    pub(super) fn read(doc: &serde_json::Value) -> Option<Self> {
        let c = &doc["components"];
        let sensor = c["stonehearth:door"]["sensor"].as_str()?;
        let radius = c["sensor_list"]["sensors"][sensor]["radius"].as_f64()? as f32;
        let rig = c["render_info"]["animation_table"].as_str()?.trim_start_matches('/').to_owned();
        if !rig.contains('/') {
            log::warn!("{}", lang::trf("assets.vanilla.door_skeleton_resource_catalogue_read", &[format_args!("{rig}")]));
            return None;
        }
        let lockable = c["stonehearth:commands"]["commands"].as_array()
            .is_some_and(|commands| commands.iter().any(|cmd| cmd == "stonehearth:commands:toggle_lock"));
        let durability = FixtureDurability::read(doc);
        if durability.is_none() && doc["entity_data"].get("stonehearth:siege_object").is_some() {
            log::error!("{}", lang::trf("assets.vanilla.door_fan_irresistence_maintenance_hours", &[format_args!("{rig}")]));
            return None;
        }
        let allow_larger = c["stonehearth:door"]["allow_larger"].as_bool() != Some(false);
        let allow_critters = c["stonehearth:door"]["allow_critters"].as_bool() != Some(false);
        Some(Self { radius, allow_larger, allow_critters, lockable, rig, durability })
    }

    //动作和声音共用同一份开关门效果声明。
    pub fn effect(&self, action: &str) -> String {
        let folder = self.rig.rsplit_once('/').unwrap().0;
        format!("{folder}/effects/{action}.json")
    }
}

//建筑配件沿墙的朝向以负 Z 为零度。
pub fn wall_rotation(normal: IVec3) -> Option<i32> {
    match normal {
        IVec3::NEG_Z => Some(0),
        IVec3::NEG_X => Some(90),
        IVec3::Z => Some(180),
        IVec3::X => Some(270),
        _ => None,
    }
}

//从配件的角度取得朝向玩家的面。
pub fn wall_normal(degrees: i32) -> IVec3 {
    [IVec3::NEG_Z, IVec3::NEG_X, IVec3::Z, IVec3::X][(degrees.rem_euclid(360) / 90) as usize]
}

//用坐标交换精确旋转原始边界，避免直角旋转带入三角函数误差。
pub(crate) fn rotate(p: Vec3, degrees: i32) -> Vec3 {
    match degrees.rem_euclid(360) {
        90 => Vec3::new(p.z, p.y, -p.x),
        180 => Vec3::new(-p.x, p.y, -p.z),
        270 => Vec3::new(-p.z, p.y, p.x),
        _ => p,
    }
}

impl ResourceCatalog {
    //偶数宽度的配件以格线为轴，奇数宽度以格心为轴。物品和蓝图共用相同偏移。
    pub fn fixture_position(&self, uri: &str, center: Vec3, yaw: f32) -> Vec3 {
        let Some(id) = self.find(uri) else { return center };
        //栽下的幼株以目标格心为根部，预览和待安装模型也不随枝叶的占地偏移。
        if self.vanilla.as_ref().is_some_and(|v| v.landmarks.saplings.contains_key(&id)) { return center; }
        let meta = &self.get(id).meta;
        let Some(spec) = &meta.furniture else { return center };
        //静态网格的原点在底面中央，按旋转后的实际占地对齐。带骨架和门轴的模型保留原始枢轴。
        if !spec.static_pivot && spec.workshop.is_none() && !spec.is_portal && spec.door.is_none() && meta.siege_gizmo.is_none()
            && !self.vanilla.as_ref().is_some_and(|v| v.tribute.aftermath.invasion.chime == uri) {
            let angle = (yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
            let (lo, hi) = spec.exact_bounds(angle);
            return center - MIDDLE + (lo + hi).with_y(0.0) * 0.5;
        }
        spec.fixture_position(center, yaw)
    }
}

impl FurnitureSpec {
    //同层的地毯可以铺在落地家具下，地毯之间仍检查碰撞。
    pub fn shares_floor(&self, other: &Self) -> bool {
        self.floor_decor != other.floor_decor && self.placeable_on_ground && other.placeable_on_ground
            && !self.is_portal && !other.is_portal
    }

    //灌木的原始边界可以落在半格上，按采集点编译后的四向占地选择工位。
    pub(crate) fn bind_plant_collision(&mut self, collision: [Option<[i16; 6]>; 4]) {
        let [Some(a), Some(b), Some(c), Some(d)] = collision else { return };
        let bounds = [a, b, c, d].map(|region| {
            let [x, y, z, u, v, w] = region.map(i32::from);
            (IVec3::new(x, y, z), IVec3::new(u, v, w))
        });
        (self.collision_min, self.collision_max) = bounds[0];
        self.footprint = self.collision_max - self.collision_min;
        self.blocks_walk = true;
        self.regions = FixtureRegions::Plant(Box::new(bounds.map(|(a, b)| (a.as_vec3(), b.as_vec3()))));
    }

    //已安装的窗和草图上的窗使用相同的格子范围。
    pub fn window_frame(&self, cell: IVec3, angle: i32) -> Option<WindowFrame> {
        if !self.is_window { return None; }
        let (min, end) = self.fixture_bounds(angle);
        Some(WindowFrame { min: cell + min, end: cell + end, axis: wall_normal(angle).abs() })
    }

    //已解析的家具和机关直接按摆放角度换算模型原点。
    pub fn fixture_position(&self, center: Vec3, yaw: f32) -> Vec3 {
        let angle = (yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
        let origin = rotate(self.region_origin, angle);
        center + origin - self.grid_origin(angle) - MIDDLE
    }

    //操作格按格心旋转，再和碰撞盒一起对齐。锻炉等以格线为轴的工位不能直接绕锚点格心转。
    pub fn work_cell_transform(&self, yaw: f32) -> impl Fn(IVec3) -> IVec3 {
        let angle = (yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90;
        let shift = self.grid_origin(angle) + MIDDLE;
        move |cell| (rotate(cell.as_vec3() + MIDDLE, angle) - shift).as_ivec3()
    }

    //取最近整数时负半格归到大的一侧。木窗的切口在零度和一百八十度都是 [-1, 1)。
    fn grid_origin(&self, degrees: i32) -> Vec3 {
        (rotate(self.region_origin, degrees) - MIDDLE + Vec3::splat(0.5)).floor()
    }

    //原版先旋转碰撞盒的两个角，再平移到锚点，半格边界不会随朝向跳到另一侧。
    pub fn exact_regions(&self, degrees: i32) -> impl Iterator<Item = (Vec3, Vec3)> + '_ {
        let (regions, shift) = match &self.regions {
            FixtureRegions::Plant(bounds) => (std::slice::from_ref(&bounds[(degrees.rem_euclid(360) / 90) as usize]), None),
            FixtureRegions::Boxes(boxes) => (boxes.as_slice(), Some(self.grid_origin(degrees))),
        };
        regions.iter().map(move |&(lo, hi)| {
            let Some(shift) = shift else { return (lo, hi) };
            let (a, b) = (rotate(lo, degrees), rotate(hi, degrees));
            (a.min(b) - shift, a.max(b) - shift)
        })
    }

    //模型、底框和蓝图转向共用连续坐标，只有登记体素时才换算为格子。
    pub fn exact_bounds(&self, degrees: i32) -> (Vec3, Vec3) {
        self.exact_regions(degrees).reduce(|(lo, hi), (a, b)| (lo.min(a), hi.max(b))).unwrap()
    }

    //将配件绕所在格的中心转动，偶数宽度的门窗和半格家具使用同一个基准。
    pub(crate) fn rotation_offset(&self, from: i32, to: i32) -> IVec3 {
        let (lo, hi) = self.exact_bounds(from);
        let a = rotate(lo - MIDDLE, to - from);
        let b = rotate(hi - MIDDLE, to - from);
        (a.min(b) + MIDDLE - self.exact_bounds(to).0).round().as_ivec3()
    }

    //地形支撑和通行格沿用整数坐标。
    pub fn rotated_regions(&self, degrees: i32) -> impl Iterator<Item = (IVec3, IVec3)> + '_ {
        self.exact_regions(degrees).map(super::items::grid_box)
    }

    //返回旋转后覆盖所有方盒的范围，上界不占格。
    pub fn fixture_bounds(&self, degrees: i32) -> (IVec3, IVec3) {
        self.rotated_regions(degrees).reduce(|(lo, hi), (a, b)| (lo.min(a), hi.max(b))).unwrap()
    }

    //碰撞检测只检查各方盒真正占据的格子，保留床身和椅背之间的空隙。
    pub fn fixture_cells(&self, degrees: i32) -> impl Iterator<Item = IVec3> + '_ {
        self.rotated_regions(degrees).flat_map(|(lo, hi)| {
            (lo.y..hi.y).flat_map(move |y| (lo.z..hi.z).flat_map(move |z|
                (lo.x..hi.x).map(move |x| IVec3::new(x, y, z))))
        })
    }

    //壁灯可以只靠底座固定，灯罩仍占用完整碰撞区域。其他配件需要完整底面或背板。
    pub fn fixture_support(&self, degrees: i32, normal: IVec3) -> impl Iterator<Item = IVec3> + '_ {
        let (mut lo, mut hi) = self.fixture_bounds(degrees);
        if normal.y == 0 && self.wall_mount_at_base { hi.y = lo.y + 1; }
        for axis in 0..3 {
            if normal[axis] == 1 {
                hi[axis] = lo[axis];
                lo[axis] -= 1;
            } else if normal[axis] == -1 {
                lo[axis] = hi[axis];
                hi[axis] += 1;
            }
        }
        //多段家具只在底座或背板接触的位置要求支撑，悬出的部件和空角不占支撑格。
        let segmented = matches!(&self.regions, FixtureRegions::Boxes(boxes) if boxes.len() > 1);
        (lo.y..hi.y).flat_map(move |y| (lo.z..hi.z).flat_map(move |z|
            (lo.x..hi.x).map(move |x| IVec3::new(x, y, z)))).filter(move |&p| {
                let contact = p + normal;
                !segmented || self.rotated_regions(degrees).any(|(a, b)| contact.cmpge(a).all() && contact.cmplt(b).all())
            })
    }
}
