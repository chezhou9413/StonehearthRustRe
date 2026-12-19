use super::*;
use crate::ui_game_skin::game_modal;
use sh_sim::{DevUnit, JobId};

//开发者选择窗口共用搜索栏和执行反馈。
#[derive(Clone, Copy, PartialEq, Eq)]
enum Panel { Jobs, Traits, Kill, Unlock }

//记录调试面板当前目标、身份与未确认的操作。
#[derive(Default)]
pub(crate) struct UnitTools {
    target: Option<DevUnit>,
    remote: bool,
    panel: Option<Panel>,
    query: String,
    pub(crate) result: String,
}

impl UnitTools {
    //关闭调试工具时丢弃未确认操作。
    pub(super) fn reset(&mut self) {
        self.target = None;
        self.panel = None;
        self.result.clear();
    }

    //锁定目标编号，切换选择或联机身份后必须重新发起操作。
    pub(super) fn select(&mut self, selected: Option<SelectedTarget>, remote: bool) {
        let target = match selected {
            Some(SelectedTarget::Citizen(id)) => Some(DevUnit::Citizen(id)),
            Some(SelectedTarget::Hostile(id)) => Some(DevUnit::Hostile(id)),
            Some(SelectedTarget::WildCritter(id)) => Some(DevUnit::WildCritter(id)),
            Some(SelectedTarget::Livestock(id)) => Some(DevUnit::Livestock(id)),
            Some(SelectedTarget::Traveler(id)) => Some(DevUnit::Traveler(id)),
            _ => None,
        };
        if self.target != target || self.remote != remote {
            self.reset();
            self.target = target;
            self.remote = remote;
        }
    }

    //调试面板和检视器使用同一组单位操作。
    pub(super) fn buttons(&mut self, ui: &mut egui::Ui, tex: &mut UiTextures, assets: &AssetDatabase, actions: &mut UiActions) {
        if self.remote {
            ui.label("单位调试仅限房主");
            return;
        }
        let Some(target) = self.target else {
            ui.label("选中居民可转职、添加特性，选中单位可执行击杀");
            return;
        };
        let mut button = |label: &str, style, panel| {
            if skin_button_variant(ui, tex, assets, label, Vec2::new(108.0, 32.0), style).clicked() {
                self.query.clear();
                self.result.clear();
                self.panel = Some(panel);
                actions.small_click = true;
            }
        };
        if matches!(target, DevUnit::Citizen(_)) {
            button("强制转职为…", SkinButtonStyle::Gold, Panel::Jobs);
            button("添加特性", SkinButtonStyle::Green, Panel::Traits);
        }
        button("杀死单位", SkinButtonStyle::Red, Panel::Kill);
    }

    //显示模拟层返回的实际结果，包括执行前状态变化导致的失败。
    pub(super) fn feedback(&self, ui: &mut egui::Ui) {
        if !self.result.is_empty() { ui.colored_label(Color32::from_rgb(255, 224, 124), &self.result); }
    }

    //解锁以房主城镇为目标，不要求先选中居民。
    pub(super) fn unlock_button(&mut self, ui: &mut egui::Ui, tex: &mut UiTextures, assets: &AssetDatabase, query: &str) -> bool {
        let label = "解锁配方或作物…";
        if self.remote || !label.contains(query) { return false; }
        let clicked = skin_button_variant(ui, tex, assets, label, Vec2::new(ui.available_width(), 32.0), SkinButtonStyle::Gold).clicked();
        if clicked {
            self.query.clear();
            self.result.clear();
            self.panel = Some(Panel::Unlock);
        }
        clicked
    }

