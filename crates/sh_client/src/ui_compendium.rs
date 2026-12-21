use egui::{Align2, Color32, Context, Rect, ScrollArea, Sense, Ui, Vec2, vec2};
use sh_assets::{AssetDatabase, i18n as lang, vanilla::MaterialMask};
use sh_sim::{GameWorld, ResourceId};

use crate::ui::{ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{WindowPosition, control_font, fitted_modal, game_window, skin_button, skin_tab, window_content};
use crate::ui_hud::skin;

mod details;
mod recipes;
use details::Jump;

const INK: Color32 = Color32::from_rgb(48, 32, 19);
const OCHRE: Color32 = Color32::from_rgb(150, 59, 10);

//物品按实际用途分类，同一件物品可以同时出现在多个分类中。
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
enum Tab {
    #[default]
    Items,
    Herbs,
    Food,
    Furniture,
    Equipment,
    Crops,
    Traits,
}

//条目只保存本轮加载的目录编号，显示名称和图标始终取自合并后的定义。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Entry {
    Item(ResourceId),
    Crop(usize),
    Trait(usize),
}

impl Entry {
    //原始标识可区分同名的本体和模组条目。
    fn info(self, world: &GameWorld) -> (&str, &str, Option<&str>) {
        match self {
            Self::Item(id) => {
                let item = world.resources.get(id);
                (&item.display_name, &item.uri, item.icon_path.as_deref())
            }
            Self::Crop(i) => {
                let crop = &world.crops.items[i];
                (&crop.display_name, &crop.uri, crop.icon_path.as_deref())
            }
            Self::Trait(i) => {
                let def = &world.resources.vanilla.as_ref().unwrap().traits_thoughts.traits[i];
                (&def.display_name, &def.uri, def.icon_path.as_deref())
            }
        }
    }

    //只加载当前可见条目的贴图，保留原图比例。
    fn icon(self, ui: &Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, rect: Rect) {
        if let Some(path) = self.info(world).2
            && let Some(texture) = tex.get_or_load_icon(ui.ctx(), assets, path) {
            skin::icon(ui, &texture, rect, Color32::WHITE);
        }
    }
}

//返回时还原分类、搜索条件和详情页，目录列表不随历史记录复制。
#[derive(Clone, Default)]
struct Page {
    tab: Tab,
    query: String,
    selected: Option<Entry>,
    section: Section,
    scroll: f32,
}

//物品属性、制作方法和原料用途独立滚动。
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
enum Section {
    #[default]
    Overview,
    Make,
    Uses,
}

impl Page {
    //搜索同时接受名称、资源标识和物品短名，多个词须全部命中。
    fn filter(&self, world: &GameWorld) -> Vec<Entry> {
        let mut rows: Vec<_> = match self.tab {
            Tab::Traits => world.resources.vanilla.iter()
                .flat_map(|data| (0..data.traits_thoughts.traits.len()).map(Entry::Trait)).collect(),
            Tab::Crops => (0..world.crops.items.len()).map(Entry::Crop).collect(),
            tab => world.resources.items.iter().filter(|item| {
                let meta = &item.meta;
                match tab {
                    Tab::Herbs => meta.consumable_heal.is_some()
                        || meta.material_mask.intersects(MaterialMask(MaterialMask::HERB | MaterialMask::HEALING_ITEM)),
                    Tab::Food => meta.food.is_some() || meta.material_mask.intersects(MaterialMask(MaterialMask::FOOD)),
                    Tab::Furniture => meta.furniture.is_some(),
                    Tab::Equipment => meta.equipment.is_some(),
                    _ => true,
                }
            }).map(|item| Entry::Item(item.id)).collect(),
        };
        let query = self.query.trim().to_lowercase();
        if !query.is_empty() {
            rows.retain(|&entry| {
                let (name, uri, _) = entry.info(world);
                let key: &str = match entry {
                    Entry::Item(id) => &world.resources.get(id).key,
                    Entry::Crop(i) => &world.crops.items[i].key,
                    Entry::Trait(_) => "",
                };
                let terms = format!("{name} {uri} {key}").to_lowercase();
                query.split_whitespace().all(|term| terms.contains(term))
            });
        }
        rows.sort_unstable_by_key(|entry| {
            let (name, uri, _) = entry.info(world);
            (name, uri)
        });
        rows
    }
}

