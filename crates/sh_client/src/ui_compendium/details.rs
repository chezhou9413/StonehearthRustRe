use super::*;
use crate::ui_game_skin::skin_button;
use sh_sim::{JobId, farming::IngredientSource, work_supplies::PickupTarget};

const LINK: Color32 = Color32::from_rgb(20, 76, 130);

//书内链接保留历史，地图和工坊链接在绘制结束后才切换工具。
pub(super) enum Jump {
    Read(Entry),
    Recipe(JobId, String),
    Citizen(u32),
    Gather(IngredientSource),
    Pickup(glam::IVec3, PickupTarget),
}

impl Jump {
    //只有离开图鉴时才退出系统菜单，避免翻页时恢复模拟。
    pub(super) fn follow(self, state: &mut UiState, world: &GameWorld, tool: &mut ToolMode, actions: &mut UiActions) {
        actions.clicked_ui = true;
        match self {
            Self::Read(entry) => {
                state.compendium.follow(entry);
                actions.small_click = true;
                return;
            }
            Self::Recipe(job, id) => {
                state.activate_tool(tool, ToolMode::Select);
                state.open_workshop(job, Some(id));
                actions.submenu_select = true;
            }
            Self::Citizen(id) => {
                state.activate_tool(tool, ToolMode::Select);
                actions.focus_citizen(world, id);
                state.character_sheet_citizen_id = Some(id);
            }
            Self::Gather(source) => state.focus_ingredient(world, source, tool, actions),
            Self::Pickup(cell, target) => state.focus_pickup(cell, target, tool, actions),
        }
        state.show_esc_menu = false;
    }
}

//书页标题和正文使用不同墨色，长句沿纸页边界换行。
pub(super) fn heading(ui: &mut Ui, title: &str) {
    ui.add_space(6.0);
    ui.label(egui::RichText::new(title).font(control_font(18.0)).color(OCHRE));
}

//可点击的名称使用蓝墨水和下划线，悬停显示完整标识或跳转目的地。
pub(super) fn link(ui: &mut Ui, label: &str, tip: &str) -> bool {
    let text = egui::RichText::new(label).font(control_font(16.0)).color(LINK).underline();
    let response = ui.add(egui::Label::new(text).wrap().sense(Sense::click()))
        .on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
    crate::ui_build_designer::list_clicked(&response)
}

//关联条目沿用原始目录编号，避免不同模组的同名物品串页。
pub(super) fn entry_link(ui: &mut Ui, world: &GameWorld, entry: Entry, jump: &mut Option<Jump>) {
    let (name, uri, _) = entry.info(world);
    if link(ui, name, uri) { *jump = Some(Jump::Read(entry)); }
}

//常用数值各自占一列，金额、评分和可领数量不会互相挤占。
fn stats(ui: &mut Ui, world: &GameWorld, id: ResourceId) {
    let meta = &world.resources.get(id).meta;
    let fields = [
        ("ui.compendium.stock", world.physical_units(world.viewer, id).to_string()),
        ("ui.compendium.worth", meta.net_worth_gold.to_string()),
        ("ui.compendium.appeal", format!("{:.1}", meta.appeal)),
    ];
    ui.columns(3, |columns| {
        for (column, (key, value)) in columns.iter_mut().zip(fields) {
            column.vertical_centered(|ui| {
                ui.label(egui::RichText::new(lang::tr(key)).font(control_font(15.0)).color(OCHRE));
                ui.label(egui::RichText::new(value).font(control_font(22.0)).color(INK));
            });
        }
    });
}

//资料页只显示物品属性与取得方式，长配方列表在独立页签里查阅。
fn item(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    id: ResourceId, notice: &mut String) -> Option<Jump> {
    let owner = world.viewer;
    let meta = &world.resources.get(id).meta;
    stats(ui, world, id);
    ui.separator();
    if let Some(food) = &meta.food {
        ui.label(lang::trf("ui.compendium.servings", &[format_args!("{}", food.servings), format_args!("{:.1}", food.satisfaction)]));
    }
    if let Some(gear) = &meta.equipment {
        ui.label(lang::trf("ui.compendium.gear", &[format_args!("{}", gear.required_job_level),
            format_args!("{:.1}", gear.base_damage), format_args!("{:.1}", gear.base_armor)]));
    }
    if let Some(storage) = &meta.storage {
        ui.label(lang::trf("ui.compendium.capacity", &[format_args!("{}", storage.capacity)]));
    }
    if meta.furniture.as_ref().is_some_and(|f| f.is_bed) { ui.label(lang::tr("ui.compendium.bed")); }
    heading(ui, lang::tr("ui.compendium.sources"));
    let mut jump = None;
    ui.horizontal(|ui| {
        let size = vec2((ui.available_width() - ui.spacing().item_spacing.x) * 0.5, 42.0);
        if skin_button(ui, tex, assets, lang::tr("ui.compendium.find_stock"), size, false).clicked() {
            match world.workshop_stock(owner).ingredient_pickup(&[id]) {
                Some((cell, target)) => jump = Some(Jump::Pickup(cell, target)),
                None => *notice = lang::tr("ui.workshop.no_pickup").to_owned(),
            }
        }
        if skin_button(ui, tex, assets, lang::tr("ui.compendium.gather"), size, false).clicked() {
            match crate::ui_workshop::locate_ingredient(world, owner, &[id]) {
                Ok(source) => jump = Some(Jump::Gather(source)),
                Err(reason) => *notice = reason,
            }
        }
    });
    if !notice.is_empty() { ui.colored_label(OCHRE, notice.as_str()); }
    if world.can_forage(id) {
        ui.label(lang::trf("ui.workshop.forage_source", &[format_args!("{}", world.resources.get(id).display_name)]));
    }
    if let Some((recipe, hint)) = crate::ui_workshop::planter_source(world, owner, id)
        && link(ui, &hint, lang::tr("ui.compendium.open_recipe")) {
        jump = Some(Jump::Recipe(recipe.job, recipe.id.clone()));
    }
    for (i, crop) in world.crops.items.iter().enumerate().filter(|(_, c)| c.drop_resource == id && world.crops.harvestable_field(c.id)) {
        let label = lang::trf("ui.compendium.grown", &[format_args!("{}", crop.display_name), format_args!("{}", crop.level_requirement)]);
        if link(ui, &label, &crop.uri) { jump = Some(Jump::Read(Entry::Crop(i))); }
    }
    if let Some(key) = &meta.unlock_crop && let Some(crop) = world.crops.find(key) {
        heading(ui, lang::tr("ui.compendium.unlocks"));
        entry_link(ui, world, Entry::Crop(crop.0 as usize), &mut jump);
    }
    if meta.shop_buyable { ui.label(lang::tr("ui.compendium.trade")); }
    jump
}

