use std::collections::HashMap;

use egui::{Align2, Color32, Context, Id, LayerId, Order, Pos2, Rect, Vec2};
use glam::{IVec2, IVec3};
use sh_assets::AssetDatabase;
use sh_sim::GameWorld;

use crate::map_marks::{MapMarks, Paint};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::control_font;

mod survey;

//热图共用鼠标命中、地格绘制和悬浮信息。
#[derive(Clone, Copy, PartialEq, Default)]
pub enum Layer {
    #[default]
    Appeal,
    Ore,
    Wilderness,
}

//鼠标周围真实摆放的物件及其各自的魅力值。
#[derive(Default)]
pub struct AppealProbe {
    pub layer: Layer,
    sampled: Layer,
    sources: Vec<(IVec3, f32)>,
    origin: Option<IVec3>,
    layout_sig: (u64, u64, u64, u64, u64, u64),
    value: f32,
    tiles: Vec<(IVec2, [u8; 4])>,
    highlights: HashMap<IVec3, [f32; 4]>,
}

impl AppealProbe {
    //只在鼠标格或世界物件布局版本号发生变化时重新采样整片地格，避免每帧全量扫描。
    pub fn update(&mut self, world: &GameWorld, origin: Option<IVec3>) {
        let Some(center) = origin else {
            self.origin = None;
            self.tiles.clear();
            self.highlights.clear();
            return;
        };
        let l = &world.spatial.layout;
        let animals = if self.layer == Layer::Wilderness { world.tick_count / 9 } else { 0 };
        let sig = (world.rev_world_state, l.nodes, l.items, l.furniture, l.plots, world.terrain.nav_revision.wrapping_add(animals));
        if self.layer != self.sampled {
            self.sampled = self.layer;
            self.origin = None;
            self.highlights.clear();
        }
        if self.origin == Some(center) && self.layout_sig == sig {
            return;
        }
        self.layout_sig = sig;
        if self.layer != Layer::Appeal {
            self.survey(world, center);
            return;
        }
        let standing = center + IVec3::Y * 2;
        let rules = &world.resources.mood_rules().appeal;
        let radius = rules.radius;
        let nearby = |cell: IVec3| {
            let delta = (cell - standing).abs();
            delta.x <= 2 * radius && delta.z <= 2 * radius && delta.y <= radius
        };
        let mut sources = Vec::new();
        let eye = standing.as_vec3() + glam::Vec3::new(0.5, 0.0, 0.5);
        world.visit_scenery_appeal(eye, 2 * radius, |pos, value| {
            let cell = pos.floor().as_ivec3();
            if nearby(cell) { sources.push((cell, value)); }
        });
        //同一种家具可以有不同品质，不能把第一件的分数缓存给其他实物。
        let plant_mult = world.town(world.viewer).plant_appeal_mult();
        for f in &world.furniture {
            if f.built && nearby(f.cell) && let Some(id) = world.resources.find(&f.uri) {
                let value = f.quality.placed_appeal(&world.resources, id, plant_mult);
                if value != 0.0 { sources.push((f.cell, value)); }
            }
        }
        //未部署的散货只保留负面影响，放入堆场也不会隐藏腐败物品。
        for item in &world.dropped_items {
            if !nearby(item.cell) { continue; }
            let base = world.resources.get(item.kind).meta.appeal;
            if base < 0.0 { sources.push((item.cell, item.quality.appeal(&world.resources, base))); }
        }
        if self.origin == Some(center) && self.sources == sources {
            return;
        }
        self.origin = Some(center);
        self.sources = sources;
        self.highlights.clear();
        for &(p, score) in &self.sources {
            if (p - standing).length_squared() <= radius * radius {
                let tint = if score > 60.0 {
                    [0.90, 0.65, 0.20, -1.0]
                } else if score > 0.0 {
                    [1.0, 0.55, 0.0, -1.0]
                } else if score > -10.0 {
                    [0.46, 0.49, 1.0, -1.0]
                } else {
                    [0.20, 0.20, 0.60, -1.0]
                };
                self.highlights.insert(p, tint);
            }
        }
        self.tiles.clear();
        for dz in -radius..=radius {
            for dx in -radius..=radius {
                if dx * dx + dz * dz > radius * radius {
                    continue;
                }
                let sample = standing + IVec3::new(dx, 0, dz);
                let rating = self
                    .sources
                    .iter()
                    .filter(|(p, _)| (*p - sample).length_squared() <= radius * radius)
                    .map(|(_, s)| s)
                    .sum::<f32>()
                    / rules.denominator;
                if dx == 0 && dz == 0 {
                    self.value = rating;
                }
                self.tiles
                    .push((IVec2::new(sample.x, sample.z), rules.level(rating).heatmap_color));
            }
        }
    }

