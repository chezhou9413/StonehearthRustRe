use sh_assets::i18n as lang;
mod placement;
pub use placement::draw_furniture_catalog_window;
pub(crate) use placement::{filter_workbenches, placement_search_id, show_stock};
pub(crate) use placement::WIDTH as PLACEMENT_WIDTH;

use crate::ui::{SelectedTarget, ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use egui::Context;
use sh_assets::AssetDatabase;
use sh_assets::building_template::{BuildMaterial, BuildVoxelKind};
use sh_sim::{GameWorld, KingdomKind};

//建筑部件的材质画刷页签。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Hash)]
pub enum MaterialStructureTab {
    #[default]
    Wall,
    Column,
    Floor,
    Roof,
    Voxel,
    Stairs,
}

impl MaterialStructureTab {
    //点选草图和吸管工具切到同一类材质。
    pub fn for_kind(kind: BuildVoxelKind) -> Self {
        match kind {
            BuildVoxelKind::Column => Self::Column,
            BuildVoxelKind::Wall => Self::Wall,
            BuildVoxelKind::Floor | BuildVoxelKind::Road => Self::Floor,
            BuildVoxelKind::Roof => Self::Roof,
            BuildVoxelKind::Block => Self::Voxel,
            BuildVoxelKind::Stairs => Self::Stairs,
        }
    }

    //材质面板和结构编辑器共用画刷分组。
    pub fn kind(self) -> BuildVoxelKind {
        match self {
            Self::Wall => BuildVoxelKind::Wall,
            Self::Column => BuildVoxelKind::Column,
            Self::Floor => BuildVoxelKind::Floor,
            Self::Roof => BuildVoxelKind::Roof,
            Self::Voxel => BuildVoxelKind::Block,
            Self::Stairs => BuildVoxelKind::Stairs,
        }
    }

    pub const ALL: [Self; 6] = [
        Self::Wall,
        Self::Column,
        Self::Floor,
        Self::Roof,
        Self::Voxel,
        Self::Stairs,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Self::Wall => lang::tr("ui.build.walls"),
            Self::Column => lang::tr("ui.build.platinum"),
            Self::Floor => lang::tr("ui.build.floor"),
            Self::Roof => lang::tr("ui.build.roof"),
            Self::Voxel => lang::tr("ui.build.diamonds"),
            Self::Stairs => lang::tr("ui.build.stairs"),
        }
    }
}

//按名称、使用记录、占地、结构用量或需要补齐的总件数浏览模板。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum TemplateSortMode {
    #[default]
    AlphaAsc,
    AlphaDesc,
    Recent,
    SmallFirst,
    MaterialsFirst,
    ShortageFirst,
}

impl TemplateSortMode {
    //显示排序按钮当前采用的顺序。
    pub fn label(self) -> &'static str {
        match self {
            Self::AlphaAsc => lang::tr("ui.build.name_z_2"),
            Self::AlphaDesc => lang::tr("ui.build.name_z"),
            Self::Recent => lang::tr("ui.build.recent_use"),
            Self::SmallFirst => lang::tr("ui.build.land_occupied_since_we_were"),
            Self::MaterialsFirst => lang::tr("ui.build.building_materials_scarce"),
            Self::ShortageFirst => lang::tr("ui.build.fewer_gaps"),
        }
    }

    //自定义与预设模板共用同一套排序。
    pub fn next(self) -> Self {
        match self {
            Self::AlphaAsc => Self::AlphaDesc,
            Self::AlphaDesc => Self::Recent,
            Self::Recent => Self::SmallFirst,
            Self::SmallFirst => Self::MaterialsFirst,
            Self::MaterialsFirst => Self::ShortageFirst,
            Self::ShortageFirst => Self::AlphaAsc,
        }
    }
}

//造价、配件、模板和材质按打开顺序记录，退出时可以逐一收起。
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum BuildDrawer {
    Templates,
    Fixtures(u8),
    Materials,
    Costs,
}

impl BuildDrawer {
    //同一份清单用图标、关闭按钮或 Esc 收起时播放相同的声音。
    pub(crate) fn sound(self) -> crate::audio::SfxKind {
        use crate::audio::SfxKind;
        match self {
            Self::Costs => SfxKind::BuildCost,
            Self::Templates => SfxKind::BuildMenu,
            Self::Fixtures(_) | Self::Materials => SfxKind::BuildButton,
        }
    }
}

