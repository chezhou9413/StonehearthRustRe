use super::*;
use crate::ui_workshop::WorkshopTarget;
use sh_sim::{CraftOrder, CraftOrderMode, JobId, ResolvedRecipe, ResourceId};

pub(super) const ROW_HEIGHT: f32 = 38.3;

//记住当前图纸的造价筛选状态，切换图纸、清空造价或进入免材料模式时自动复位。
#[derive(Clone, Copy)]
pub(super) struct CostFilterState {
    pub target: egui::Id,
    pub only_missing: bool,
    pub epoch: u32,
}

impl CostFilterState {
    const STORAGE_KEY: &'static str = "building3_cost_filter_state";

    pub(super) fn sync(ctx: &Context, target: egui::Id, reset: bool) -> Self {
        let key = egui::Id::new(Self::STORAGE_KEY);
        ctx.data_mut(|data| {
            let mut state = data.get_temp::<Self>(key).unwrap_or(Self { target, only_missing: false, epoch: 0 });
            if state.target != target || reset {
                state.target = target;
                if state.only_missing {
                    state.only_missing = false;
                    state.epoch = state.epoch.wrapping_add(1);
                }
            }
            data.insert_temp(key, state);
            state
        })
    }

    pub(super) fn set_only_missing(&mut self, ctx: &Context, only_missing: bool) -> bool {
        if self.only_missing == only_missing { return false; }
        self.only_missing = only_missing;
        self.epoch = self.epoch.wrapping_add(1);
        ctx.data_mut(|data| data.insert_temp(egui::Id::new(Self::STORAGE_KEY), *self));
        true
    }

    //筛选或图纸切换后生成新列表标识，防止长列表变短残留旧滚动偏移。
    pub(super) fn list_id(self) -> egui::Id {
        egui::Id::new((self.target, self.only_missing, self.epoch))
    }
}

//统一表示建材行与按品质拆分的配件行，确保短缺统计、筛选与绘制口径一致。
pub(super) enum CostEntry<'a> {
    Material(BuildMaterial),
    Fixture {
        uri: &'a str,
        needs: &'a [u32; 5],
        grade_index: usize,
        grade: Option<sh_sim::storage::ItemQuality>,
        item: Option<ResourceId>,
        stock: u32,
        tip: &'static str,
    },
}

impl CostEntry<'_> {
    pub(super) fn is_missing(&self, mats: &[(&str, &str, u32, u32)], free_build: bool) -> bool {
        if free_build { return false; }
        match self {
            Self::Material(mat) => mats[mat.slot()].3 < mats[mat.slot()].2,
            Self::Fixture { needs, grade_index, stock, .. } => *stock < needs[*grade_index],
        }
    }

    pub(super) fn list_item(&self, row: usize) -> ListItem {
        let top = row as f32 * ROW_HEIGHT;
        match self {
            Self::Material(i) => ListItem::new(("material", *i), top, top + ROW_HEIGHT, false),
            Self::Fixture { uri, grade_index, .. } => ListItem::new(("fixture", *uri, *grade_index), top, top + ROW_HEIGHT, false),
        }
    }
}

