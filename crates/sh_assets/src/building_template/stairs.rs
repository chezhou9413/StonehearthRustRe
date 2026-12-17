use glam::IVec3;
use serde::{Deserialize, Serialize};

//原版楼梯的水平范围为左闭右开。高度是上升限制，实际台阶数还取决于纵深和踏步间距。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct StairShape {
    pub min: IVec3,
    pub max: IVec3,
    pub facing: IVec3,
    pub height: i32,
    pub stride: i32,
    pub style: StairStyle,
}

//实心、下方掏空、只留上表面分别对应原版的三种布尔裁剪。
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum StairStyle { Block, Free, Skeletal }

impl StairShape {
    //沿上升方向的水平长度。
    pub fn depth(self) -> i32 { (self.max - self.min).dot(self.facing.abs()) }

    //每一道向前平移的阶梯体积只比前一层高一格，超过上升限制后形成平台。
    pub fn columns(self, mut emit: impl FnMut(IVec3, IVec3)) {
        let depth = self.depth();
        let side = IVec3::new(self.facing.z.abs(), 0, self.facing.x.abs());
        let width = (self.max - self.min).dot(side);
        let rise = (self.height.min(depth) + self.stride - 1) / self.stride;
        let start = self.min + (-self.facing).max(IVec3::ZERO) * (depth - 1);
        let len = if self.style == StairStyle::Skeletal { depth + rise * self.stride } else { depth };
        for d in 0..len {
            let top = (d / self.stride).min(rise);
            let bottom = match self.style {
                StairStyle::Block => 0,
                StairStyle::Free => ((d - 1) / self.stride).max(0).min(rise),
                StairStyle::Skeletal => top,
            };
            for n in 0..width {
                let p = start + self.facing * d + side * n;
                emit(p + IVec3::Y * bottom, p + IVec3::Y * top);
            }
        }
    }

    //模板编译和手绘实体共用相同的水平边界与逐级高度。
    pub fn voxels(self, mut emit: impl FnMut(IVec3)) {
        self.columns(|a, b| {
            for y in a.y..=b.y { emit(a.with_y(y)); }
        });
    }
}
