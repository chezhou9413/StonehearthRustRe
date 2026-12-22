use super::Level;
use glam::{DVec3, IVec3, Mat4, Quat, Vec3};
use ironvoxel::{ecs::Step, physics::Body, stream::REGION_SIZE};
use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, sync::Arc};

//每种模型只随场景保存一份有色体素，压缩存档不依赖本机的素材路径。
#[derive(Serialize, Deserialize)]
pub struct Shape {
    pub size: IVec3,
    pub cells: Vec<(IVec3, [u8; 3])>,
}

//位置在脚底中心，span 是模型最长边的世界格数。
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Object {
    pub model: String,
    pub name: String,
    pub at: DVec3,
    pub angle: f32,
    pub span: f32,
    pub tint: [f32; 3],
    pub gravity: bool,
    #[serde(skip)]
    pub velocity: f32,
}

impl Object {
    //物体围绕底面中心旋转，渲染和射线拾取共用同一变换。
    pub fn transform(&self, shape: &Shape, anchor: IVec3) -> Mat4 {
        let size = shape.size.as_vec3();
        let scale = Vec3::splat(self.span / size.max_element());
        let turn = Quat::from_rotation_y(self.angle.to_radians());
        Mat4::from_scale_rotation_translation(scale, turn, (self.at - anchor.as_dvec3()).as_vec3())
            * Mat4::from_translation(-size * Vec3::new(0.5, 0.0, 0.5))
    }
}

//每次拖动只记录一次，模型数据由所有实例共享。
#[derive(Clone)]
enum Undo { Added, Removed(usize, Object), Changed(usize, Object) }

#[derive(Default, Clone, Serialize, Deserialize)]
pub struct Objects {
    pub models: BTreeMap<String, Arc<Shape>>,
    pub items: Vec<Object>,
    #[serde(skip)]
    pub selected: Option<usize>,
    #[serde(skip)]
    history: Vec<Undo>,
}

impl Objects {
    //只将场景仍然使用的模型写入快照。
    pub(super) fn snapshot(&self) -> Self {
        let models = self.items.iter().map(|o| (o.model.clone(), self.models[&o.model].clone())).collect();
        Self { items: self.items.clone(), models, selected: self.selected, history: Vec::new() }
    }

    //读取外部工程时检查引用和空间范围。
    pub(super) fn validate(&self) -> Result<(), String> {
        for (name, model) in &self.models {
            if model.cells.is_empty() || model.size.min_element() <= 0 || model.size.max_element() > 4096
                || model.cells.iter().any(|(p, _)| p.min_element() < 0 || !p.cmplt(model.size).all()) {
                return Err(format!("模型 {name} 的体素坐标无效"));
            }
        }
        for obj in &self.items {
            if !self.models.contains_key(&obj.model) || !(0.25..=32.0).contains(&obj.span)
                || !obj.at.is_finite() || obj.at.abs().max_element() > f64::from(i32::MAX - 1024) {
                return Err(format!("物体 {} 的模型或变换无效", obj.name));
            }
        }
        Ok(())
    }

    //只保存改变前的实例，撤销时不复制模型。
    pub fn remember(&mut self, index: usize) {
        self.history.push(Undo::Changed(index, self.items[index].clone()));
    }

    //新建或复制后直接选中，便于连续调整。
    pub fn push(&mut self, item: Object) {
        self.history.push(Undo::Added);
        self.selected = Some(self.items.len());
        self.items.push(item);
    }

    //移除实例后保留其模型供撤销。
    pub fn remove(&mut self) {
        if let Some(i) = self.selected.take() { self.history.push(Undo::Removed(i, self.items.remove(i))); }
    }

    //恢复上一次物体操作和对应的选择。
    pub fn undo(&mut self) {
        self.selected = match self.history.pop() {
            Some(Undo::Added) => { self.items.pop(); None }
            Some(Undo::Changed(i, item)) => { self.items[i] = item; Some(i) }
            Some(Undo::Removed(i, item)) => { self.items.insert(i, item); Some(i) }
            None => self.selected,
        };
    }
}

impl Level {
    //新实例放在当前视野中央的地面上，未加载时提示等待。
    pub fn add_object(&mut self, key: &str, name: String, shape: Arc<Shape>) -> Result<(), String> {
        let p = self.focus.floor().as_ivec3();
        let y = (p.y - REGION_SIZE..=p.y + REGION_SIZE).filter(|&y| {
            let ground = p.with_y(y);
            self.stream.loaded().cell(ground).is_some_and(|v| v != 0)
                && self.stream.loaded().cell(ground + IVec3::Y) == Some(0)
        }).min_by_key(|y| y.abs_diff(p.y)).ok_or("焦点附近没有已加载的地面")?;
        let at = DVec3::new(p.x as f64 + 0.5, y as f64 + 1.0, p.z as f64 + 0.5);
        self.objects.models.entry(key.into()).or_insert(shape);
        self.objects.push(Object { model: key.into(), name, at, angle: 0.0, span: 4.0,
            gravity: false, velocity: 0.0, tint: [1.0; 3] });
        self.dirty = true;
        Ok(())
    }
}

//按固定步长处理垂直运动。未加载的区域冻结，避免物体穿过尚未生成的地形。
pub(super) fn simulate(level: &mut Level, step: Step) {
    let anchor = level.anchor();
    let loaded = level.stream.loaded();
    for item in &mut level.objects.items {
        if !item.gravity || (item.at - level.focus).abs().max_element() > 512.0 { continue; }
        let model = &level.objects.models[&item.model];
        let transform = item.transform(model, anchor);
        let size = model.size.as_vec3();
        let half = (transform.x_axis.abs().truncate() * size.x + transform.y_axis.abs().truncate() * size.y
            + transform.z_axis.abs().truncate() * size.z) * 0.5;
        let mut body = Body { center: transform.transform_point3(size * 0.5), half, velocity: Vec3::Y * item.velocity };
        let normal = body.advance(step.seconds, Vec3::NEG_Y * 18.0, 0.28, |p| {
            loaded.cell(p + anchor) != Some(0)
        });
        item.velocity = if normal.y != 0 && body.velocity.y.abs() < 0.5 { 0.0 } else { body.velocity.y };
        item.at.y = f64::from(body.center.y - half.y) + f64::from(anchor.y);
    }
}
