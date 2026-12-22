use crate::{expedition::Expedition, map::{AREA, Cell, Guard, H, W, distance, point}};
use sh_mod_api::SceneBox;

const COLORS: [[u8; 3]; 3] = [[65, 201, 232], [250, 180, 56], [122, 216, 120]];

//以脚下地格为中心构造模型，每个零件都返回同一格的拾取编号。
struct Tile<'a> {
    at: Cell,
    blocks: &'a mut Vec<SceneBox>,
}

impl Tile<'_> {
    //按地格内的局部坐标放置一个实体部件。
    fn part(&mut self, [x, y, z]: [f32; 3], size: [f32; 3], rgb: [u8; 3]) {
        let p = point(self.at);
        self.blocks.push(SceneBox {
            center: [p.x as f32 + x, y, p.z as f32 + z], size, rgb, id: u32::from(self.at) + 1,
        });
    }

    //岩壁做低矮剖面，保留视线，井口附近用木梁和青色灯标记。
    fn ground(&mut self, run: &Expedition) {
        let mine = &run.mine;
        let p = point(self.at);
        let hash = u32::from(self.at).wrapping_mul(2246822519) ^ mine.seed;
        let shade = ((hash >> 12) % 12) as u8;
        if mine.wall(self.at) {
            let height = 0.47 + shade as f32 * 0.016;
            self.part([0., height/2. - 0.19, 0.], [1., height + 0.38, 1.], [54, 56, 79]);
            self.part([0., height, 0.], [0.98, 0.11, 0.98], [70 + shade, 77 + shade, 100 + shade]);
            if (p.z == 0 || p.z == H as i32 - 1) && p.x % 5 == 2 {
                self.part([0., height + 0.21, 0.], [0.31, 0.35, 0.31], [78, 51, 45]);
                self.part([0., height + 0.44, 0.], [0.27, 0.20, 0.27], [255, 142, 32]);
                self.part([0., height + 0.57, 0.], [0.16, 0.16, 0.16], [255, 233, 111]);
            }
            return;
        }
        let color = if distance(self.at, mine.exit) <= 2 { [60, 125+shade, 134+shade] }
            else if mine.vault.is_some_and(|v| distance(self.at, v) <= 2) { [153+shade, 105, 77] }
            else { [103+shade, 100+shade, 113+shade] };
        self.part([0., -0.19, 0.], [0.98, 0.38, 0.98], color);
        if self.at == mine.exit {
            for x in [-0.36, 0.36] {
                self.part([x, 0.46, 0.], [0.15, 0.92, 0.24], [84, 53, 40]);
            }
            self.part([0., 0.96, 0.], [1., 0.16, 0.26], [206, 143, 70]);
            self.part([0., 0.52, 0.], [0.54, 0.72, 0.09], [87, 239, 229]);
            self.part([0., 0.04, 0.33], [0.8, 0.08, 0.21], [141, 253, 246]);
        } else if mine.vault == Some(self.at) {
            self.part([0., 0.28, 0.], [0.78, 0.53, 0.59], [130, 53, 36]);
            self.part([0., 0.61, 0.], [0.78, 0.15, 0.61], [187, 87, 39]);
            for x in [-0.25, 0.25] {
                self.part([x, 0.35, 0.], [0.09, 0.7, 0.64], [255, 195, 60]);
            }
            self.part([0., 0.48, 0.34], [0.17, 0.21, 0.09], [255, 220, 113]);
        } else if mine.solid(self.at) && !mine.guards.iter().any(|g| g.at == self.at && g.hp > 0) {
            let copper = mine.copper.contains(&self.at);
            let ore = if copper { [243, 121, 59] } else { [161, 202, 239] };
            self.part([0., 0.18, 0.], [0.86, 0.36, 0.85], [61, 62, 80]);
            self.part([-0.17, 0.4, 0.09], [0.33, 0.34, 0.38], ore);
            self.part([0.12, 0.49, -0.16], [0.28, 0.46, 0.31], ore);
            self.part([0.28, 0.33, 0.24], [0.2, 0.21, 0.22], ore);
        }
    }

    //生命条浮在单位上方，与模型一并参与深度测试。
    fn health(&mut self, y: f32, fraction: f32, color: [u8; 3]) {
        self.part([0., y, 0.], [0.82, 0.04, 0.17], [34, 24, 38]);
        self.part([(fraction - 1.) * 0.38, y + 0.03, 0.], [0.76 * fraction, 0.035, 0.105], color);
    }

    //队员依靠披风、头发和手持武器区分。倒下时只留下红色救援标记。
    fn traveler(&mut self, run: &Expedition, i: usize, active: bool) {
        let unit = &run.team[i];
        if unit.hp == 0 {
            self.part([0., 0.06, 0.], [0.66, 0.10, 0.22], [241, 78, 72]);
            self.part([0., 0.07, 0.], [0.22, 0.11, 0.66], [241, 78, 72]);
            return;
        }
        let color = COLORS[i];
        self.part([0., 0.036, 0.], [0.86, 0.065, 0.86], if active { color } else { [54, 51, 73] });
        self.part([0., 0.17, 0.], [0.41, 0.24, 0.31], [52, 44, 57]);
        self.part([0., 0.51, 0.], [0.56, 0.47, 0.34], color);
        self.part([0., 0.85, 0.], [0.54, 0.49, 0.48], [255, 194, 138]);
        let hair = [[107,58,44], [218,139,47], [53,39,53]][i];
        self.part([0., 1.10, -0.04], [0.59, 0.17, 0.53], hair);
        for x in [-0.13, 0.13] {
            self.part([x, 0.91, 0.246], [0.07, 0.11, 0.035], [34, 26, 40]);
        }
        self.part([0.39, 0.48, 0.03], [0.13, 0.19, 0.16], [236, 165, 110]);
        if unit.range > 1 {
            self.part([0.42, 0.59, 0.13], [0.08, 0.83, 0.11], [193, 114, 53]);
        } else if !unit.weapon.is_empty() {
            self.part([0.42, 0.87, 0.1], [0.1, 0.61, 0.13], [218, 240, 255]);
            self.part([0.42, 0.60, 0.1], [0.3, 0.1, 0.18], [248, 194, 64]);
        }
        self.health(1.42, unit.hp as f32 / unit.max as f32, color);
    }

    //守门人有金色双角，巡卫警觉后眼睛变为亮红。
    fn guard(&mut self, g: &Guard) {
        self.part([0., 0.046, 0.], [0.8, 0.09, 0.8], [120, 46, 54]);
        self.part([0., 0.32, 0.], [0.61, 0.49, 0.48], [96, 45, 65]);
        self.part([0., 0.70, 0.], [0.68, 0.53, 0.59], [182, 61, 63]);
        for x in [-0.22, 0.22] {
            self.part([x, 1.01, -0.09], [0.17, if g.boss { 0.48 } else { 0.21 }, 0.21],
                if g.boss { [255, 190, 52] } else { [218, 193, 148] });
            self.part([x * 0.72, 0.8, 0.3], [0.135, 0.085, 0.08],
                if g.alert { [255, 73, 21] } else { [255, 218, 114] });
        }
        self.health(1.42, g.hp as f32 / Guard::health(g.boss) as f32, [251, 78, 62]);
    }
}

//投影与交互共享格子布局。相机焦点始终在可玩层中央。
pub const FOCUS: [f32; 3] = [(W/2) as f32, 0.36, (H/2) as f32];

//仅在远征进度或当前分队改变时构建实例。
pub fn blocks(run: &Expedition, actor: usize) -> Vec<SceneBox> {
    let mut blocks = Vec::with_capacity(500);
    for at in 0..AREA as Cell { Tile { at, blocks: &mut blocks }.ground(run); }
    for g in run.mine.guards.iter().filter(|g| g.hp > 0) {
        Tile { at: g.at, blocks: &mut blocks }.guard(g);
    }
    for (i, h) in run.team.iter().enumerate() {
        Tile { at: h.at, blocks: &mut blocks }.traveler(run, i, actor == 0 || actor == i+1);
    }
    blocks
}
