use glam::Vec3;
use serde::{Deserialize, Serialize};
use crate::{GameWorld, MonsterKind, VoxelWorld, buffs::BuffKind};
use super::HOUR;

//中央两个波头分列中线左右，各距中线五格。
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct StormWave {
    pub fronts: [Option<Vec3>; 26],
    spent: u32,
    pub direction: f32,
    origin: Vec3,
    next: f32,
}

impl StormWave {
    //波头从地图边缘朝旗帜平推，两翼向后弯曲。
    fn new(boss: Vec3, depth: i32, now: f32) -> Self {
        let north = boss.z < 0.0;
        Self {
            fronts: [None; 26], spent: 0, direction: if north { 1.0 } else { -1.0 },
            origin: Vec3::new(boss.x, 0.0, if north { 0.0 } else { depth as f32 }), next: now,
        }
    }

    //每三十游戏秒前进 1.6 格，下降最多 0.4 格。墙壁会截断波头，其他波头继续推进。
    fn advance(&mut self, terrain: &VoxelWorld) {
        for (i, front) in self.fronts.iter_mut().enumerate() {
            let bit = 1 << i;
            if self.spent & bit != 0 { continue; }
            let offset = i as f32 - 12.5;
            let angle = (offset * 2.0).to_radians();
            let x = self.origin.x + angle.cos() * 10.0 * offset;
            let z = self.origin.z - angle.sin() * 10.0 * offset * self.direction;
            let (cx, cz) = (x.floor() as i32, z.floor() as i32);
            if cx < 0 || cx >= terrain.size_x() || (cz < 0 && self.direction < 0.0)
                || (cz >= terrain.size_z() && self.direction > 0.0) {
                self.spent |= bit;
                *front = None;
                continue;
            }
            if cz < 0 || cz >= terrain.size_z() { continue; }
            if let Some(old) = *front {
                let next = Vec3::new(x, old.y, z);
                let start = old + Vec3::Y * 0.05;
                if terrain.is_blocked(cx, old.y.floor() as i32, cz)
                    || !terrain.has_line_of_sight(start, next + Vec3::Y * 0.05) {
                    //只允许在空的竖向通道内抬升，不穿过实体。
                    let climb = (0..=25).take_while(|h| !terrain.is_blocked(cx, old.y.floor() as i32 + h, cz)).last();
                    *front = climb.map(|h| next + Vec3::Y * h as f32);
                    if front.is_none() { self.spent |= bit; }
                } else {
                    let down = next - Vec3::Y * 0.4;
                    *front = Some(if terrain.is_blocked(cx, down.y.floor() as i32, cz) { next } else { down });
                }
            } else if let Some(y) = terrain.surface_y(cx, cz) {
                *front = Some(Vec3::new(x, (y + 1) as f32, z));
            }
        }
        self.origin.z += 1.6 * self.direction;
        self.next += HOUR / 120.0;
    }

    //伤害区在波头后方六格，命中前检查从波面到单位的视线。
    fn touches(&self, terrain: &VoxelWorld, pos: Vec3) -> bool {
        self.fronts.iter().flatten().any(|p| {
            let center = *p - Vec3::Z * (self.direction * 6.0);
            let d = (pos - center).abs();
            d.x <= 5.0 && d.z <= 1.6 && d.y <= 1.0
                && terrain.has_line_of_sight(center + Vec3::Y * 2.0, pos + Vec3::Y * 0.1)
        })
    }
}

impl GameWorld {
    //第一次浪潮跟随笑声出现，之后每二十四至三十二小时再来一波。
    pub(super) fn step_storm_wave(&mut self) {
        if self.sim_time >= self.campaigns.titan.next_wave {
            let Some(m) = self.hostiles.iter().find(|m| m.kind == MonsterKind::TitanGary && m.hp > 0.0) else { return };
            let wave = StormWave::new(m.pos.into(), self.terrain.size_z(), self.sim_time);
            let pos = Vec3::new(wave.origin.x, self.campaigns.titan.anchor.y, wave.origin.z + wave.direction * 8.0);
            self.campaigns.titan.wave = Some(wave);
            self.campaigns.titan.next_wave = self.sim_time + HOUR * (24.0 + self.next_rand_f32() * 8.0);
            self.titan_alert(None, "i18n(sim.campaigns_titan.tide_corruption_coming)".into(),
                "i18n(sim.campaigns_titan.waves_approaching_towns_let_hearthlings)".into(), pos);
        }
        let Some(wave) = &mut self.campaigns.titan.wave else { return };
        let mut hits = Vec::new();
        while self.sim_time >= wave.next {
            wave.advance(&self.terrain);
            if wave.spent == (1 << 26) - 1 {
                self.campaigns.titan.wave = None;
                break;
            }
            for (i, c) in self.citizens.iter_mut().enumerate() {
                if c.is_incapacitated() || !wave.touches(&self.terrain, c.pos) { continue; }
                if !c.buffs.has(BuffKind::TitanWave) && c.guts >= self.resources.max_guts() {
                    let before = c.hp;
                    c.hp = (c.hp - 0.5 * c.max_hp).max(1.0);
                    hits.push((i, before - c.hp));
                }
                c.buffs.apply(BuffKind::TitanWave, HOUR * 2.0, 0);
            }
            for m in &mut self.hostiles {
                if m.kind == MonsterKind::TitanGary || m.kind.is_titan_minion() || m.hp <= 0.0
                    || !wave.touches(&self.terrain, m.pos.into()) { continue; }
                if !m.buffs.has(BuffKind::TitanWave) {
                    m.hp = (m.hp - 0.5 * m.max_hp).max(1.0);
                }
                m.buffs.apply(BuffKind::TitanWave, HOUR * 2.0, 0);
            }
        }
        for (i, loss) in hits { self.warn_if_critical(i, loss); }
    }
}
