use crate::i18n as lang;
use glam::IVec3;
use serde::Deserialize;

use super::{BlueprintFixture, BuildMaterial, BuildVoxelKind, CompiledBlueprint, VoxelMap, WallView, finalize_blueprint};
use crate::color_map::srgb_to_linear;
use crate::defs::ResourceCatalog;
use crate::vanilla::fixtures::wall_normal;

const TOWER: &str = "sh_core:tower_test";
const RISE: i32 = 6;
//以楼梯井为中心，按从北到南、从西到东的顺序排列八个设施区。
const BAYS: [(i32, i32, i32); 8] = [
    (-7, -7, 180), (0, -7, 180), (7, -7, 180),
    (-7, 0, 270), (7, 0, 90),
    (-7, 7, 0), (0, 7, 0), (7, 7, 0),
];

//核心模组按层提供设施和配色，空位留给底层的贯通通道。
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TowerLayout {
    name: String,
    stone: [u8; 3],
    trim: [u8; 3],
    band: [u8; 3],
    planks: [u8; 3],
    steps: [u8; 3],
    door: String,
    window: String,
    lamp: String,
    turret: String,
    brazier: String,
    floors: Vec<[Option<String>; 8]>,
}

impl TowerLayout {
    //只在选择炮楼压测时读取定义。
    pub fn load(assets: &crate::AssetDatabase) -> Result<Self, String> {
        assets.registry.definition(&assets.vfs, TOWER).map_err(|e| e.to_string())
    }

    //在加载线程生成同一张施工图，楼梯、楼板和防御设施都走正常工序。
    pub fn compile(self, resources: &ResourceCatalog) -> Result<CompiledBlueprint, String> {
        if self.floors.is_empty() { return Err(lang::tr("assets.building_template.building_needs_least_one_floor").into()); }
        let mut plan = TowerPlan { resources, blocks: VoxelMap::new(), fixtures: Vec::new() };
        for (level, floor) in self.floors.iter().enumerate() {
            let y = level as i32 * RISE;
            self.structure(&mut plan.blocks, level, false);
            for (uri, (x, z, yaw)) in floor.iter().zip(BAYS) {
                if let Some(uri) = uri {
                    plan.fixture(uri, IVec3::new(x, y + 1, z), yaw, false)?;
                }
            }
            for yaw in [0, 90, 180, 270] {
                let outward = wall_normal(yaw);
                let along = wall_normal(yaw + 90);
                let wall = IVec3::Y * y + outward * 11;
                if level == 0 {
                    plan.fixture(&self.door, wall + IVec3::Y, yaw, true)?;
                }
                for side in [-6, 6] {
                    plan.fixture(&self.window, wall + along * side + IVec3::Y * 2, yaw, true)?;
                }
                plan.fixture(&self.lamp, wall - outward + along * 3 + IVec3::Y * 3, (yaw + 180) % 360, true)?;
            }
        }
        self.structure(&mut plan.blocks, self.floors.len(), true);
        let top = self.floors.len() as i32 * RISE + 1;
        for (x, z, yaw) in BAYS {
            plan.fixture(&self.turret, IVec3::new(x, top, z), (yaw + 180) % 360, false)?;
        }
        for x in [-5, 5] {
            for z in [-5, 5] {
                plan.fixture(&self.brazier, IVec3::new(x, top, z), 0, false)?;
            }
        }
        finalize_blueprint(TOWER, lang::label(&self.name), None, false, plan.blocks, plan.fixtures)
            .ok_or_else(|| lang::tr("assets.building_template.lack_constructionable_structures_artillery_build").into())
    }

