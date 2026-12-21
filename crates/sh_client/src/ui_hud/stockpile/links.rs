use super::{ContainerStorage, GameWorld, PlacedFurniture, SkinButtonStyle, UiActions, UiTextures, skin, skin_button_variant};
use egui::{Align2, Color32, Rect, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::{AssetDatabase, i18n as lang};
use std::collections::BTreeSet;

//地图和列表共用一份待确认名单，关闭窗口或切换页签时放弃本次勾选。
pub(crate) struct StorageLinks {
    pub(crate) anchor: u32,
    pub(crate) chosen: BTreeSet<u32>,
}

impl StorageLinks {
    //编辑已有链接时从当前组开始。
    pub(super) fn new(world: &GameWorld, f: &PlacedFurniture, st: &ContainerStorage) -> Self {
        Self { anchor: f.id, chosen: world.storage_members(f, st).map(|(member, _)| member.id).collect() }
    }

    //其他组的箱子需要先退出原组，不能被全选操作带走。
    fn candidate(&self, world: &GameWorld, f: &PlacedFurniture, group: Option<u32>) -> bool {
        f.id != self.anchor && world.linkable_cabinet(world.viewer, f)
            && f.storage.as_ref().unwrap().link_group.is_none_or(|g| Some(g) == group)
    }

    //反复点击同一只箱子可以取消勾选，来源箱始终保留。
    fn toggle(&mut self, id: u32) {
        if !self.chosen.remove(&id) { self.chosen.insert(id); }
    }

    //地图点选和列表使用同一组候选条件。
    pub(crate) fn toggle_map(&mut self, world: &GameWorld, id: u32) -> bool {
        let group = world.furniture.iter().find(|f| f.id == self.anchor).and_then(|f| f.storage.as_ref())
            .and_then(|st| st.link_group);
        if !world.furniture.iter().any(|f| f.id == id && self.candidate(world, f, group)) { return false; }
        self.toggle(id);
        true
    }

    //列表按距来源箱的距离排列，定位只移动镜头，不改变当前选择。
    pub(super) fn draw(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
                      anchor: &PlacedFurniture, storage: &ContainerStorage, actions: &mut UiActions) -> bool {
        let mut candidates: Vec<_> = world.furniture.iter().filter(|f| self.candidate(world, f, storage.link_group)).collect();
        candidates.sort_unstable_by_key(|f| ((f.cell - anchor.cell).length_squared(), f.id));
        let mut count = 1;
        let mut capacity = storage.capacity;
        for f in &candidates {
            if self.chosen.contains(&f.id) {
                count += 1;
                capacity += f.storage.as_ref().unwrap().capacity;
            }
        }
        //联机时其他人可能已收走或另行链接勾选过的箱子。
        if count != self.chosen.len() {
            self.chosen.retain(|&id| id == anchor.id || candidates.iter().any(|f| f.id == id));
        }
        ui.label(lang::tr("ui.hud.storage_link_hint"));
        let mut leave = false;
        ui.horizontal(|ui| {
            if skin_button_variant(ui, tex, assets, lang::tr("ui.hud.select_all"), vec2(76.0, 34.0), SkinButtonStyle::Gold).clicked() {
                self.chosen.extend(candidates.iter().map(|f| f.id));
                actions.small_click = true;
            }
            if skin_button_variant(ui, tex, assets, lang::tr("ui.hud.storage_clear"), vec2(78.0, 34.0), SkinButtonStyle::Metal).clicked() {
                self.chosen.retain(|&id| id == anchor.id);
                actions.small_click = true;
            }
            if storage.link_group.is_some() && skin_button_variant(ui, tex, assets, lang::tr("ui.hud.storage_leave"),
                vec2(106.0, 34.0), SkinButtonStyle::Warn).on_hover_text(lang::tr("ui.hud.storage_leave_hint")).clicked() {
                actions.player_commands.push(sh_sim::PlayerCommand::LinkStorage { anchor: anchor.id, members: Vec::new() });
                actions.submenu_select = true;
                leave = true;
            }
            let text = lang::trf("ui.hud.storage_chosen", &[format_args!("{count}"), format_args!("{capacity}")]);
            let (rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 34.0), Sense::hover());
            skin::fitted_caption(ui, rect, Align2::RIGHT_CENTER, &text, 16.0, 11.0, Color32::GOLD);
        });
        ui.add_space(5.0);
        if candidates.is_empty() { ui.label(lang::tr("ui.hud.storage_no_candidates")); }
        egui::ScrollArea::vertical().id_salt(("storage_links", anchor.id)).auto_shrink([false, false])
            .show_rows(ui, 50.0, candidates.len(), |ui, range| {
                for &f in &candidates[range] {
                    ui.push_id(f.id, |ui| {
                        let mut marked = self.chosen.contains(&f.id);
                        let (r, _) = ui.allocate_exact_size(vec2(ui.available_width(), 50.0), Sense::hover());
                        let tint = if marked { Color32::from_rgba_unmultiplied(52, 119, 70, 124) } else { Color32::from_black_alpha(50) };
                        ui.painter().rect_filled(r, 1.0, tint);
                        let check = Rect::from_min_size(r.min + vec2(2.0, 9.0), Vec2::splat(32.0));
                        skin::region(ui, check, |ui| {
                            if crate::ui_game_skin::checkbox(ui, tex, assets, "", &mut marked).changed() {
                                self.toggle(f.id);
                                actions.small_click = true;
                            }
                        });
                        let locate = Rect::from_min_size(pos2(r.right() - 82.0, r.top() + 7.0), vec2(78.0, 36.0));
                        let info = r.with_min_x(check.right() + 3.0).with_max_x(locate.left() - 4.0);
                        let icon = Rect::from_min_size(info.min + vec2(0.0, 4.0), Vec2::splat(42.0));
                        let kind = world.resources.find(&f.uri).unwrap();
                        skin::icon(ui, &tex.resource_icon(ui.ctx(), assets, kind), icon, Color32::WHITE);
                        let name = &world.resources.get(kind).display_name;
                        let text = info.with_min_x(icon.right() + 6.0).shrink2(vec2(0.0, 3.0));
                        skin::fitted_caption(ui, text.with_max_y(text.center().y), Align2::LEFT_CENTER, name, 16.0, 12.0, Color32::WHITE);
                        let st = f.storage.as_ref().unwrap();
                        let p = f.cell;
                        let detail = format!("{}/{}   ·   ({}, {}, {})", st.used_slots(), st.capacity, p.x, p.y, p.z);
                        skin::caption(ui, text, Align2::LEFT_BOTTOM, &detail, 14.0, Color32::from_rgb(236, 210, 160));
                        let row = ui.interact(info, ui.id().with("pick"), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                        if row.hovered() { ui.painter().rect_filled(info, 1.0, Color32::from_white_alpha(28)); }
                        if row.clicked() { self.toggle(f.id); actions.small_click = true; }
                        skin::region(ui, locate, |ui| {
                            if skin_button_variant(ui, tex, assets, lang::tr("ui.hud.storage_locate"), locate.size(), SkinButtonStyle::Blue).clicked() {
                                actions.focus_pos = Some(f.pos);
                                actions.small_click = true;
                            }
                        });
                    });
                }
            });
        leave
    }
}