//互斥特性可继续翻阅，炉民姓名直接定位到本人。
fn trait_details(ui: &mut Ui, world: &GameWorld, index: usize) -> Option<Jump> {
    let traits = &world.resources.vanilla.as_ref().unwrap().traits_thoughts.traits;
    let def = &traits[index];
    ui.label(crate::ui_character_sheet::trait_description(&def.description, lang::tr("ui.compendium.resident")));
    let mut jump = None;
    let mut conflicts = traits.iter().enumerate().filter(|(_, other)|
        def.excludes.contains(&other.uri) || other.excludes.contains(&def.uri)).peekable();
    if conflicts.peek().is_some() {
        heading(ui, lang::tr("ui.compendium.conflicts"));
        for (i, _) in conflicts { entry_link(ui, world, Entry::Trait(i), &mut jump); }
    }
    heading(ui, lang::tr("ui.compendium.holders"));
    let mut holders = world.citizens.iter().filter(|c| c.owner == world.viewer && c.has_trait_uri(&def.uri)).peekable();
    if holders.peek().is_none() { ui.label(lang::tr("ui.compendium.none")); }
    for c in holders {
        if link(ui, &c.name, lang::tr("ui.compendium.locate_citizen")) { jump = Some(Jump::Citizen(c.id)); }
    }
    jump
}

//标题和页签固定在页首，长列表只滚动下方正文。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    entry: Entry, section: &mut Section, notice: &mut String) -> Option<Jump> {
    ui.visuals_mut().override_text_color = Some(INK);
    ui.style_mut().override_font_id = Some(egui::FontId::proportional(16.0));
    ui.spacing_mut().item_spacing = vec2(10.0, 9.0);
    let (name, uri, _) = entry.info(world);
    ui.horizontal(|ui| {
        let (r, _) = ui.allocate_exact_size(Vec2::splat(64.0), Sense::hover());
        entry.icon(ui, tex, assets, world, r);
        ui.vertical(|ui| {
            ui.label(egui::RichText::new(name).font(control_font(23.0)).color(OCHRE));
            if let Some((namespace, _)) = uri.split_once(':') {
                ui.label(egui::RichText::new(namespace).size(14.0)).on_hover_text(uri);
            }
        });
    });
    if let Entry::Item(_) = entry {
        let width = (ui.available_width() - 2.0 * ui.spacing().item_spacing.x) / 3.0;
        ui.horizontal(|ui| {
            for (part, key) in [(Section::Overview, "ui.compendium.overview"),
                (Section::Make, "ui.compendium.make"), (Section::Uses, "ui.compendium.uses")] {
                if skin_button(ui, tex, assets, lang::tr(key), vec2(width, 39.0), *section == part).clicked() {
                    *section = part;
                    notice.clear();
                }
            }
        });
    }
    ui.separator();
    if let Entry::Item(id) = entry && *section == Section::Uses {
        return recipes::uses(ui, tex, assets, world, id);
    }
    ScrollArea::vertical().id_salt(("detail", entry, *section)).auto_shrink([false, false]).show(ui, |ui| {
        ui.add_space(4.0);
        match entry {
            Entry::Trait(i) => trait_details(ui, world, i),
            Entry::Crop(i) => {
                let crop = &world.crops.items[i];
                ui.label(&crop.description);
                let known = if world.crop_known(world.viewer, &crop.key) { "ui.compendium.known" } else { "ui.compendium.locked" };
                ui.label(lang::tr(known));
                ui.label(lang::trf("ui.compendium.farmer", &[format_args!("{}", crop.level_requirement)]));
                heading(ui, lang::tr("ui.compendium.harvest"));
                let mut jump = None;
                entry_link(ui, world, Entry::Item(crop.drop_resource), &mut jump);
                jump
            }
            Entry::Item(id) if *section == Section::Overview => item(ui, tex, assets, world, id, notice),
            Entry::Item(id) => recipes::make(ui, world, id),
        }
    }).inner
}