//目录仅在分类或搜索条件变化时重建。
#[derive(Default)]
pub(crate) struct Compendium {
    pub open: bool,
    page: Page,
    rows: Option<Vec<Entry>>,
    back: Vec<Page>,
    forward: Vec<Page>,
    restore_scroll: bool,
    reveal: bool,
    notice: String,
}

impl Compendium {
    //切换目录后按当前搜索词重建索引，原目录内跳转复用已排序的条目。
    fn replace(&mut self, next: Page) -> Page {
        if next.tab != self.page.tab || next.query != self.page.query { self.rows = None; }
        self.notice.clear();
        self.restore_scroll = true;
        std::mem::replace(&mut self.page, next)
    }

    //主动翻页后舍弃旧的前进路径。
    fn visit(&mut self, next: Page) {
        let old = self.replace(next);
        if old.selected.is_some() { self.back.push(old); }
        self.forward.clear();
    }

    //关联条目不在当前结果中时，转到它所属的完整目录。
    fn follow(&mut self, target: Entry) {
        if self.page.selected == Some(target) { return; }
        let mut next = if self.rows.as_ref().is_some_and(|rows| rows.contains(&target)) {
            self.page.clone()
        } else {
            let tab = match target {
                Entry::Item(_) => Tab::Items,
                Entry::Crop(_) => Tab::Crops,
                Entry::Trait(_) => Tab::Traits,
            };
            Page { tab, ..Page::default() }
        };
        next.selected = Some(target);
        next.section = Section::Overview;
        self.visit(next);
        self.reveal = true;
    }

    //翻页按钮固定在搜索栏上方，不随目录滚动。
    fn navigation(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, actions: &mut UiActions) {
        ui.horizontal(|ui| {
            for (back, key) in [(true, "ui.compendium.back"), (false, "ui.compendium.forward")] {
                let history = if back { &mut self.back } else { &mut self.forward };
                let response = ui.add_enabled_ui(!history.is_empty(), |ui|
                    skin_button(ui, tex, assets, lang::tr(key), vec2(83.0, 35.0), false)).inner;
                if response.clicked() && let Some(next) = history.pop() {
                    let old = self.replace(next);
                    if back { self.forward.push(old); } else { self.back.push(old); }
                    self.reveal = false;
                    actions.small_click = true;
                }
            }
        });
    }

    //只绘制可见行。访问链接时居中目标，返回时恢复原先的滚动位置。
    fn index(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, actions: &mut UiActions) {
        self.navigation(ui, tex, assets, actions);
        let old = self.page.query.clone();
        let width = ui.available_width();
        skin::search(ui, tex, assets, &mut self.page.query, lang::tr("ui.compendium.search"), width);
        if old != self.page.query {
            self.page.selected = None;
            self.page.section = Section::Overview;
            self.page.scroll = 0.0;
            self.restore_scroll = true;
            self.rows = None;
            self.forward.clear();
            self.notice.clear();
        }
        if self.rows.is_none() {
            let rows = self.page.filter(world);
            if self.page.selected.is_none() { self.page.selected = rows.first().copied(); }
            self.rows = Some(rows);
        }
        let rows = self.rows.as_deref().unwrap();
        if rows.is_empty() { return; }
        let count = lang::trf("ui.compendium.total", &[format_args!("{}", rows.len())]);
        ui.label(egui::RichText::new(count).font(control_font(15.0)).color(OCHRE));
        const HEIGHT: f32 = 48.0;
        ui.spacing_mut().item_spacing.y = 3.0;
        let mut list = ScrollArea::vertical().id_salt("index").auto_shrink([false, false]);
        if std::mem::take(&mut self.reveal) && let Some(i) = rows.iter().position(|&e| Some(e) == self.page.selected) {
            let step = HEIGHT + ui.spacing().item_spacing.y;
            self.page.scroll = ((i as f32 + 0.5) * step - ui.available_height() * 0.5).max(0.0);
        }
        if std::mem::take(&mut self.restore_scroll) { list = list.vertical_scroll_offset(self.page.scroll); }
        let mut clicked = None;
        let output = list.show_rows(ui, HEIGHT, rows.len(), |ui, range| {
            for &entry in &rows[range] {
                let (r, resp) = ui.allocate_exact_size(vec2(ui.available_width(), HEIGHT), Sense::click());
                let (name, uri, _) = entry.info(world);
                let selected = self.page.selected == Some(entry);
                if selected || resp.hovered() {
                    let alpha = if selected { 52 } else { 24 };
                    ui.painter().rect_filled(r, 3.0, Color32::from_rgba_unmultiplied(145, 68, 7, alpha));
                }
                if selected { ui.painter().rect_filled(r.with_max_x(r.left() + 3.0), 1.0, OCHRE); }
                entry.icon(ui, tex, assets, world, Rect::from_min_size(r.min + vec2(7.0, 5.0), Vec2::splat(38.0)));
                let line = r.with_min_x(r.left() + 53.0).with_max_x(r.right() - 5.0);
                let mut job = egui::text::LayoutJob::simple(name.to_owned(), control_font(16.0), INK, line.width());
                job.wrap.max_rows = 2;
                let text = ui.painter().layout_job(job);
                let origin = line.left_center() - vec2(0.0, text.size().y * 0.5);
                ui.painter().with_clip_rect(line.intersect(ui.clip_rect())).galley(origin, text, INK);
                let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(format!("{name}\n{uri}"));
                if !selected && crate::ui_build_designer::list_clicked(&resp) { clicked = Some(entry); }
            }
        });
        self.page.scroll = output.state.offset.y;
        if let Some(entry) = clicked {
            self.visit(Page { selected: Some(entry), section: Section::Overview, ..self.page.clone() });
            actions.small_click = true;
        }
    }