    //外沿挑檐连接四角墩柱，屋顶垛口在各炮位前留出射界。
    fn structure(&self, blocks: &mut VoxelMap, level: usize, roof: bool) {
        use BuildMaterial::{Stone, Wood};
        use BuildVoxelKind::{Column, Floor, Stairs, Wall};
        let [stone, trim, band, planks, steps] =
            [self.stone, self.trim, self.band, self.planks, self.steps].map(srgb_to_linear);
        let base = level as i32 * RISE;
        let group = level as u32 * 8 + 1;
        let plain = WallView::default();
        for z in -12i32..=12 {
            for x in -12i32..=12 {
                let p = IVec3::new(x, base, z);
                let edge = x.abs().max(z.abs());
                let offset = x.abs().min(z.abs());
                let shaft = (1..=2).contains(&x.abs()) && z.abs() <= 2;
                if level == 0 || !shaft {
                    let (color, mat) = if edge >= 11 { (trim, Stone) }
                        else if level == 0 || roof { (stone, Stone) } else { (planks, Wood) };
                    blocks.insert(p, (color, Floor, mat, plain, group));
                }
                if !roof && z.abs() <= 2 && x.abs() <= 2 {
                    if x == 0 {
                        for h in 1..RISE {
                            blocks.insert(p + IVec3::Y * h, (trim, Column, Stone, plain, group + 1));
                        }
                    } else {
                        //两股梯道各宽两格，方向逐层保持不变，转身处上方不会撞到下一跑。
                        let step = RISE / 2 - z * x.signum();
                        blocks.insert(p + IVec3::Y * step, (steps, Stairs, Wood, plain, group + 2));
                    }
                }
                let pier = offset >= 10 || (edge == 12 && offset == 3);
                if !pier && edge != 11 { continue; }
                let height = if !roof { RISE - 1 } else if offset >= 10 { 3 }
                    else if matches!(offset, 2..=4 | 9) { 2 } else { 1 };
                let (normal, face) = if x.abs() > z.abs() {
                    (IVec3::X * x.signum(), if x > 0 { 3 } else { 4 })
                } else {
                    (IVec3::Z * z.signum(), if z > 0 { 5 } else { 6 })
                };
                for h in 1..=height {
                    let color = if roof { if h == height { trim } else { stone } }
                        else if h == RISE - 1 && level % 2 == 0 || (offset <= 1 && level > 0) { band }
                        else if pier { trim } else { stone };
                    let wall = WallView::new(normal, h == 1);
                    blocks.insert(p + IVec3::Y * h, (color, Wall, Stone, wall, group + face));
                }
            }
        }
    }
}

//在同一坐标系下放置设施并切出门窗，最后统一归一化图纸原点。
struct TowerPlan<'a> {
    resources: &'a ResourceCatalog,
    blocks: VoxelMap,
    fixtures: Vec<BlueprintFixture>,
}

impl TowerPlan<'_> {
    //按旋转后的真实占地居中，避免偶数宽家具偏进走道或楼梯井。
    fn fixture(&mut self, uri: &str, center: IVec3, yaw: i32, wall_mounted: bool) -> Result<(), String> {
        let spec = self.resources.find(uri).and_then(|id| self.resources.get(id).meta.furniture.as_ref())
            .ok_or_else(|| lang::trf("assets.building_template.lack_definition_placement_artillery_building", &[format_args!("{uri}")]))?;
        let (lo, hi) = spec.exact_bounds(yaw);
        let size = (hi - lo).ceil().as_ivec3();
        if !wall_mounted && size.max_element() >= RISE {
            return Err(lang::trf("assets.building_template.artillery_building_facilities_exceed_reserved", &[format_args!("{uri}")]));
        }
        let local_pos = center - ((lo + hi) * 0.5).with_y(lo.y).floor().as_ivec3();
        if wall_mounted && spec.portal_cut.is_some() {
            for d in spec.fixture_cells(yaw) {
                if self.blocks.remove(&(local_pos + d)).is_none() {
                    return Err(lang::trf("assets.building_template.door_window_gun_building_go", &[format_args!("{uri}")]));
                }
            }
        }
        self.fixtures.push(BlueprintFixture { quality: None, uri: uri.into(), local_pos, rotation_deg: yaw, wall_mounted });
        Ok(())
    }
}