//造价纸顶部固定展示短缺种类计数与全部/仅缺少切换，避免随列表滚出视野。
#[allow(clippy::too_many_arguments)]
pub(super) fn draw_filter_bar(
    ui: &mut egui::Ui,
    ctx: &Context,
    header: Rect,
    ink: Color32,
    free_build: bool,
    total_rows: usize,
    missing_count: usize,
    filter: &mut CostFilterState,
    actions: &mut UiActions,
) {
    let missing_rect = Rect::from_min_size(egui::pos2(header.right() - 68.0, header.top() + 1.0), Vec2::new(68.0, 22.0));
    let all_rect = Rect::from_min_size(egui::pos2(missing_rect.left() - 56.0, header.top() + 1.0), Vec2::new(52.0, 22.0));
    let summary_rect = Rect::from_min_max(header.min, egui::pos2((all_rect.left() - 6.0).max(header.left()), header.bottom()));
    let (summary, summary_color, summary_tip) = if free_build {
        (format!("免材料 · 共 {total_rows} 种"), ink, "免材料建造仅列出图纸用量，不检查实际库存。")
    } else if missing_count > 0 {
        (format!("短缺 {missing_count} 种 · 共 {total_rows} 种"), Color32::from_rgb(161, 42, 21), "按建材种类与配件品质档位分别统计短缺种类。")
    } else {
        (format!("短缺 0 种 · 共 {total_rows} 种"), ink, "当前清单中的建材与配件库存均已满足需求。")
    };
    let short;
    let display = if !free_build && summary_rect.width() < 136.0 {
        short = format!("缺 {missing_count}/{total_rows}");
        &short
    } else { &summary };
    super::super::list_text(ui, summary_rect, display, 13.0, summary_color);
    if summary_rect.width() > 0.0 {
        ui.interact(summary_rect, ui.id().with("cost_summary_tip"), Sense::hover())
            .on_hover_text(format!("{summary}\n{summary_tip}"));
    }

    skin::region(ui, all_rect, |ui| {
        if paper_btn(ui, "全部", !filter.only_missing, all_rect.size())
            .on_hover_text(format!("显示完整造价清单（共 {total_rows} 种）"))
            .clicked()
            && filter.set_only_missing(ctx, false)
        {
            actions.sfx.push(crate::audio::SfxKind::BuildCheckbox);
        }
    });

    let can_filter_missing = !free_build && (filter.only_missing || missing_count > 0);
    let disabled_tip = if free_build {
        "免材料建造无需准备物资"
    } else {
        "当前没有短缺的建材或配件"
    };
    skin::region(ui, missing_rect, |ui| {
        let button = ui.add_enabled_ui(can_filter_missing, |ui| {
            paper_btn(ui, "仅缺少", filter.only_missing, missing_rect.size())
        }).inner
            .on_hover_text(format!("仅查看当前短缺的建材与配件（共 {missing_count} 种）"))
            .on_disabled_hover_text(disabled_tip);
        if button.clicked() && filter.set_only_missing(ctx, true) {
            actions.sfx.push(crate::audio::SfxKind::BuildCheckbox);
        }
    });
}

//仅缺少视图下短缺清零时保持当前筛选，避免列表突然切回完整清单引发误点。
pub(super) fn draw_empty_missing(
    ui: &mut egui::Ui,
    ctx: &Context,
    ink: Color32,
    total_rows: usize,
    filter: &mut CostFilterState,
    actions: &mut UiActions,
) {
    ui.add_space(10.0);
    ui.label(
        egui::RichText::new("当前没有短缺的建材或配件")
            .font(crate::ui_game_skin::blueprint_font(14.0))
            .color(ink),
    );
    ui.add_space(8.0);
    if paper_btn(ui, "显示完整清单", false, Vec2::new(112.0, 24.0))
        .on_hover_text(format!("恢复查看全部 {total_rows} 种建材与配件"))
        .clicked()
        && filter.set_only_missing(ctx, false)
    {
        actions.sfx.push(crate::audio::SfxKind::BuildCheckbox);
    }
}

//造价行只在点击后定位采集点或打开工单。
pub(super) enum CostAction {
    Workshop(WorkshopTarget),
    Gather(BuildMaterial),
    HarvestMenu,
}

//只在指向物资时查询工坊，其他城镇的工地不展示订单。
pub(super) struct Costs<'a> {
    pub world: &'a GameWorld,
    pub site: Option<&'a sh_sim::ConstructionSite>,
    pub owner: u8,
    pub local: bool,
    pub free_build: bool,
    pub preview: Option<bool>,
    pub material_units: Vec<u32>,
    pub scrolled: bool,
}

