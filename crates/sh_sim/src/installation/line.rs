use glam::IVec3;
use sh_assets::vanilla::items::FurnitureSpec;
use super::{PlacementError, PlacementResult, StockSelection};
use crate::GameWorld;

//沿拖动较长的水平轴排布，间距取家具旋转后的实际占地。
pub fn line_cells(spec: &FurnitureSpec, start: IVec3, end: IVec3, yaw: f32) -> impl Iterator<Item = IVec3> {
    let (lo, hi) = spec.exact_bounds(super::placement::degrees(yaw));
    let delta = end - start;
    let axis = if delta.x.abs() >= delta.z.abs() { IVec3::X } else { IVec3::Z };
    let stride = (hi - lo).dot(axis.as_vec3()).ceil() as i32;
    let distance = delta.dot(axis);
    let step = axis * (distance.signum() * stride);
    (0..=distance.abs() / stride).map(move |i| start + step * i)
}

impl GameWorld {
    //房主按顺序逐件预约，遇到障碍或库存耗尽就停在最后一件成功的位置。
    pub fn submit_placement_line(&mut self, owner: u8, uri: String, start: IVec3, end: IVec3,
        yaw: f32, instant: bool, source: Option<StockSelection>) -> PlacementResult {
        if start == end {
            return self.submit_placement(owner, uri, start, yaw, instant, source);
        }
        if !yaw.is_finite() || start.y != end.y || !self.terrain.in_bounds(start.x, start.y, start.z)
            || !self.terrain.in_bounds(end.x, end.y, end.z) {
            return Err(PlacementError::InvalidLocation);
        }
        let catalog = self.resources.clone();
        let kind = catalog.find(&uri).ok_or(PlacementError::Unavailable)?;
        let spec = catalog.get(kind).meta.furniture.as_ref().ok_or(PlacementError::Unavailable)?;
        let mut result = Err(PlacementError::InvalidLocation);
        for cell in line_cells(spec, start, end, yaw) {
            if instant && self.installation_problem(kind, cell, yaw, None, None, None).is_some() { break; }
            let placed = self.submit_placement(owner, uri.clone(), cell, yaw, instant, source);
            if placed.is_err() && result.is_ok() { break; }
            result = placed;
            if !result.is_ok_and(|r| r.more_items) { break; }
        }
        result
    }
}