    //左页留给检索与历史，右页给配方名称和用料预留更宽的行。
    fn pages(&mut self, ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, actions: &mut UiActions)
        -> Option<Jump> {
        ui.spacing_mut().item_spacing = vec2(7.0, 8.0);
        let tabs = [
            (Tab::Items, "ui.compendium.items"), (Tab::Herbs, "ui.compendium.herbs"),
            (Tab::Food, "ui.compendium.food"), (Tab::Furniture, "ui.compendium.furniture"),
            (Tab::Equipment, "ui.compendium.equipment"), (Tab::Crops, "ui.compendium.crops"),
            (Tab::Traits, "ui.compendium.traits"),
        ];
        let w = (ui.available_width() - 6.0 * ui.spacing().item_spacing.x) / 7.0;
        ui.horizontal(|ui| {
            for (tab, key) in tabs {
                let active = self.page.tab == tab;
                if skin_tab(ui, tex, assets, lang::tr(key), vec2(w, 42.0), active).clicked() && !active {
                    self.visit(Page { tab, ..Page::default() });
                    actions.small_click = true;
                }
            }
        });
        let rect = ui.available_rect_before_wrap();
        ui.allocate_rect(rect, Sense::hover());
        skin::picture(ui, tex, assets, "stonehearth/ui/root/css/images/book/cover.png", rect);
        let fold = rect.left() + rect.width() * 0.38;
        let left = skin::book_page(ui, tex, assets, rect.with_max_x(fold), true);
        let right = skin::book_page(ui, tex, assets, rect.with_min_x(fold), false);
        skin::region(ui, left, |ui| self.index(ui, tex, assets, world, actions));
        let mut jump = None;
        skin::region(ui, right, |ui| {
            if let Some(entry) = self.page.selected {
                jump = details::draw(ui, tex, assets, world, entry, &mut self.page.section, &mut self.notice);
            } else {
                ui.painter().text(right.center(), Align2::CENTER_CENTER, lang::tr("ui.compendium.empty"), control_font(18.0), INK);
            }
        });
        jump
    }
}

//从系统菜单打开时保持原来的暂停状态，快捷键打开时仍可操作地图。
pub(crate) fn draw(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, tool: &mut ToolMode, actions: &mut UiActions) {
    let book = &mut state.compendium;
    let screen = ctx.screen_rect().size();
    let size = vec2((screen.x - 48.0).clamp(1030.0, 1260.0), (screen.y - 96.0).clamp(690.0, 850.0));
    let title = lang::tr("ui.compendium.title");
    let mut jump = None;
    let mut pages = |ui: &mut Ui, tex: &mut UiTextures| jump = book.pages(ui, tex, assets, world, actions);
    let mut open = true;
    if state.show_esc_menu {
        let dismissed = fitted_modal(ctx, "sh_compendium_menu", size, |ui, _| {
            open = !window_content(ui, tex, assets, title, size, true, &mut pages);
        });
        open &= !dismissed;
    } else {
        game_window(ctx, tex, assets, "sh_compendium", title, size, WindowPosition::Centered, &mut open, pages);
    }
    book.open = open;
    if !open {
        actions.closed_menu = true;
    } else if let Some(target) = jump {
        target.follow(state, world, tool, actions);
    }
}
