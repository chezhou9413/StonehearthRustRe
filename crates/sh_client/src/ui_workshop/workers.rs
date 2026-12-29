use sh_assets::i18n as lang;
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
        let label = if self.staff == 0 { lang::trf("ui.workshop.missing_3", &[format_args!("{job}"), format_args!("{requirement}")]) }
            else { lang::trf("ui.workshop.city_people_highest_levels_2", &[format_args!("{job}"),
                            format_args!("{requirement}"),
                            format_args!("{}", self.staff),
                            format_args!("{}", self.level)]) };
        let slot = Rect::from_min_max(rect.left_center(), rect.max);
        skin::fitted_caption(ui, slot, Align2::LEFT_CENTER, &label, 16.0, 12.0, ink);
        let response = ui.interact(slot, ui.id().with(("craft_workers", &recipe.id)), Sense::click());
        if !response.hovered() && !response.clicked() { return None; }
        let workers = self.sources.craft_workers(self.world, recipe);
        let Some(&(first, _)) = workers.first() else {
            response.on_hover_text(lang::trf("ui.workshop.one_names_list_hearthlings", &[format_args!("{job}")]));
            return None;
        };
        let clicked = response.clicked();
        response.on_hover_cursor(CursorIcon::PointingHand).on_hover_ui(|ui| {
            ui.strong(lang::trf("ui.workshop.new_batch", &[format_args!("{}", recipe.name)]));
            if self.world.workshops[self.job.index()].paused(self.owner) {
                ui.colored_label(Color32::LIGHT_RED, lang::tr("ui.workshop.workshop_suspended_we_will_send"));
            }
            let variable = self.world.resources.get(recipe.primary_item()).meta.variable_quality;
            for &(c, readiness) in workers.iter().take(5) {
                ui.separator();
                self.worker_line(ui, recipe, c, readiness, variable);
            }
            if workers.len() > 5 { ui.weak(lang::trf("ui.workshop.s_more_s_roster", &[format_args!("{}", workers.len() - 5)])); }
            ui.weak(lang::trf("ui.workshop.click_locate_based_current_status", &[format_args!("{}", first.name)]));
        });
        clicked.then_some(RequirementLink::Worker(first.id))
    }

    //只预估第一件的经验。批次内升级时，后续成品按新等级另算。
    fn worker_line(&self, ui: &mut Ui, recipe: &ResolvedRecipe, c: &Citizen, state: CraftReadiness, variable: bool) {
        use CraftReadiness::*;
        let reason = match state {
            Ready if recipe.workshop_uri.is_none() => lang::tr("ui.workshop.s_necessary_s_good_raw"),
            Ready => lang::tr("ui.workshop.s_good_have_spare_space"),
            Preparing => lang::tr("ui.workshop.s_supply_craftsmen_point_where"),
            Busy => lang::tr("ui.workshop.workspace_occupied"),
            NoSupply => lang::tr("ui.workshop.less_than_batch_raw_materials"),
            NoFuel => lang::tr("ui.hud.fuel_shortage"),
            NoBench => lang::tr("ui.workshop.i_t_get_job"),
            Disabled => lang::tr("ui.workshop.job_disabled"),
            Incapacitated => lang::tr("ui.workshop.i_t_work_now"),
            UnderLevel => lang::tr("ui.workshop.level_too_low"),
            OtherCategory => lang::tr("ui.workshop.other_category"),
            Borrowed => lang::tr("ui.workshop.seconded_other_towns"),
            Departing => lang::tr("ui.workshop.prepare_expedition"),
        };
        let color = match state {
            Ready => Color32::LIGHT_GREEN,
            Preparing | Busy => Color32::GOLD,
            _ => Color32::LIGHT_RED,
        };
        ui.colored_label(color, lang::trf("ui.workshop.levels", &[format_args!("{}", c.name), format_args!("{}", c.job_level), format_args!("{reason}")]));
        if matches!(state, UnderLevel | Borrowed | Departing | Incapacitated) { return; }
        let world = self.world;
        let minutes = recipe.duration_at(c, world, self.station_id) * 60.0 / sh_sim::calendar::SIM_SECONDS_PER_HOUR;
        let xp = if world.job_can_level(c) {
            let gain = world.craft_item_experience(c, recipe);
            let level_up = c.job_xp + gain >= c.xp_to_next_level(&world.resources) as f32;
            lang::trf("ui.workshop.first_experience", &[format_args!("{gain:.1}"),
                        format_args!("{}", if level_up { lang::tr("ui.workshop.upgraded") } else { "" })])
        } else if world.job_definition(c.owner, c.job).is_some_and(|d| d.no_levels) {
            lang::tr("ui.workshop.rank_profession").to_owned()
        } else { lang::tr("ui.workshop.full").to_owned() };
        ui.label(lang::trf("ui.workshop.new_needs_game_minutes", &[format_args!("{minutes:.1}"), format_args!("{xp}")]));
        if variable {
            let chances = world.craft_quality_chances(c, recipe.min_level, Some(recipe.source_id));
            let tiers = chances.iter().enumerate().skip(1).filter(|(_, p)| **p > 0.0)
                .map(|(i, p)| format!("{} {:.1}%", ItemQuality::from_u8(i as u8 + 1).label(), p * 100.0))
                .collect::<Vec<_>>();
            if tiers.is_empty() { ui.weak(lang::tr("ui.workshop.main_product_ordinary_quality")); }
            else { ui.weak(lang::trf("ui.workshop.main_product", &[format_args!("{}", tiers.join("　"))])); }
        }
    }
}