//保存建筑草图的工具、材料与列表选择。
#[derive(Debug, Clone)]
pub struct CustomBuildConfig {
    pub wall_brush: String,
    pub column_brush: String,
    pub floor_brush: String,
    pub roof_brush: String,
    pub block_brush: String,
    pub stairs_brush: String,
    pub material_filter: BuildMaterial,
    pub material_tab: MaterialStructureTab,
    pub mixed_brush: bool,
    room_tab: MaterialStructureTab,
    wall_tab: MaterialStructureTab,
    roof_tab: MaterialStructureTab,
    pub before_eyedropper: ToolMode,
    pub material_kingdom_synced: Option<KingdomKind>,
    pub wall_height: i32,
    pub fuse_room: bool,
    pub with_roof: bool,
    pub with_door: bool,
    pub drawers: Vec<BuildDrawer>,
    //放大浏览独立于侧栏开合顺序，返回时恢复原有工作区。
    pub(crate) expanded_drawer: Option<BuildDrawer>,
    pub(crate) shortcut: Option<crate::settings::hotkeys::BuildKey>,
    pub show_locked_templates: bool,
    pub template_materials_ready: bool,
    pub template_fixtures_ready: bool,
    //门、窗、家具和装饰各自保留检索词与库存筛选。
    pub fixture_search: [String; 4],
    pub fixture_stock_only: [bool; 4],
    //只过滤放大色板，切换建材时沿用同一个色名或色号。
    pub material_search: String,
    pub template_sort: TemplateSortMode,
    pub recent_templates: Vec<String>,
    pub name_edit: Option<(Option<u32>, String)>,
    last_issue: Option<(u32, glam::IVec3)>,
    pub(crate) last_worker: Option<(u32, u32)>,
    pub notice: Option<(f64, String)>,
    //同一玩家一次只等待一张工地补单回执，避免反复点击重复提交。
    pub pending_restock: Option<u32>,
    pub restock_notice: Option<(u32, f64, String)>,
    pub wall_hint: Option<WallHint>,
    pub dimensions: Option<String>,
}

//只在选中的墙块刚换方向时绘制提示，不能拖拽。
#[derive(Clone, Copy, Debug)]
pub(crate) struct WallHint {
    pub until: f64,
    pub revision: u64,
    pub owner: u32,
    pub center: glam::Vec3,
    pub normal: glam::IVec3,
}

impl Default for CustomBuildConfig {
    fn default() -> Self {
        Self {
            wall_brush: "stonehearth:build:brushes:wall:wooden_wall".to_string(),
            column_brush: "#5A3D2D".to_string(),
            floor_brush: "stonehearth:build:brushes:pattern:wood_dark_diagonal".to_string(),
            roof_brush: "stonehearth:build:brushes:roof:wooden_peaked_roof".to_string(),
            block_brush: "#A59465".to_string(),
            stairs_brush: "#65573A".to_string(),
            material_filter: BuildMaterial::Wood,
            material_tab: MaterialStructureTab::Wall,
            mixed_brush: false,
            room_tab: MaterialStructureTab::Floor,
            wall_tab: MaterialStructureTab::Wall,
            roof_tab: MaterialStructureTab::Roof,
            before_eyedropper: ToolMode::Select,
            material_kingdom_synced: None,
            wall_height: 6,
            fuse_room: false,
            with_roof: false,
            with_door: false,
            drawers: Vec::new(),
            expanded_drawer: None,
            shortcut: None,
            show_locked_templates: false,
            fixture_search: Default::default(),
            fixture_stock_only: [false; 4],
            material_search: String::new(),
            template_materials_ready: false,
            template_fixtures_ready: false,
            template_sort: TemplateSortMode::AlphaAsc,
            recent_templates: Vec::new(),
            name_edit: None,
            last_issue: None,
            last_worker: None,
            notice: None,
            pending_restock: None,
            restock_notice: None,
            wall_hint: None,
            dimensions: None,
        }
    }
}

impl CustomBuildConfig {
    //受阻位置随施工变化，用上次定位的坐标找到下一个仍然受阻的位置。
    fn next_issue(&self, site: &sh_sim::ConstructionSite) -> usize {
        self.last_issue.filter(|(id, _)| *id == site.id)
            .and_then(|(_, cell)| site.unreachable_cells.iter().position(|p| *p == cell))
            .map_or(0, |i| (i + 1) % site.unreachable_cells.len())
    }