    //按职业、名称或定义标识搜索，只绘制滚动区域内的选项。
    fn unlock_dialog(&mut self, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, actions: &mut UiActions) {
        let mut open = true;
        game_modal(ctx, tex, assets, "dev_unlock", "解锁配方或作物", Vec2::new(510.0, 540.0),
            WindowPosition::Centered, &mut open, |ui, tex| {
                ui.label("点击学习选中项目。仅对本城生效，制作和选种仍有等级要求。");
                self.feedback(ui);
                ui.add(egui::TextEdit::singleline(&mut self.query)
                    .hint_text("搜索职业、名称或定义标识").desired_width(ui.available_width()));
                let query = self.query.trim().to_ascii_lowercase();
                let crops = world.crops.items.iter().filter(|d| !world.crop_known(0, &d.key))
                    .map(|d| (JobId::Farmer, d.display_name.as_str(), d.key.as_str()));
                let recipes = world.dev_locked_recipes().map(|r| (r.job, r.name.as_str(), r.id.as_str()));
                let rows = crops.chain(recipes).filter(|&(job, name, key)| {
                    query.is_empty() || name.to_ascii_lowercase().contains(&query) || key.to_ascii_lowercase().contains(&query)
                        || world.job_display_name(0, job).to_ascii_lowercase().contains(&query)
                }).collect::<Vec<_>>();
                ui.add_space(6.0);
                let well = ui.available_rect_before_wrap();
                ui.allocate_rect(well, Sense::hover());
                skin::well(ui, tex, assets, well);
                skin::region(ui, well.shrink(8.0), |ui| {
                    if rows.is_empty() {
                        ui.label(if query.is_empty() { "本城已掌握全部配方和作物" } else { "没有匹配的待解锁项目" });
                        return;
                    }
                    ScrollArea::vertical().id_salt(("dev_unlock_rows", &query)).show_rows(ui, 34.0, rows.len(), |ui, range| {
                        for &(job, name, key) in &rows[range] {
                            let text = format!("{} · {name}", world.job_display_name(0, job));
                            let size = Vec2::new(ui.available_width(), 34.0);
                            if skin_button_variant(ui, tex, assets, &text, size, SkinButtonStyle::Metal).on_hover_text(key).clicked() {
                                actions.dev_actions.push(DevAction::Unlock(job, key.to_owned()));
                                actions.small_click = true;
                            }
                        }
                    });
                });
            });
        if !open {
            actions.closed_menu = true;
            self.panel = None;
        }
    }

