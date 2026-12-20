use glam::Vec3;
use serde::{Deserialize, Serialize};

use crate::buffs::BuffKind;
use crate::calendar::SIM_SECONDS_PER_HOUR as HOUR;
use crate::embark::GameModeKind;
use crate::farming::FarmPlotState;
use crate::{GameWorld, VoxelWorld};

//脚本从负十二点五到正十二点五，首尾都生成一条沙带。
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub struct Sandstorm {
    pub fronts: [Option<Vec3>; 26],
    pub direction: Vec3,
    center: Vec3,
    spent: u32,
    wait: f32,
}

impl Sandstorm {
    //客机按房主传来的前沿绘制沙带。
    pub(super) fn display(fronts: [Option<Vec3>; 26], direction: Vec3) -> Self {
        Self { fronts, direction, center: Vec3::ZERO, spent: 0, wait: 0.0 }
    }

    //沙带沿地表移动，每步下降不超过零点二二五格。遇到不通的地形时该段停止发射。
    fn advance(&mut self, terrain: &VoxelWorld) {
        let right = self.direction.cross(Vec3::Y);
        for (i, front) in self.fronts.iter_mut().enumerate() {
            if self.spent & (1 << i) != 0 { continue; }
            let mut p = self.center + right * (10.0 * (i as f32 - 12.5));
            let (x, z) = (p.x.floor() as i32, p.z.floor() as i32);
            let Some(y) = terrain.surface_y(x, z) else {
                if front.take().is_some() { self.spent |= 1 << i; }
                continue;
            };
            if let Some(old) = *front {
                p.y = old.y;
                if terrain.is_solid_support(x, p.y.floor() as i32, z)
                    || !terrain.has_line_of_sight(old + Vec3::Y * 0.05, p + Vec3::Y * 0.05) {
                    let climb = (0..=25).find(|h| !terrain.is_solid_support(x, p.y.floor() as i32 + h, z));
                    let Some(h) = climb else {
                        *front = None;
                        self.spent |= 1 << i;
                        continue;
                    };
                    p.y += h as f32;
                } else if !terrain.is_solid_support(x, (p.y - 0.225).floor() as i32, z) {
                    p.y -= 0.225;
                }
            } else {
                p.y = (y + 1) as f32;
            }
            *front = Some(p);
        }
        self.center += self.direction * 0.8;
    }

    //每个前沿周围五格的立方体既是作物受损区，也是单位减益区。
    fn touches(&self, pos: Vec3) -> bool {
        self.fronts.iter().flatten().any(|p| (pos - *p).abs().max_element() <= 5.0)
    }
}

impl GameWorld {
    //沙尘暴开始后随机等待至多两小时，从地图北边斜向南边。
    pub(super) fn start_sandstorm(&mut self) {
        let width = self.terrain.size_x() as f32;
        let start = (self.next_rand_f32() * 0.7 * width).floor();
        let end = ((0.3 + self.next_rand_f32() * 0.7) * width).floor();
        let direction = Vec3::new(end - start, 0.0, self.terrain.size_z() as f32).normalize();
        self.weather_events.sandstorm = Some(Sandstorm {
            fronts: [None; 26], direction, center: Vec3::new(start, 0.0, 0.0),
            spent: 0, wait: 2.0 * HOUR * self.next_rand_f32(),
        });
    }

    //主机每三十游戏秒推进一次，粒子和伤害共用前沿位置，读档不会重新起风。
    pub(super) fn step_sandstorm(&mut self, dt: f32) {
        let Some(storm) = &mut self.weather_events.sandstorm else { return; };
        storm.wait -= dt;
        if storm.wait > 0.0 { return; }
        storm.wait += HOUR / 120.0;
        storm.advance(&self.terrain);
        if storm.fronts.iter().all(Option::is_none) && storm.spent != 0 {
            self.weather_events.sandstorm = None;
            return;
        }

        if self.game_mode != GameModeKind::Peaceful {
            for c in &mut self.citizens {
                if !c.is_incapacitated() && storm.touches(c.pos) {
                    c.buffs.apply(BuffKind::Sandstorm, HOUR / 4.0, 0);
                }
            }
            for m in &mut self.hostiles {
                if m.hp > 0.0 && storm.touches(m.pos.into()) {
                    m.buffs.apply(BuffKind::Sandstorm, HOUR / 4.0, 0);
                }
            }
        }

        //和平模式保留作物受损概率。中断收割后，空垄可以再次播种。
        let affected: Vec<_> = self.farm_plots.iter().enumerate().filter_map(|(i, plot)| {
            (matches!(plot.state, FarmPlotState::Growing { .. } | FarmPlotState::Mature { .. } | FarmPlotState::Renewing { .. })
                && storm.touches(plot.world_center())).then_some(i)
        }).collect();
        for i in affected {
            if self.next_rand_f32() > 0.05 { continue; }
            self.clear_field_crop(i);
        }
    }
}
