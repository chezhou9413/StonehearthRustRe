use crate::renderer::FurniturePreview;
use glam::IVec3;
use sh_assets::i18n as lang;
use sh_sim::{GameWorld, ResourceId};

//安装家具沿用正常的模型原点和朝向。其他预览使用目录中的实物、模型或地标。
#[derive(Clone, Copy)]
pub(crate) enum Model {
    Fixture,
    Item(ResourceId),
    Qb(f32),
    Landmark,
}

//仅在开始放置时解析一次参数。连续确认期间不再查询整个目录。
#[derive(serde::Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    kind: String,
    uri: String,
    #[serde(default)]
    yaw: i32,
    #[serde(default)]
    repeat: bool,
    data: Option<serde_json::Value>,
}

pub(super) struct Placement {
    request: Request,
    path: String,
    model: Model,
    pub water: bool,
    fixture: Option<ResourceId>,
}

impl Placement {
    //模型必须来自已加载目录，不能由插件提交本机文件路径。
    pub fn new(world: &GameWorld, json: &str) -> Option<Self> {
        if json.len() > 3400 { return None; }
        let request: Request = serde_json::from_str(json).ok()?;
        if !matches!(request.yaw, 0 | 90 | 180 | 270) || request.uri.is_empty() || request.uri.len() > 512 { return None; }
        let uri = &request.uri;
        let mut water = false;
        let mut fixture = None;
        let (path, model) = match request.kind.as_str() {
            "item" => (uri, Model::Item(world.resources.find(uri)?)),
            "furniture" => {
                let kind = world.resources.find(uri)?;
                world.resources.get(kind).meta.furniture.as_ref()?;
                water = world.floats_on_water(kind);
                fixture = Some(kind);
                (uri, Model::Fixture)
            }
            "monster" => {
                let m = &world.catalog_monsters().iter().find(|d| &d.info.key == uri)?.info;
                (&m.qb, Model::Qb(m.scale))
            }
            "creature" | "fish" => {
                let d = world.catalog_creatures().iter().find(|d| &d.key == uri || &d.uri == uri)?;
                if request.kind == "fish" && !d.aquatic { return None; }
                water = d.aquatic;
                (&d.qb, Model::Qb(d.scale))
            }
            "plant" => {
                let d = world.catalog_plants().iter().find(|d| &d.key == uri || &d.uri == uri)?;
                (&d.qb, Model::Qb(d.scale))
            }
            "camp_prop" => {
                let d = world.catalog_props().iter().find(|d| &d.key == uri)?;
                (&d.qb, Model::Qb(d.scale))
            }
            "landmark" => {
                let d = world.catalog_landmarks().iter().find(|d| &d.key == uri)?;
                (&d.brush, Model::Landmark)
            }
            _ => return None,
        };
        Some(Self { path: path.clone(), request, model, water, fixture })
    }

    //使用玩家设置的左右旋转键。
    pub fn rotate(&mut self, step: i32) {
        self.request.yaw = (self.request.yaw + 90 * step).rem_euclid(360);
    }

    //预览和最终点击使用同一落点。房主仍独立复核命令。
    pub fn preview(&self, world: &GameWorld, hit: IVec3) -> FurniturePreview {
        let yaw = (self.request.yaw as f32).to_radians();
        let terrain = &world.terrain;
        let cell = if self.water && self.fixture.is_none() { hit } else { hit + IVec3::Y };
        let problem = if !terrain.in_bounds(cell.x, cell.y, cell.z) {
            Some(lang::tr("sim.installation.s_beyond_map"))
        } else if let Some(kind) = self.fixture {
            world.installation_problem(kind, cell, yaw, None, None, None)
        } else if self.water {
            (!terrain.get(hit.x, hit.y, hit.z).is_water()).then(|| lang::tr("ui.mods.water_required"))
        } else {
            (!terrain.is_walkable(cell.x, cell.y, cell.z) || !terrain.get(cell.x, cell.y, cell.z).is_air())
                .then(|| lang::tr("ui.mods.land_required"))
        };
        FurniturePreview { uri: self.path.clone(), model: self.model, cell, yaw, problem, extra: Vec::new(), variants: Vec::new() }
    }

    //取消只发送状态，无落点。扩展数据由动作处理器自行校验。
    pub fn result(&self, cell: Option<IVec3>) -> String {
        let r = &self.request;
        serde_json::json!({ "kind": r.kind, "uri": r.uri, "cell": cell.map(|v| v.to_array()), "yaw": r.yaw,
            "cancelled": cell.is_none(), "data": r.data }).to_string()
    }

    pub fn repeat(&self) -> bool { self.request.repeat }
}