    //模态窗口打开期间禁止点击背后的地图与其他调试按钮。
    pub(super) fn dialog(&mut self, ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, actions: &mut UiActions) {
        if self.panel == Some(Panel::Unlock) {
            self.unlock_dialog(ctx, tex, assets, world, actions);
            return;
        }
        let (Some(panel), Some(target)) = (self.panel, self.target) else { return };
        let Some(label) = unit_label(world, target) else {
            self.panel = None;
            self.result = "目标已离场或死亡".into();
            return;
        };
        let mut open = true;
        let mut submit = None;
        let mut cancel = false;
        if panel == Panel::Kill {
            game_modal(ctx, tex, assets, "dev_kill_unit", "杀死单位", Vec2::new(430.0, 220.0),
                WindowPosition::Centered, &mut open, |ui, tex| {
                    skin_section_bar(ui, tex, assets, &label);
                    ui.label("确认杀死该单位？此操作立即生效，无法撤销。");
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        let size = Vec2::new(150.0, 36.0);
                        cancel = skin_button_variant(ui, tex, assets, "取消", size, SkinButtonStyle::Metal).clicked();
                        if skin_button_variant(ui, tex, assets, "确认杀死", size, SkinButtonStyle::Red).clicked() {
                            submit = Some(DevAction::KillUnit(target));
                        }
                    });
                });
        } else if let DevUnit::Citizen(id) = target {
            let Some(c) = world.citizens.iter().find(|c| c.id == id) else { return };
            let jobs = panel == Panel::Jobs;
            let title = if jobs { "强制转职为" } else { "添加特性" };
            game_modal(ctx, tex, assets, "dev_unit_picker", title, Vec2::new(480.0, 540.0),
                WindowPosition::Centered, &mut open, |ui, tex| {
                    skin_section_bar(ui, tex, assets, &format!("{label} · {}", world.job_label(c)));
                    ui.label(if jobs { "立即换装，无需领取信物或达到前置等级。" }
                        else { "悬停查看说明，重复或互斥的特性不可添加。" });
                    ui.add(egui::TextEdit::singleline(&mut self.query)
                        .hint_text("搜索名称或定义标识").desired_width(ui.available_width()));
                    ui.add_space(6.0);
                    let query = self.query.trim().to_ascii_lowercase();
                    let well = ui.available_rect_before_wrap();
                    ui.allocate_rect(well, Sense::hover());
                    skin::well(ui, tex, assets, well);
                    skin::region(ui, well.shrink(8.0), |ui| {
                        ScrollArea::vertical().id_salt(("unit_choices", jobs, id, &query)).show(ui, |ui| {
                            let mut found = false;
                            let mut choice = |name: &str, key: &str, reason: Option<&str>, description: Option<&str>| {
                                if !query.is_empty() && !name.to_ascii_lowercase().contains(&query)
                                    && !key.to_ascii_lowercase().contains(&query) { return false; }
                                found = true;
                                let label = reason.map_or_else(|| name.to_owned(), |r| format!("{name} · {r}"));
                                let response = ui.add_enabled_ui(reason.is_none(), |ui| {
                                    let size = Vec2::new(ui.available_width(), 34.0);
                                    skin_button_variant(ui, tex, assets, &label, size, SkinButtonStyle::Metal)
                                }).inner;
                                let clicked = response.clicked();
                                if let Some(desc) = description {
                                    crate::ui_character_sheet::trait_tooltip(response, &c.name, name, desc);
                                } else {
                                    response.on_hover_text(key);
                                }
                                clicked
                            };
                            if jobs {
                                for job in JobId::all(&world.resources).filter(|&j| world.dev_job_available(c, j)) {
                                    let reason = world.job_change_allowed(c, job).err();
                                    if choice(world.job_display_name(c.owner, job), job.alias(&world.resources), reason.as_deref(), None) {
                                        submit = Some(DevAction::ForceJob(id, job));
                                    }
                                }
                            } else if let Some(data) = world.resources.vanilla.as_ref() {
                                for def in &data.traits_thoughts.traits {
                                    if choice(&def.display_name, &def.uri, c.trait_conflict(data, def), Some(&def.description)) {
                                        submit = Some(DevAction::AddTrait(id, def.uri.clone()));
                                    }
                                }
                            }
                            if !found { ui.label("未找到符合条件的选项"); }
                        });
                    });
                });
        }
        if let Some(action) = submit {
            actions.dev_actions.push(action);
            actions.small_click = true;
            self.panel = None;
        } else if !open || cancel {
            actions.closed_menu = true;
            self.panel = None;
        }
    }
}

//确认前按当前世界解析名称，编号相同的不同类型也不会串用。
fn unit_label(world: &GameWorld, target: DevUnit) -> Option<String> {
    let (id, name) = match target {
        DevUnit::Citizen(id) => (id, world.citizens.iter().find(|c| c.id == id)?.name.as_str()),
        DevUnit::Hostile(id) => (id, world.hostiles.iter().find(|m| m.id == id && m.hp > 0.0)?.kind.label()),
        DevUnit::WildCritter(id) => {
            let w = world.wild_critters.iter().find(|w| w.id == id)?;
            (id, w.pet_name().unwrap_or_else(|| w.species_name(&world.resources)))
        }
        DevUnit::Livestock(id) => (id, world.livestock.iter().find(|a| a.id == id)?.kind.label()),
        DevUnit::Traveler(id) => (id, world.travelers.iter().find(|t| t.id == id)?.name.as_str()),
    };
    Some(format!("{name} #{id}"))
}