    //建筑面板与普通选中面板使用同一个定位顺序，撤离时优先提示居民姓名。
    pub(crate) fn issue_tip(&self, world: &GameWorld, site: &sh_sim::ConstructionSite) -> String {
        let index = self.next_issue(site);
        let cell = site.unreachable_cells[index];
        let count = site.unreachable_cells.len();
        if site.phase.evacuating() {
            let name = world.citizens.iter().find(|c| c.cell_pos() == cell).map_or(lang::tr("ui.build.citizens"), |c| c.name.as_str());
            lang::trf("ui.build.extraction_blocked_press_v_look", &[format_args!("{name}"), format_args!("{}", index + 1), format_args!("{count}")])
        } else {
            let clearing = site.phase == sh_sim::ConstructionPhase::Clearing
                || site.paused_resume_phase == Some(sh_sim::ConstructionPhase::Clearing);
            let label = if !clearing {
                lang::tr("ui.build.blocked_position")
            } else if !site.clear_nodes.is_empty() {
                lang::tr("ui.build.clear_barrier_points")
            } else if let Some(item) = world.dropped_items.iter().find(|d| d.cell == cell && d.stored_slot.is_none()
                && world.drop_owner(d) == Some(site.owner)) {
                world.resources.get(item.kind).display_name.as_str()
            } else { lang::tr("ui.build.base") };
            let reason = site.missing_reason.as_deref().unwrap_or(lang::tr("ui.build.check_surrounding_footholds_roads_leading"));
            lang::trf("ui.build.positioning_coordinates", &[format_args!("{label}"),
                        format_args!("{}", index + 1),
                        format_args!("{count}"),
                        format_args!("{reason}"),
                        format_args!("{}", cell.x),
                        format_args!("{}", cell.y),
                        format_args!("{}", cell.z)])
        }
    }

    //保持选中当前建筑，连续点击即可依次查看各个位置。
    pub(crate) fn focus_issue(&mut self, site: &sh_sim::ConstructionSite, actions: &mut UiActions) {
        let cell = site.unreachable_cells[self.next_issue(site)];
        self.last_issue = Some((site.id, cell));
        actions.focus_pos = Some(cell.as_vec3() + glam::Vec3::splat(0.5));
        actions.sfx.push(crate::audio::SfxKind::BuildSelect);
        actions.clicked_ui = true;
    }

    //同一排配件共用窗口位置，其余清单独立展开。
    pub fn open_drawer(&mut self, drawer: BuildDrawer) {
        self.drawers.retain(|old| *old != drawer && !matches!((old, drawer),
            (BuildDrawer::Fixtures(_), BuildDrawer::Fixtures(_))));
        self.drawers.push(drawer);
    }

    //只关掉目标清单，保留其他清单及其搜索内容。
    pub fn close_drawer(&mut self, drawer: BuildDrawer) {
        self.drawers.retain(|d| *d != drawer);
        if self.expanded_drawer == Some(drawer) { self.expanded_drawer = None; }
    }

    //开关清单会退出临时取色，保留正在使用的绘图工具。
    pub fn toggle_drawer(&mut self, drawer: BuildDrawer, tool: &mut ToolMode) {
        if *tool == ToolMode::BuildEyedropper { *tool = self.before_eyedropper; }
        if self.drawers.contains(&drawer) { self.close_drawer(drawer); }
        else { self.open_drawer(drawer); }
    }

    //房间、独立墙和屋顶分别记住最近选择的部位。只有一个部位的工具直接选中它。
    pub fn preferred_tab(&self, tabs: &[MaterialStructureTab]) -> MaterialStructureTab {
        use MaterialStructureTab::*;
        let saved = if tabs.contains(&Floor) { self.room_tab }
            else if tabs.contains(&Roof) { self.roof_tab } else { self.wall_tab };
        if tabs.contains(&saved) { saved } else { tabs[0] }
    }

    //只有主动点选页签才改变该类构件的偏好。
    pub fn remember_tab(&mut self, tabs: &[MaterialStructureTab], tab: MaterialStructureTab) {
        use MaterialStructureTab::*;
        if tabs.len() < 2 || tabs == MaterialStructureTab::ALL { return; }
        if tabs.contains(&Floor) { self.room_tab = tab; }
        else if tabs.contains(&Roof) { self.roof_tab = tab; }
        else { self.wall_tab = tab; }
    }

    //按王国的首选原料初始化画刷，楼板、立柱、方块和楼梯各取本页第一格。
    pub fn sync_kingdom_defaults(&mut self, kingdom: KingdomKind, assets: &AssetDatabase) {
        if self.material_kingdom_synced == Some(kingdom) { return; }
        self.material_kingdom_synced = Some(kingdom);
        let style = Self::style(kingdom, assets);
        self.wall_height = assets.building.default_wall_height;
        self.wall_brush.clone_from(&style.wall);
        self.roof_brush.clone_from(&style.roof);
        use MaterialStructureTab as Tab;
        for tab in [Tab::Floor, Tab::Column, Tab::Voxel, Tab::Stairs] {
            let first = &assets.brushes.palette(tab.kind(), style.material)[0];
            self.set_brush_for_tab(tab, first.uri.clone());
        }
        self.material_filter = self.brush_material(assets, self.material_tab);
    }

