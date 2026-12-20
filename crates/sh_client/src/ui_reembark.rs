use sh_assets::i18n as lang;
mod panes;

use std::collections::BTreeMap;

use crate::audio::SfxKind;
use crate::ui::UiActions;
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, WindowPosition, game_window, skin_button_variant};
use crate::ui_hud::skin;
use egui::{Align2, Color32, Context, Rect, Ui, vec2};
use sh_assets::{AssetDatabase, i18n::t};
use sh_sim::reembark::{CARGO_LIMIT, CREW_LIMIT, can_depart, crew_supplies, departure_town};
use sh_sim::storage::ItemQuality;
use sh_sim::{EmbarkConfig, GameWorld, PlayerCommand, ReEmbarkCrew, ReEmbarkItem};

type Cargo = (String, ItemQuality);

//选中的行与真正移入队伍的人和货分开记录，左右两栏分别记住高亮项。
#[derive(Default)]
pub struct CrewPicker {
    pub crews: Vec<Result<ReEmbarkCrew, String>>,
    pub citizens: Vec<u32>,
    pub open: bool,
    pub submitting: bool,
    items: BTreeMap<Cargo, u32>,
    stock: BTreeMap<Cargo, u32>,
    selected_people: [Option<u32>; 2],
    selected_goods: [Option<Cargo>; 2],
    stock_revision: Option<(u64, u64, u8)>,
    notice: Option<String>,
    invite: Option<(u32, u8, u32)>,
}

//读取远征对话框文案。
fn label(key: &str) -> String {
    t(&format!("stonehearth.ui.game.bulletin.reembarkation.{key}"))
}

impl CrewPicker {
    //清空当前邀请的草稿与校验状态，已保存的其他队伍不受影响。
    fn clear_draft(&mut self) {
        self.citizens.clear();
        self.items.clear();
        self.selected_people = [None, None];
        self.selected_goods = [None, None];
        self.stock_revision = None;
        self.notice = None;
        self.submitting = false;
        self.invite = None;
    }

    //打开装载选择窗口，保留当前邀请的已选内容与提交状态。
    pub fn begin(&mut self) {
        self.open = true;
    }

    //只发送已装入的货物，每种品质单独一行。
    pub fn cargo(&self) -> Vec<ReEmbarkItem> {
        self.items.iter().map(|((key, quality), &count)| ReEmbarkItem {
            key: key.clone(), quality: *quality, count,
        }).collect()
    }

    //库存变化时只减去无法保留的数量，并记录变动提醒。
    fn update_stock(&mut self, world: &GameWorld, owner: u8) {
        let revision = (world.tick_count, world.rev_world_state, owner);
        if self.stock_revision == Some(revision) { return; }
        self.stock_revision = Some(revision);
        self.stock = crew_supplies(world, owner);
        let mut trimmed = 0u32;
        self.items.retain(|key, count| {
            let max_count = self.stock.get(key).copied().unwrap_or(0);
            if *count > max_count {
                trimmed += *count - max_count;
                *count = max_count;
            }
            *count > 0
        });
        if trimmed > 0 {
            self.notice = Some(lang::trf("ui.reembark.change_available_inventory_removed_expeditionary", &[format_args!("{trimmed}")]));
        }
        self.sync_goods_selection();
    }

    //按当前库存与已装入数量校准物资高亮项，避免残留已归零格子。
    fn sync_goods_selection(&mut self) {
        self.selected_goods[0] = self.selected_goods[0].take().filter(|k| {
            self.stock.get(k).copied().unwrap_or(0) > self.items.get(k).copied().unwrap_or(0)
        });
        self.selected_goods[1] = self.selected_goods[1].take().filter(|k| {
            self.items.get(k).copied().unwrap_or(0) > 0
        });
    }