    //采样覆盖图贴近鼠标命中的同一层地面。
    pub fn draw_tiles(&self, marks: &mut MapMarks) {
        let Some(origin) = self.origin else { return };
        for &(cell, [r, g, b, a]) in &self.tiles {
            marks.ground(
                cell,
                cell,
                origin.y as f32 + 1.02,
                0,
                Paint::new([r, g, b], a, 0, 0.0),
            );
        }
    }

    //贡献魅力的实体在热图灰阶背景上着正负分组色。
    pub fn tint(&self, cell: IVec3, normal: [f32; 4]) -> [f32; 4] {
        self.highlights.get(&cell).copied().unwrap_or(normal)
    }

    //魅力读数框只绘制，不占用世界中的鼠标命中区域。
    pub fn draw_readout(&self, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase) {
        if self.origin.is_none() {
            return;
        }
        let Some(cursor) = ctx.pointer_hover_pos() else {
            return;
        };
        let level = assets.vanilla.constants.mood.appeal.level(self.value);
        let (icon, label) = match (&assets.vanilla.constants.heatmaps, self.layer) {
            (Some((ore, _)), Layer::Ore) => (Self::level(&ore.levels, self.value).icon.trim_start_matches('/'), sh_assets::i18n::tr("ace_ore")),
            (Some((_, wild)), Layer::Wilderness) => (Self::level(&wild.levels, self.value).icon.trim_start_matches('/'), sh_assets::i18n::tr("ace_wild")),
            _ => (level.icon.as_str(), level.ui_label.as_str()),
        };
        let viewport = ctx.screen_rect();
        let size = egui::vec2(116.0, 82.0);
        let min = (cursor + egui::vec2(16.0 - size.x * 0.5, 50.0))
            .min(viewport.max - size)
            .max(viewport.min);
        let rect = Rect::from_min_size(min, size);
        let painter = ctx.layer_painter(LayerId::new(
            Order::Tooltip,
            Id::new("terrain_appeal_cursor"),
        ));
        painter.rect_filled(rect, 8.0, Color32::from_rgb(58, 52, 49));
        painter.rect_filled(rect.shrink(3.0), 6.0, Color32::from_gray(235));
        for (path, r) in [
            (
                icon.to_owned(),
                Rect::from_min_size(min + egui::vec2(8.0, 4.0), Vec2::splat(48.0)),
            ),
            (
                format!("{}/ear.png", super::widget::ART),
                Rect::from_min_size(min + egui::vec2(43.0, -8.5), egui::vec2(28.0, 11.0)),
            ),
        ] {
            if let Some(pic) = tex.get_or_load_icon(ctx, assets, &path) {
                painter.image(
                    pic.id(),
                    r,
                    Rect::from_min_size(Pos2::ZERO, Vec2::splat(1.0)),
                    Color32::WHITE,
                );
            }
        }
        let color = Color32::from_gray(84);
        painter.text(
            min + egui::vec2(82.0, 29.0),
            Align2::CENTER_CENTER,
            self.value.to_string(),
            control_font(18.0),
            color,
        );
        painter.text(
            min + egui::vec2(size.x * 0.5, 63.0),
            Align2::CENTER_CENTER,
            label,
            control_font(17.0),
            color,
        );
    }
}
