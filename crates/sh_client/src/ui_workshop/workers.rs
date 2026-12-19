use crate::ui::SelectedTarget;
use crate::ui_hud::skin;
use egui::{Align2, Color32, CursorIcon, Rect, Sense, Ui};
use sh_sim::{Citizen, ResolvedRecipe, storage::ItemQuality, work_supplies::CraftReadiness};

use super::{RecipeView, RequirementLink};

impl RecipeView<'_> {
    //复用等级栏查看本城实际工匠，按可达性和等级定位首位候选人。
    pub(super) fn worker_details(&self, ui: &mut Ui, rect: Rect, recipe: &ResolvedRecipe, ink: Color32)
        -> Option<RequirementLink>
    {
        let job = self.world.job_display_name(self.owner, recipe.job);
        let requirement = super::level_requirement(recipe.min_level);
        let label = if self.staff == 0 { format!("缺少{job}，{requirement}") }
            else { format!("{job} {requirement}　　本城 {} 人，最高 {} 级", self.staff, self.level) };
        let slot = Rect::from_min_max(rect.left_center(), rect.max);
        skin::fitted_caption(ui, slot, Align2::LEFT_CENTER, &label, 16.0, 12.0, ink);
        let response = ui.interact(slot, ui.id().with(("craft_workers", &recipe.id)), Sense::click());
        if !response.hovered() && !response.clicked() { return None; }
        let workers = self.sources.craft_workers(self.world, recipe);
        let Some(&(first, _)) = workers.first() else {
            response.on_hover_text(format!("在居民名册里委任一名{job}"));
            return None;
        };
        let clicked = response.clicked();
        response.on_hover_cursor(CursorIcon::PointingHand).on_hover_ui(|ui| {
            ui.strong(format!("{} · 新开一批", recipe.name));
            if self.world.workshops[self.job.index()].paused(self.owner) {
                ui.colored_label(Color32::LIGHT_RED, "工坊已暂停，恢复后才会派工");
            }
            let variable = recipe.produces.first().is_some_and(|&(id, _)| self.world.resources.get(id).meta.variable_quality);
            for &(c, readiness) in workers.iter().take(5) {
                ui.separator();
                self.worker_line(ui, recipe, c, readiness, variable);
            }
            if workers.len() > 5 { ui.weak(format!("另有 {} 人可在名册查看", workers.len() - 5)); }
            ui.weak(format!("点击定位{}。按当前状态估算，工时不含备料和送货。", first.name));
        });
        clicked.then_some(RequirementLink::Pickup(first.cell_pos(), Some(SelectedTarget::Citizen(first.id))))
    }

    //只预估第一件的经验。批次内升级时，后续成品按新等级另算。
    fn worker_line(&self, ui: &mut Ui, recipe: &ResolvedRecipe, c: &Citizen, state: CraftReadiness, variable: bool) {
        use CraftReadiness::*;
        let reason = match state {
            Ready if recipe.workshop_uri.is_none() => "无需工位，原料可取",
            Ready => "有空闲工位，原料可取",
            Preparing => "可达工位已有工匠备料",
            Busy => "可达工位已占用",
            NoSupply => "可领取原料不足一批",
            NoBench => "暂无可达工位",
            Disabled => "本职工作已停用",
            Incapacitated => "暂时无法工作",
            UnderLevel => "等级不足",
            Borrowed => "已借调到其他城镇",
            Departing => "准备远征",
        };
        let color = match state {
            Ready => Color32::LIGHT_GREEN,
            Preparing | Busy => Color32::GOLD,
            _ => Color32::LIGHT_RED,
        };
        ui.colored_label(color, format!("{}　{} 级　{reason}", c.name, c.job_level));
        if matches!(state, UnderLevel | Borrowed | Departing | Incapacitated) { return; }
        let world = self.world;
        let minutes = recipe.duration_for(c, world) * 60.0 / sh_sim::calendar::SIM_SECONDS_PER_HOUR;
        let xp = if world.job_can_level(c) {
            let gain = world.craft_item_experience(c, recipe);
            let level_up = c.job_xp + gain >= c.xp_to_next_level(&world.resources) as f32;
            format!("首件 +{gain:.1} 经验{}", if level_up { "，可升级" } else { "" })
        } else if world.job_definition(c.owner, c.job).is_some_and(|d| d.no_levels) {
            "该职业无等级".to_owned()
        } else { "已满级".to_owned() };
        ui.label(format!("新开一批需 {minutes:.1} 游戏分钟　{xp}"));
        if variable {
            let chances = world.craft_quality_chances(c, recipe.min_level, recipe.source_id);
            let tiers = chances.iter().enumerate().skip(1).filter(|(_, p)| **p > 0.0)
                .map(|(i, p)| format!("{} {:.1}%", ItemQuality::from_u8(i as u8 + 1).label(), p * 100.0))
                .collect::<Vec<_>>();
            if tiers.is_empty() { ui.weak("主产物仅有普通品质"); }
            else { ui.weak(format!("主产物　{}", tiers.join("　"))); }
        }
    }
}
