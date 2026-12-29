use sh_assets::i18n::{self as lang, ExpectText as _};
use super::{fixture, GpuMesh, ModelCache, RiggedPart};
use glam::{Mat4, Vec3};
use sh_assets::{AssetDatabase, catalog::CatalogEntry, rig::RigAnimation, vanilla::items::SiegeGizmoSpec};
use sh_sim::PlacedFurniture;

//底座使用家具的摆放角度，只有实体列出的活动部件跟随动作目标。
pub(crate) struct GizmoModel {
    parts: Vec<(RiggedPart, bool)>,
    origin: Vec3,
    //部分移植骨架的动画记录绝对部件位置，此时不再减去家具原点。
    absolute: bool,
    idle: RigAnimation,
    active: RigAnimation,
    spent: Option<RigAnimation>,
    projectile: Option<(String, String, bool)>,
    trigger: f32,
    scale: f32,
    //摆放时 fixture_transform 已叠加的美术朝向校正；瞄准角要按骨架原始方向算，需扣除。
    front_correction: f32,
    //齐射炮台按设定仰角把炮身抬起来，绕模型中心枢轴旋转，避免抬起后底座整天翻到地里。
    pitch: Option<f32>,
    pitch_pivot: Vec3,
}

impl GizmoModel {
    //预览、待机、触发和用尽状态使用同一原点和骨架。
    pub(super) fn load(device: &wgpu::Device, assets: &AssetDatabase, entry: &CatalogEntry,
        spec: &SiegeGizmoSpec) -> Result<(GpuMesh, Option<GpuMesh>, Self), String> {
        let skeleton = assets.load_rig(&spec.rig).map_err(|e| e.to_string())?;
        let folder = spec.rig.rsplit_once('/').ok_or_else(|| lang::trf("client.model_cache.organ_skeleton_missing_directory", &[format_args!("{}", spec.rig)]))?.0;
        let clip = |effect: &str| {
            let path = fixture::animation_path(assets, effect, folder)?;
            assets.load_animation("gizmo", &path).map_err(|e| e.to_string())
        };
        let idle = clip(&spec.idle)?;
        let active = clip(&spec.effect)?;
        let spent = spec.spent.as_deref().map(clip).transpose()?;
        let clips: Vec<_> = [&idle, &active].into_iter().chain(&spent).collect();
        let (mesh, translucent, parts, absolute) = fixture::parts(device, assets, entry, Some(&skeleton), &clips)?;
        let parts = parts.into_iter().map(|part| {
            let rotating = spec.rotating.contains(&part.bone_name);
            (part, rotating)
        }).collect();
        let projectile = if let (Some(bone), Some(launch)) = (&spec.attachment, &spec.projectile) {
            let effect = assets.registry.load_merged_json(&assets.vfs, &spec.idle).map_err(|e| e.to_string())?;
            let show_idle = effect["tracks"].as_object().is_some_and(|tracks| tracks.iter().any(|(name, t)|
                !name.starts_with('_') && t["type"] == "attach_item_effect" && t["bone"] == bone.as_str()));
            Some((launch.entity.clone(), bone.clone(), show_idle))
        } else { None };
        let origin = entry.model_origin / entry.scale;
        Ok((mesh, translucent, Self {
            parts, origin, absolute, idle, active, spent, projectile,
            trigger: spec.trigger, scale: entry.scale,
            front_correction: fixture::front_correction(Some(entry)),
            pitch: spec.volley.as_ref().map(|v| v.angle_deg.to_radians()),
            pitch_pivot: skeleton.bones.get("main").copied().unwrap_or(Vec3::ZERO) - origin,
        }))
    }

    //按显示时间取动作姿态，离开挂点后由独立的飞行模型接续。
    pub fn visit<'a>(&'a self, models: &'a ModelCache, f: &PlacedFurniture, mat: Mat4, time: f32,
        mut draw: impl FnMut(&'a GpuMesh, Option<&'a GpuMesh>, Mat4)) {
        let state = f.gizmo.expect_text("client.model_cache.machine_model_needs_corresponding_action");
        let active = state.started.map(|start| (time - start).max(0.0))
            .filter(|t| *t < self.active.duration_sec());
        let (clip, age, looping) = if let Some(t) = active {
            (&self.active, t, false)
        } else if f.ammo == 0 && let Some(spent) = &self.spent {
            (spent, 0.0, false)
        } else { (&self.idle, time, true) };
        //齐射炮台平时也抬着炮口朝天；瞄准开火时先按目标调整水平朝向，再绕模型中心枢轴仰起。
        let aim = if active.is_some() {
            Mat4::from_rotation_y(state.yaw - f.yaw - self.front_correction)
        } else { Mat4::IDENTITY };
        let pitch = self.pitch.map_or(Mat4::IDENTITY, |angle| {
            Mat4::from_translation(self.pitch_pivot)
                * Mat4::from_rotation_x(-angle)
                * Mat4::from_translation(-self.pitch_pivot)
        });
        let turn = mat * aim * pitch;
        let sample = |bone| {
            let p = clip.sample_bone_mode(bone, age, looping)?;
            let offset = if self.absolute { p.pos } else { p.pos - self.origin };
            Some(Mat4::from_scale_rotation_translation(p.scale, p.rot, offset))
        };
        for (part, rotating) in &self.parts {
            let local = sample(&part.bone_name).expect_text("client.model_cache.organ_animations_missing_verified_widgets");
            draw(&part.mesh, part.translucent.as_ref(), if *rotating { turn * local } else { mat * local });
        }
        if let Some((uri, bone, show_idle)) = &self.projectile
            && active.map_or(*show_idle && f.ammo > 0, |_| {
                state.target.is_some() && state.started.is_some_and(|start| time < start + self.trigger)
            })
            && let Some(pose) = sample(bone)
            && let Some(mesh) = models.entity_mesh(uri)
        {
            //飞行实体自身的网格已经使用世界尺寸，挂到机关时只继承姿态。
            draw(mesh, models.entity_translucent_mesh(uri), turn * pose * Mat4::from_scale(Vec3::splat(self.scale.recip())));
        }
    }
}