impl Costs<'_> {
    //同一张工单可能同时供应多行造价，配件按物品匹配，建材还可以使用同类替代品。
    fn product(&self, recipe: &ResolvedRecipe, item: ResourceId, mat: Option<BuildMaterial>) -> Option<ResourceId> {
        let accepts = |kind| kind == item || mat.is_some_and(|m| self.world.matches_build_material(kind, m));
        if let Some(primary) = recipe.building_product(&self.world.resources) && accepts(primary) {
            return Some(primary);
        }
        recipe.produces.iter().find_map(|&(kind, _)| (accepts(kind) && recipe.net_output(kind) > 0).then_some(kind))
    }

    //只查本城能产出当前物品的工单，配方含多种匹配产物时只列一次。
    fn orders(&self, rid: ResourceId, mat: Option<BuildMaterial>) -> Vec<(&CraftOrder, &ResolvedRecipe)> {
        let world = self.world;
        let owner = self.owner;
        JobId::crafters(&world.resources).flat_map(move |job| {
            world.workshops[job.index()].visible_orders(owner).filter_map(move |order| {
                let recipe = world.workshop_recipe(owner, job, &order.recipe_id)?;
                self.product(recipe, rid, mat).map(|_| (order, recipe.as_ref()))
            })
        }).collect()
    }

    //按工坊职业与工单编号记住玩家轮看的条目，重排队列后仍看同一单，失效时清理旧记录。
    fn select_order(
        &self,
        resp: &egui::Response,
        rid: ResourceId,
        orders: &[(&CraftOrder, &ResolvedRecipe)],
        advance: bool,
    ) -> usize {
        let key = egui::Id::new(("building_cost_order", self.world.world_seed, self.owner, rid.0));
        let selected = resp.ctx.data(|data| data.get_temp::<(JobId, u32)>(key));
        let matched = selected.and_then(|target| {
            orders.iter().position(|(order, recipe)| (recipe.job, order.id) == target)
        });
        if selected.is_some() && matched.is_none() {
            resp.ctx.data_mut(|data| data.remove_temp::<(JobId, u32)>(key));
        }
        if orders.len() < 2 { return 0; }
        let index = matched.unwrap_or_else(|| {
            orders.iter().enumerate().min_by_key(|(_, (order, recipe))|
                (self.world.workshops[recipe.job.index()].family(order.id).all(|o| o.assigned_to.is_none()),
                    self.world.workshops[recipe.job.index()].order_paused(order), matches!(order.mode, CraftOrderMode::Maintain(_)))
            ).unwrap().0
        });
        if !advance { return index; }
        let next = (index + 1) % orders.len();
        resp.ctx.data_mut(|data| data.insert_temp(key, (orders[next].1.job, orders[next].0.id)));
        next
    }

    //只为当前查看的订单计算缺料和工位状态，维持库存的目标不累加到定量批次。
    #[allow(clippy::too_many_arguments)]
    fn workshop(&self, ui: &mut egui::Ui, item: Option<ResourceId>, material: Option<BuildMaterial>, need: u32,
        shortage: u32, orders: &[(&CraftOrder, &ResolvedRecipe)], index: usize, recipe: Option<&ResolvedRecipe>) {
        let world = self.world;
        let owner = self.owner;
        let can_order = material.is_none_or(|mat| world.building_crafter(mat).is_some());
        if orders.is_empty() && !can_order { return; }
        let stock = world.workshop_stock(owner);
        if let Some(&(order, recipe)) = orders.get(index) {
            ui.separator();
            if orders.len() > 1 {
                let mut batches = 0u64;
                let mut maintain = 0;
                for (other, rec) in orders {
                    match other.mode {
                        CraftOrderMode::Make(_) => batches += u64::from(world.workshops[rec.job.index()].scheduled_batches(other)),
                        CraftOrderMode::Maintain(_) if !world.workshops[rec.job.index()].order_paused(other) => maintain += 1,
                        _ => {}
                    }
                }
                ui.strong(format!("定量单预计制作 {batches} 批 · 启用的维持单 {maintain} 张"));
                ui.label(format!("工单 {}/{} (#{}) · 左键轮看，右键进入当前工单", index + 1, orders.len(), order.id));
            } else {
                ui.label("单击进入工坊查看这张工单的配方和原料");
            }
            let amount = match order.mode {
                CraftOrderMode::Make(_) if order.awaiting_final_pickup() => "成品待取".to_owned(),
                CraftOrderMode::Make(n) => format!("还需制作 {} 批", n.saturating_sub(order.completed)),
                CraftOrderMode::Maintain(n) => {
                    let active = world.workshops[recipe.job.index()].scheduled_batches(order);
                    format!("维持库存 {n} 件，已开工 {active} 批")
                }
            };
            ui.strong(format!("{}工坊 · {} · {amount}", recipe.job.localized_label(), recipe.name));
            if let Some(rid) = item && let Some(output) = self.product(recipe, rid, material) {
                let alternate = output != rid;
                let secondary = recipe.building_product(&world.resources) != Some(output);
                if alternate || secondary {
                    let source = match (alternate, secondary) {
                        (true, true) => "副产物可作替代建材",
                        (true, false) => "替代建材",
                        _ => "工单副产物",
                    };
                    ui.label(format!("{source} · {}", world.resources.get(output).display_name));
                }
            }
            let (text, issue) = world.order_status(order, recipe, &stock);
            ui.colored_label(if issue { Color32::LIGHT_RED } else { Color32::WHITE }, text);
        }
        if !can_order { return; }
        if self.preview == Some(false) { ui.weak("已关闭开工自动下单"); }
        if !orders.is_empty() && self.preview != Some(true) { return; }
        ui.separator();
        let Some(recipe) = recipe else {
            ui.label("本城当前没有可用的制作配方");
            return;
        };
        let (workers, level) = world.job_staff_stats(owner, recipe.job);
        let job = recipe.job.localized_label();
        let Some(item) = item else { return; };
        let shortage_batches = recipe.batches_for(item, shortage);
        let per_batch = recipe.batch_units(item);
        if self.preview == Some(true) {
            let units = material.map_or(need, |mat| self.material_units[mat.slot()]);
            let batches = recipe.batches_for(item, units);
            ui.strong(format!("开工将追加 {batches} 批 · {job}工坊 · {}", recipe.name));
        } else {
            ui.strong(format!("{job}工坊 · {} · 尚未排单", recipe.name));
        }
        if per_batch > 1 && shortage > 0 {
            ui.label(format!("每批折算 {per_batch} 件 · 缺口 {shortage} 件需 {shortage_batches} 批"));
        }
        if orders.is_empty() {
            let auto_note = if self.preview == Some(true) { "手动下单不会减少开工自动订购量。" } else { "" };
            if shortage > 0 {
                ui.weak(format!("单击查看配方并预填 {} 批。{auto_note}", shortage_batches.min(99)));
            } else {
                ui.weak(format!("单击查看配方。{auto_note}"));
            }
        }
        if workers == 0 {
            ui.colored_label(Color32::LIGHT_RED, format!("本城没有在职{job}"));
        } else if level < recipe.min_level {
            ui.colored_label(Color32::LIGHT_RED, format!("需要 {0} 级{job}，当前最高 {level} 级", recipe.min_level));
        }
        if recipe.workshop_uri.is_some() {
            let info = stock.bench_plan(world).overview(world, owner, recipe);
            let (bench, ready) = crate::ui_workshop::bench_status(world, recipe, &info);
            let ink = if ready { Color32::WHITE } else if info.preparing + info.busy > 0 { Color32::GOLD } else { Color32::LIGHT_RED };
            ui.colored_label(ink, bench);
        }
        let missing = world.ingredient_shortages(owner, &recipe.ingredients, None, &stock.totals);
        for (ing, n) in recipe.ingredients.iter().zip(missing).filter(|(_, n)| *n > 0) {
            ui.colored_label(Color32::LIGHT_RED, format!("制作一批还缺{} ×{n}", ing.label));
        }
    }

    //按物品与品质列出本行实际抵扣额，不把工坊预估产量当成指定品质现货。
    fn show_pending(ui: &mut egui::Ui, moving: u32, incoming: u32, extra: u32) {
        if moving > 0 { ui.label(format!("台面成品与在途物资可抵 {moving} 件")); }
        if incoming > 0 { ui.label(format!("定量单和已开工的维持批次预计可抵 {incoming} 件")); }
        if extra > 0 { ui.label(format!("全部送达后仍缺 {extra} 件")); }
        else { ui.label("全部送达后可补齐当前缺口"); }
        ui.weak("物资由全城共用。按住 Shift 查看合并补单可同时扣除其他工地需求。");
    }

    //普通行独立扣除本图纸全部指定品质的用量，隐藏或滚出视野的品质行也要占用库存。
    pub(super) fn fixture_stock(
        world: &GameWorld,
        inv: Option<&sh_sim::FixtureSupply>,
        uri: &str,
        needs: &[u32; 5],
        index: usize,
        design: bool,
    ) -> (Option<ResourceId>, Option<sh_sim::storage::ItemQuality>, u32, &'static str) {
        let item = world.resources.find(uri);
        let grade = (index > 0).then(|| sh_sim::storage::ItemQuality::from_u8(index as u8));
        let Some(inv) = inv else { return (item, grade, 0, ""); };
        let (stock, tip) = if design && index > 0 {
            (item.map_or(0, |id| inv.for_design(id, needs)[index]), "\n安装只接受指定品质，已为在建工地保留同品质需求")
        } else if index > 0 {
            (item.map_or(0, |id| inv.available(id, grade)[index - 1]), "\n安装只接受指定品质")
        } else {
            let count = item.map_or(0, |id| inv.unrestricted(id, needs));
            (count, "\n优先领普通成品，已扣除本城工地指定品质的需求")
        };
        (item, grade, stock, tip)
    }

    //按预先核算的库存与品质档位绘制单条配件造价。
    #[allow(clippy::too_many_arguments)]
    pub(super) fn fixture_row(
        &self,
        ui: &mut egui::Ui,
        tex: &mut UiTextures,
        assets: &AssetDatabase,
        uri: &str,
        grade: Option<sh_sim::storage::ItemQuality>,
        stock: u32,
        need: u32,
        tip: &str,
        item: Option<ResourceId>,
    ) -> Option<CostAction> {
        let entry = assets.catalog.get(uri);
        let name = entry.map_or(uri, |e| e.display_name.as_str());
        let icon = entry.and_then(|e| e.icon_path.as_deref());
        self.row(ui, tex, assets, icon, name, grade, stock, need, tip, item, None)
    }

    //右列显示库存与所需数量。免材料建造只列图纸用量。
    pub(super) fn row(&self, ui: &mut egui::Ui, tex: &mut UiTextures, assets: &AssetDatabase, icon: Option<&str>, name: &str,
           grade: Option<sh_sim::storage::ItemQuality>, stock: u32, need: u32, tip: &str,
           item: Option<ResourceId>, mat: Option<BuildMaterial>) -> Option<CostAction> {
        let inspect = self.local && !self.free_build && item.is_some();
        let sense = if inspect { Sense::click() } else { Sense::hover() };
        //工人领货会移除整行。松开鼠标时只允许操作按下时的物品与品质。
        let (_, r) = ui.allocate_space(Vec2::new(ui.available_width(), ROW_HEIGHT));
        if !ui.is_rect_visible(r) { return None; }
        let key = ui.id().with(("cost_row", self.owner, self.site.map(|s| s.id), item, mat, grade, name));
        let resp = ui.interact(r, key, sense);
        let missing = !self.free_build && stock < need;
        let color = if missing { Color32::from_rgb(161, 42, 21) } else { Color32::from_rgb(47, 55, 57) };
        if resp.hovered() { ui.painter().rect_filled(r, 0.0, Color32::from_black_alpha(16)); }
        let image = Rect::from_min_size(r.min, Vec2::splat(38.0));
        if let Some(path) = icon && let Some(handle) = tex.get_or_load_icon(ui.ctx(), assets, path) {
            skin::icon(ui, &handle, image, Color32::WHITE);
        }
        if let Some(grade) = grade {
            crate::ui_hud::item::badge(ui, tex, assets, Rect::from_min_size(image.min, Vec2::splat(18.4)), grade);
        }
        if missing {
            skin::picture(ui, tex, assets, "stonehearth/ui/common/images/issuesIcon.png",
                Rect::from_min_size(image.min + egui::vec2(26.0, 3.0), Vec2::new(11.5, 12.3)));
        }
        let amount = if self.free_build { format!("×{need}") } else { format!("{stock}/{need}") };
        let amount_galley = ui.painter().layout_no_wrap(amount, crate::ui_game_skin::blueprint_font(14.0), color);
        let text_left = image.right() + 7.0;
        let number_right = (r.right() - 2.0).max(text_left);
        let number_left = (number_right - amount_galley.size().x.ceil()).max(text_left);
        let text_right = (number_left - 6.0).max(text_left);
        let text = Rect::from_min_max(egui::pos2(text_left, r.top()), egui::pos2(text_right, r.bottom()));
        let label = grade.map_or_else(|| name.to_owned(), |q| format!("{name} · {}", q.label()));
        super::super::list_text(ui, text, &label, 14.0, color);
        let number = Rect::from_min_max(egui::pos2(number_left, r.top()), egui::pos2(number_right, r.bottom()));
        let number_clip = ui.clip_rect().intersect(number);
        if number_clip.width() > 0.0 && number_clip.height() > 0.0 {
            let pos = egui::pos2(number.right() - amount_galley.size().x, number.center().y - amount_galley.size().y * 0.5);
            ui.painter().with_clip_rect(number_clip).galley(pos, amount_galley, color);
        }
        if !resp.hovered() && !resp.clicked() && !resp.secondary_clicked() { return None; }
        let clicked = super::super::card_clicked(&resp, self.scrolled);
        let secondary_clicked = resp.secondary_clicked()
            && resp.interact_pointer_pos().is_none_or(|p| !self.scrolled && resp.interact_rect.contains(p));
        let orders = item.filter(|_| inspect).map(|rid| self.orders(rid, mat)).unwrap_or_default();
        let gather = mat.filter(|&m| inspect && missing && self.site.is_some()
            && self.world.resources.building_resource(m).auto_job.is_none());
        //已有工单供应原料时仍能定位野外货源，按住 Shift 不切换正在查看的工单。
        let gather_first = gather.is_some() && (orders.is_empty() || ui.input(|i| i.modifiers.shift));
        let index = item.map_or(0, |rid| self.select_order(&resp, rid, &orders, clicked && !secondary_clicked && !gather_first));
        let recipe = item.filter(|_| inspect && (orders.is_empty() || self.preview == Some(true)))
            .and_then(|rid| {
                let job = mat.and_then(|m| self.world.building_crafter(m));
                if mat.is_some() && job.is_none() { return None; }
                self.world.blueprint_recipe(self.owner, rid, job)
            });
        let linked = !orders.is_empty() || recipe.is_some() || gather.is_some();
        let open = secondary_clicked || (clicked && orders.len() <= 1);
        let shortage = need.saturating_sub(stock);
        let (moving, incoming) = match (self.site, item) {
            (Some(site), Some(rid)) if inspect && missing && site.can_restock() =>
                super::restock::quote(ui.ctx(), self.world, site, false, open).covered(rid, grade),
            _ => (0, 0),
        };
        let pending = moving + incoming;
        let extra = shortage.saturating_sub(pending);
        let resp = if linked { resp.on_hover_cursor(egui::CursorIcon::PointingHand) } else { resp };
        resp.on_hover_ui(|ui| {
            ui.strong(label);
            if self.free_build {
                ui.label(format!("图纸用量 {need} 件，无需备料或下单。"));
                return;
            }
            if pending > 0 {
                ui.label(format!("可领库存 {stock}，所需 {need}，当前缺 {shortage}{tip}"));
                Self::show_pending(ui, moving, incoming, extra);
            } else {
                ui.label(format!("库存 {stock}，所需 {need}，缺少 {shortage}{tip}"));
            }
            if inspect && (missing || self.preview.is_some() || linked) {
                if gather_first {
                    ui.label("左键定位工人能到达的资源，单击或框选后派工。没有新目标时查看本城已有任务。");
                    ui.label("右键打开采集与挖掘菜单。");
                    return;
                }
                if gather.is_some() { ui.weak("按住 Shift 左键定位可采集的资源，右键打开采集与挖掘菜单。"); }
                if extra == 0 && pending > 0 && orders.is_empty() && recipe.is_some() {
                    ui.weak("预计无需补单，单击可查看配方。");
                    return;
                }
                self.workshop(ui, item, mat, need, extra, &orders, index, recipe);
                if grade.is_some() && extra > 0 { ui.weak("工单不保证产出指定品质。"); }
            }
        });
        if gather_first && let Some(mat) = gather {
            if clicked && !secondary_clicked { return Some(CostAction::Gather(mat)); }
            return open.then_some(CostAction::HarvestMenu);
        }
        if !open { return None; }
        if let Some(&(order, rec)) = orders.get(index) {
            return Some(CostAction::Workshop(WorkshopTarget::order(rec.job, order)));
        }
        Some(CostAction::Workshop(WorkshopTarget::product(recipe?, item?, extra)))
    }
}
