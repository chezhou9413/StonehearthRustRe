use sh_assets::i18n as lang;
use super::*;

//按当前空余席位顺序过滤已选居民，剔除重复、超额和转职后不再匹配的成员。
fn sanitize_crew(world: &GameWorld, owner: u8, mission: sh_sim::ClanDispatch, saved: Vec<u32>) -> Vec<u32> {
    let slots = mission.slots(world, owner);
    let mut valid = Vec::with_capacity(saved.len().min(slots));
    for id in saved {
        if valid.len() >= slots || valid.contains(&id) {
            continue;
        }
        if world.clan_roster(owner, mission, &valid).iter().any(|c| c.id == id) {
            valid.push(id);
        }
    }
    valid
}

//派遣面板保留 565×550 画布、职业图标和底部确认区。
pub(super) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, quest: &sh_sim::ActiveQuest, mission: sh_sim::ClanDispatch, actions: &mut UiActions)
{
    let owner = quest.owner;
    let key = Id::new(("dispatch_selection", world.world_seed, quest.id, quest.tag.as_str()));
    let submit_key = Id::new(("quest_submit", owner, quest.id));
    let pending = submit_pending(ctx, submit_key, world);
    let saved: Vec<u32> = ctx.data(|d| d.get_temp(key)).unwrap_or_default();
    let mut crew = sanitize_crew(world, owner, mission, saved);
    let slots = mission.slots(world, owner);
    let mut clear_selection = false;
    fitted_area(ctx, "clan_dispatch_window", Vec2::new(565.0, 550.0), WindowPosition::Centered, |ui, rect| {
        paint_gui_window(ui.painter(), ctx, tex, assets, rect, 1.0);
        let title = Rect::from_min_size(rect.min + Vec2::new(14.0, 8.0), Vec2::new(537.0, 40.0));
        let close = Rect::from_min_size(rect.right_top() + Vec2::new(-42.0, 12.0), Vec2::splat(26.0));
        paint_quest_title(ui.painter(), ctx, tex, assets, title, close.left(), &lang::resolve_text(&quest.title), 26.0);
        if sh_close_button(ui, ctx, tex, assets, close) {
            state.active_quest_id = None;
            actions.extra_sfx.push(SfxKind::BulletinPageUp);
            return;
        }
        let header = Rect::from_min_size(rect.min + Vec2::new(32.0, 56.0), Vec2::new(501.0, 90.0));
        ui.push_id(("dispatch_header", quest.id), |ui| sh_scrolling_child(ui, header, |ui| {
            ui.label(RichText::new(&lang::resolve_text(&quest.description)).size(17.0));
            ui.label(RichText::new(&quest.reward.summary).size(15.0).color(Color32::from_rgb(255, 205, 91)));
        }));
        let list = Rect::from_min_size(rect.min + Vec2::new(20.0, 150.0), Vec2::new(525.0, 320.0));
        let bg = "stonehearth/ui/game/bulletin/bulletin_dialog/dispatch_quest_dialog/images/requirementBg.png";
        if let Some(icon) = tex.get_or_load_icon(ctx, assets, bg) {
            ui.painter().image(icon.id(), list, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), Color32::WHITE);
        }
        ui.push_id(("dispatch_roster", quest.id), |ui| sh_scrolling_child(ui, list.shrink2(Vec2::new(16.0, 10.0)), |ui| {
            let roster = world.clan_roster(owner, mission, &crew);
            if roster.is_empty() {
                ui.label(RichText::new(lang::tr("ui.quest_dialogs.suitable_candidate_turning_off_window")).color(Color32::LIGHT_YELLOW));
            }
            for c in roster {
                let chosen = crew.contains(&c.id);
                ui.push_id(c.id, |ui| {
                    ui.horizontal(|ui| {
                        if let Some(icon) = tex.get_or_load_icon(ctx, assets, world.job_icon(c)) {
                            ui_icon_contain(ui, &icon, Vec2::splat(40.0));
                        }
                        let btn_w = 104.0;
                        let label_w = (ui.available_width() - btn_w - ui.spacing().item_spacing.x).max(80.0);
                        let label = format!("{} · {}  Lv.{}", c.name, world.job_label(c), c.job_level);
                        ui.add_sized(Vec2::new(label_w, 40.0), egui::Label::new(RichText::new(&label)
                            .color(if chosen { Color32::LIGHT_GREEN } else { Color32::WHITE })).truncate())
                            .on_hover_text(label);
                        let can_pick = !pending && (chosen || crew.len() < slots);
                        let text = if chosen { lang::tr("ui.quest_dialogs.unselect") } else { lang::tr("ui.quest_dialogs.selection") };
                        let toggle = ui.add_enabled_ui(can_pick, |ui| {
                            skin_button(ui, tex, assets, text, Vec2::new(btn_w, 34.0), chosen)
                        }).inner;
                        if toggle.clicked() {
                            if chosen {
                                crew.retain(|&id| id != c.id);
                            } else if crew.len() < slots
                                && world.clan_roster(owner, mission, &crew).iter().any(|cand| cand.id == c.id)
                            {
                                crew.push(c.id);
                            }
                            actions.small_click = true;
                        }
                    });
                });
            }
        }));
        let foot = Rect::from_min_size(rect.min + Vec2::new(20.0, 496.0), Vec2::new(525.0, 44.0));
        sh_clipped_child(ui, foot, |ui| {
            let mut handled = false;
            ui.horizontal(|ui| {
                ui.label(lang::trf("ui.quest_dialogs.selected", &[format_args!("{}", crew.len()), format_args!("{}", slots)]));
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if quest.can_abandon {
                        let can_abort = !pending && !handled;
                        let abort = ui.add_enabled_ui(can_abort, |ui| icon_skin_button(
                            ui, tex, assets, "stonehearth/ui/common/images/cross.png",
                            lang::tr("ui.quest_dialogs.give_up_commission"), Vec2::new(140.0, 40.0), false,
                        )).inner;
                        if abort.clicked() {
                            mark_submitted(ctx, submit_key, world);
                            actions.player_commands.push(PlayerCommand::AbandonQuest { quest_id: quest.id });
                            state.active_quest_id = None;
                            actions.clicked_ui = true;
                            clear_selection = true;
                            handled = true;
                        }
                    }
                    let can_dispatch = !pending && !handled && world.valid_clan_crew(owner, mission, &crew);
                    let confirm = ui.add_enabled_ui(can_dispatch, |ui| icon_skin_button(
                        ui, tex, assets, "stonehearth/ui/common/images/checkmark.png",
                        lang::tr("ui.quest_dialogs.confirmed"), Vec2::new(148.0, 40.0), true,
                    )).inner;
                    if confirm.clicked() {
                        mark_submitted(ctx, submit_key, world);
                        actions.player_commands.push(PlayerCommand::DispatchAmberstone { quest_id: quest.id, citizen_ids: crew.clone() });
                        state.active_quest_id = None;
                        actions.clicked_ui = true;
                        actions.extra_sfx.push(SfxKind::UiFocus);
                        clear_selection = true;
                    }
                });
            });
        });
    });
    if clear_selection {
        crew.clear();
    }
    ctx.data_mut(|d| d.insert_temp(key, crew));
}