    //保留窗口尺寸，缩放和标题拖动由通用窗口处理。
    pub fn draw(
        &mut self, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, owner: u8,
        feedback: Option<&str>, actions: &mut UiActions,
    ) {
        if !self.open { return; }
        let Some(b) = world.reembark_notice(owner).filter(|b| b.portrait_path.is_none()) else {
            self.clear_draft();
            self.open = false;
            return;
        };
        let invite = (world.world_seed, owner, b.id);
        if self.invite != Some(invite) {
            self.clear_draft();
            self.invite = Some(invite);
        }
        self.update_stock(world, owner);
        let eligible: Vec<_> = world.citizens.iter().filter(|c| can_depart(world, owner, c)).collect();
        let before = self.citizens.len();
        self.citizens.retain(|id| eligible.iter().any(|c| c.id == *id));
        if self.citizens.len() < before {
            self.notice = Some(lang::trf("ui.reembark.yes_one_leave_they_ve", &[format_args!("{}", before - self.citizens.len())]));
        }
        for (side, selected) in self.selected_people.iter_mut().enumerate() {
            *selected = selected.filter(|id| eligible.iter().any(|c| c.id == *id) && self.citizens.contains(id) == (side == 1));
        }
        let mut open = true;
        let mut close = false;
        game_window(ctx, tex, assets, "stonehearth_reembark", label("title"), vec2(1200.0, 850.0),
            WindowPosition::CenteredDrag, &mut open, |ui, tex| {
                if self.submitting { ui.disable(); }
                let area = ui.available_rect_before_wrap();
                let row = |top: f32, height: f32| Rect::from_min_size(
                    area.min + vec2(4.0, top), vec2(area.width() - 8.0, height));
                //先固定提示和按钮，再让两块列表分配剩余高度。
                let footer = area.height() - 58.0;
                let hint = footer - 54.0;
                let people_h = ((hint - 62.0) * 0.41).round();
                skin::fitted_caption(ui, row(0.0, 38.0), Align2::CENTER_CENTER, &label("prompt"), 20.0, 14.0, Color32::WHITE);
                self.people_pane(ui, tex, assets, world, &eligible, CREW_LIMIT, row(44.0, people_h), actions);
                self.goods_pane(ui, tex, assets, world, owner, row(56.0 + people_h, hint - 62.0 - people_h), actions);
                let blocker = departure_town(world, owner).err().or_else(|| {
                    if eligible.is_empty() { Some(lang::tr("ui.reembark.i_t_leave_now").to_owned()) }
                    else if self.citizens.is_empty() { Some(lang::tr("ui.reembark.select_least_one_resident_left").to_owned()) }
                    else { None }
                });
                let ready = lang::trf("ui.reembark.selected_famous_resident_loaded_material", &[format_args!("{}", self.citizens.len()),
                    format_args!("{CREW_LIMIT}"),
                    format_args!("{}", self.items.values().sum::<u32>()),
                    format_args!("{CARGO_LIMIT}")]);
                let problem = feedback.or(blocker.as_deref());
                let message = if self.submitting { lang::tr("ui.reembark.saving_expeditions") }
                    else { problem.or(self.notice.as_deref()).unwrap_or(&ready) };
                let color = if problem.is_some() { Color32::LIGHT_RED } else { Color32::from_rgb(255, 208, 73) };
                skin::fitted_caption(ui, row(hint, 24.0), Align2::CENTER_CENTER, message, 17.0, 13.0, color);
                skin::fitted_caption(ui, row(hint + 24.0, 21.0), Align2::CENTER_CENTER,
                    lang::tr("ui.reembark.will_receive_invitation_expedition_city"),
                    15.0, 12.0, Color32::WHITE);

                let width = ((area.width() - 28.0) / 3.0).min(196.0);
                let start = (area.width() - 8.0 - width * 3.0 - 20.0) * 0.5;
                let mut button = |index: usize, key: &str, style, reason: Option<&str>, tip: &str| {
                    let pos = row(footer, 48.0).min + vec2(start + index as f32 * (width + 10.0), 0.0);
                    let mut clicked = false;
                    skin::region(ui, Rect::from_min_size(pos, vec2(width, 48.0)), |ui| {
                        let response = ui.add_enabled_ui(reason.is_none(), |ui| {
                            skin_button_variant(ui, tex, assets, &label(key), vec2(width, 48.0), style)
                        }).inner;
                        crate::ui_game_skin::hover_sound(&response, actions);
                        clicked = response.clicked();
                        response.on_hover_text(tip).on_disabled_hover_text(reason.unwrap_or(lang::tr("ui.reembark.saving_expeditions")));
                    });
                    clicked
                };
                let confirm = button(0, "confirm", SkinButtonStyle::Green, blocker.as_deref(), &ready);
                close = button(1, "dismiss", SkinButtonStyle::Metal, None, lang::tr("ui.reembark.we_re_closing_while_we"));
                let reject = button(2, "reject", SkinButtonStyle::Red, None, lang::tr("ui.reembark.i_m_going_accept_invitation"));
                if confirm {
                    self.submitting = true;
                    actions.export_reembark = true;
                }
                if reject {
                    actions.player_commands.push(PlayerCommand::ResolveBulletin { bulletin_id: b.id, choice_idx: 0 });
                    self.clear_draft();
                    close = true;
                }
            });
        if !open || close {
            self.open = false;
            actions.extra_sfx.push(SfxKind::BulletinPageUp);
        }
    }

    //把选中的存档队伍附到当前开局配置。
    pub fn select(&self, ui: &mut Ui, embark: &mut EmbarkConfig) {
        if self.crews.is_empty() {
            return;
        }
        let name = embark
            .reembark_crew
            .as_ref()
            .map_or(lang::tr("ui.reembark.expeditions"), |c| c.origin_town.as_str());
        let width = ui.available_width();
        egui::ComboBox::from_id_salt("embark_crew")
            .width(width)
            .truncate()
            .selected_text(name)
            .show_ui(ui, |ui| {
                ui.set_max_width(width);
                ui.style_mut().wrap_mode = Some(egui::TextWrapMode::Wrap);
                if ui
                    .selectable_label(embark.reembark_crew.is_none(), lang::tr("ui.reembark.expeditions"))
                    .clicked()
                {
                    embark.reembark_crew = None;
                }
                for row in &self.crews {
                    let crew = match row {
                        Ok(crew) => crew,
                        Err(reason) => {
                            ui.colored_label(Color32::LIGHT_RED, lang::trf("ui.reembark.now", &[format_args!("{reason}")]));
                            continue;
                        }
                    };
                    let chosen = embark.reembark_crew.as_ref().is_some_and(|c| c.id == crew.id);
                    let names = crew
                        .citizens
                        .iter()
                        .map(|c| c.name.as_str())
                        .collect::<Vec<_>>()
                        .join(lang::tr("ui.common.list_separator"));
                    let count: u32 = crew.items.iter().map(|i| i.count).sum();
                    if ui
                        .selectable_label(chosen, lang::trf("ui.reembark.material_item_recipe_crops", &[format_args!("{}", crew.origin_town),
                            format_args!("{names}"),
                            format_args!("{count}"),
                            format_args!("{}", crew.unlocked_recipes.len()),
                            format_args!("{}", crew.unlocked_crops.len())]))
                        .clicked()
                    {
                        embark.reembark_crew = Some(crew.clone());
                    }
                }
            });
    }
}