    //选区变化时只读取共用部位。加选时尽量保留正在编辑的部位。
    pub fn selection_materials(&mut self, draft: &crate::build_editor::BuildingDraft, assets: &AssetDatabase) {
        let count = draft.material_target_count();
        let tabs = draft.selected_material_tabs();
        self.mixed_brush = false;
        if count == 0 || tabs.is_empty() {
            self.close_drawer(BuildDrawer::Materials);
            return;
        }
        let tab = if count > 1 && tabs.contains(&self.material_tab) { self.material_tab }
            else { self.preferred_tab(tabs) };
        for &part in tabs {
            if let Some(brush) = draft.selected_brush(part) {
                self.set_brush_for_tab(part, brush.to_owned());
            } else if part == tab {
                self.mixed_brush = true;
            }
        }
        self.select_material_tab(assets, tab);
        self.open_drawer(BuildDrawer::Materials);
    }

    //切换构件时恢复它上次选中的画刷所属材质。
    pub fn select_material_tab(&mut self, assets: &AssetDatabase, tab: MaterialStructureTab) {
        self.material_tab = tab;
        self.material_filter = self.brush_material(assets, tab);
    }

    //色板与吸管共用相同的原料识别逻辑。
    pub fn brush_material(&self, assets: &AssetDatabase, tab: MaterialStructureTab) -> BuildMaterial {
        assets.brushes.material_for_brush(self.brush_for_tab(tab), tab.kind())
    }

    //获取构件下次绘制时的画刷。
    pub fn brush_for_tab(&self, tab: MaterialStructureTab) -> &str {
        match tab {
            MaterialStructureTab::Wall => &self.wall_brush,
            MaterialStructureTab::Column => &self.column_brush,
            MaterialStructureTab::Floor => &self.floor_brush,
            MaterialStructureTab::Roof => &self.roof_brush,
            MaterialStructureTab::Voxel => &self.block_brush,
            MaterialStructureTab::Stairs => &self.stairs_brush,
        }
    }

    //只替换目标构件的画刷。
    pub fn set_brush_for_tab(&mut self, tab: MaterialStructureTab, uri: String) {
        match tab {
            MaterialStructureTab::Wall => self.wall_brush = uri,
            MaterialStructureTab::Column => self.column_brush = uri,
            MaterialStructureTab::Floor => self.floor_brush = uri,
            MaterialStructureTab::Roof => self.roof_brush = uri,
            MaterialStructureTab::Voxel => self.block_brush = uri,
            MaterialStructureTab::Stairs => self.stairs_brush = uri,
        }
    }

    //界面和自动开门共用所属王国的建筑定义。
    pub fn style(kingdom: KingdomKind, assets: &AssetDatabase) -> &sh_assets::gameplay::BuildingStyle {
        match kingdom {
            KingdomKind::RayyasChildren => &assets.building.rayyas_children,
            KingdomKind::NorthernAlliance => &assets.building.northern_alliance,
            KingdomKind::Ascendancy => &assets.building.ascendancy,
        }
    }
}

//绘制蓝图设计器与王国模板库。
#[allow(clippy::too_many_arguments)]
pub fn draw_build_window(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    owner: u8,
    selected: Option<SelectedTarget>,
    settings: &crate::settings::GameSettings,
    top: f32,
    state: &mut UiState,
    tool: &mut ToolMode,
    actions: &mut UiActions,
) -> Option<crate::ui_build_designer::Notices> {
    if !state.designing(*tool) {
        state.custom_build.shortcut = None;
        state.custom_build.expanded_drawer = None;
        return None;
    }
    if let Some(open) = crate::ui_mods::panels::takeover(ctx, tex, assets, world, "stonehearth:ui:build", 0, "", actions) {
        if !open { state.activate_tool(tool, ToolMode::Select); }
        return None;
    }

    let kingdom = if owner == 0 {
        world.kingdom
    } else {
        world
            .players
            .iter()
            .find(|p| p.player_id == owner)
            .map_or(world.kingdom, |p| p.kingdom())
    };
    state.custom_build.sync_kingdom_defaults(kingdom, assets);

    crate::ui_build_designer::draw_building_designer_hud(
        ctx, tex, assets, world, owner, selected, settings, top, state, tool, actions,
    )
}

//修改工地时暂存上一个手绘草图和它的完整撤销记录。
pub(crate) struct SiteEdit {
    pub id: u32,
    pub remodel: Option<Remodel>,
    pub previous: Box<crate::build_editor::BuildingDraft>,
}

//记录打开房屋时的修订号和原位配件，用于核对工程量。
pub(crate) struct Remodel {
    pub revision: u32,
    pub installed: std::collections::HashMap<glam::IVec3, String>,
}

//手绘和改图均可先保留为待建蓝图。
pub(crate) enum SiteEditAction { Open(u32), Plan, Cancel }
