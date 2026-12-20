mod bonuses;
mod inventory;
mod journal;
mod market;
mod overview;
mod titan;

use super::skin;
use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{WindowPosition, game_window, skin_tab};
use egui::{Align2, Color32, Context, Rect, Sense, Ui, Vec2, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{CitizenRace, GameWorld, MoodBand, PlayerCommand};

const GOLD: Color32 = Color32::from_rgb(254, 219, 23);
const FULL_TIP: &str = "城镇库存已满。消耗或出售物品后，居民会继续采集、收割和检查陷阱。";

//概览短时复用上次口粮统计，切换城镇或回到更早的存档时重算。
fn food_outlook(ui: &Ui, world: &GameWorld, owner: u8) -> sh_sim::survival::FoodOutlook {
    let key = egui::Id::new(("town_meals", world.world_seed, owner));
    let now = ui.input(|i| i.time);
    if let Some((at, tick, food)) = ui.data(|d| d.get_temp::<(f64, u64, sh_sim::survival::FoodOutlook)>(key))
        && tick <= world.tick_count && (0.0..0.5).contains(&(now - at)) {
        return food;
    }
    let food = world.food_outlook(owner);
    ui.data_mut(|d| d.insert_temp(key, (now, world.tick_count, food)));
    food
}

//城镇信息和页签固定在顶部，各页的内容独立滚动。
pub fn draw_original_town_window(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    state: &mut UiState,
    owner: u8,
    actions: &mut UiActions,
) {
    if !state.show_town_panel { return; }
    let mut open = true;
    game_window(
        ctx, tex, assets, "stonehearth_town_overview", "城镇概览",
        vec2(750.0, 650.0), WindowPosition::CenteredDrag, &mut open,
        |ui, tex| {
            let body = ui.available_rect_before_wrap();
            let tabs = Rect::from_min_size(body.min + vec2(3.0, 96.0), vec2(body.width() - 6.0, 42.0));
            let well = Rect::from_min_max(pos2(body.left(), tabs.bottom() - 2.0), body.max);
            skin::well(ui, tex, assets, well);
            header(ui, tex, assets, body, world, owner);
            skin::region(ui, tabs, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 3.0;
                    let story = sh_assets::i18n::t("ui.town.campaigns");
                    let has_market = world.resources.encounters.market.is_some();
                    let width = if has_market { (ui.available_width() - 15.0) / 6.0 } else { 121.0 };
                    for (tab, label) in ["城镇总览", "库存", "日志", "加成", story.as_str(), "集市"].into_iter()
                        .take(if has_market { 6 } else { 5 }).enumerate() {
                        let tab = tab as u8;
                        let response = skin_tab(ui, tex, assets, label, vec2(width, 40.0), state.town_tab == tab);
                        if response.clicked() && state.town_tab != tab {
                            state.town_tab = tab;
                            state.journal_day = None;
                            actions.small_click = true;
                        }
                        if tab == 1 && world.town(owner).inventory_full() {
                            let icon = Rect::from_min_size(response.rect.right_top() + vec2(-27.0, 2.0), Vec2::splat(24.0));
                            skin::picture(ui, tex, assets, "stonehearth/ui/common/status_helper/images/error_icon.png", icon);
                            response.on_hover_text(FULL_TIP);
                        }
                    }
                });
            });
            skin::region(ui, well.shrink(12.0), |ui| {
                match state.town_tab {
                    1 => inventory::draw(ui, tex, assets, world, state, owner, actions),
                    2 => journal::draw(ui, tex, assets, world, state, owner, actions),
                    tab => {
                        egui::ScrollArea::vertical().id_salt(("town", tab)).auto_shrink([false, false]).show(ui, |ui| {
                            match tab {
                                0 => overview::draw(ui, tex, assets, world, state, owner, actions),
                                3 => bonuses::draw(ui, tex, assets, world, owner),
                                5 => market::draw(ui, tex, assets, world, state, owner, actions),
                                _ => draw_campaigns(ui, tex, assets, world, owner, actions),
                            }
                        });
                    }
                }
            });
        },
    );
    if !open {
        state.show_town_panel = false;
        state.journal_day = None;
        actions.closed_menu = true;
    }
}

//城镇和移民报告共用士气中位数，偶数人口取中间两档均值后四舍五入。
pub(crate) fn town_mood(world: &GameWorld, owner: u8) -> MoodBand {
    let mut moods: Vec<_> = world.citizens.iter()
        .filter(|c| c.owner == owner && c.race != CitizenRace::Construct)
        .map(|c| c.mood_band(&world.resources) as usize).collect();
    moods.sort_unstable();
    let n = moods.len();
    let middle = if n == 0 { 2 } else { (moods[(n - 1) / 2] + moods[n / 2]).div_ceil(2) };
    [MoodBand::Depressed, MoodBand::Gloomy, MoodBand::Content, MoodBand::Cheerful, MoodBand::Ecstatic][middle]
}

//显示本城的职业分布、等级和士气旗。
fn header(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, body: Rect, world: &GameWorld, owner: u8) {
    let mut counts = [0usize; 3];
    for c in world.citizens.iter().filter(|c| c.owner == owner && c.race != CitizenRace::Construct) {
        counts[if c.job.is_combat() { 2 } else if c.job.is_crafter(&world.resources) { 1 } else { 0 }] += 1;
    }
    let n = counts.iter().sum::<usize>();
    let band = town_mood(world, owner);
    let name = world.players.iter().find(|p| p.player_id == owner).map_or(&world.town_name, |p| &p.town_name);
    let title = Rect::from_min_size(body.min + vec2(10.0, 8.0), vec2(body.width() - 335.0, 28.0));
    let tier = world.city_tier(owner);
    skin::caption(ui, title, Align2::LEFT_CENTER, &format!("{}级城镇  ·  {} 名居民", tier, n), 18.0, Color32::from_rgb(239, 214, 165));
    let name_rect = Rect::from_min_size(title.left_bottom(), vec2(title.width(), 49.0));
    skin::caption(ui, name_rect, Align2::LEFT_CENTER, name, 34.0, Color32::WHITE);
    ui.interact(name_rect, ui.id().with("name"), Sense::hover()).on_hover_text(name);
    for (i, (icon, label)) in [("worker", "工人及其他职业"), ("crafter", "工匠"), ("soldier", "战斗职业")].into_iter().enumerate() {
        let r = Rect::from_min_size(body.right_top() + vec2(-316.0 + i as f32 * 70.0, 9.0), Vec2::splat(70.0));
        skin::picture(ui, tex, assets, &format!("stonehearth/ui/game/town/images/{icon}_count_bg.png"), r);
        skin::caption(ui, r, Align2::CENTER_CENTER, &counts[i].to_string(), 24.0, Color32::WHITE);
        ui.interact(r, ui.id().with(icon), Sense::hover()).on_hover_text(label);
    }
    let banner = Rect::from_min_size(body.right_top() + vec2(-80.0, -5.0), vec2(71.0, 140.0));
    skin::picture(ui, tex, assets, "stonehearth/ui/game/images/morale_banner.png", banner);
    let text = Rect::from_min_size(banner.min + vec2(0.0, 17.0), vec2(71.0, 22.0));
    skin::caption(ui, text, Align2::CENTER_CENTER, "士气", 15.0, Color32::WHITE);
    let face = Rect::from_min_size(banner.min + vec2(13.0, 48.0), Vec2::splat(45.0));
    skin::picture(ui, tex, assets, mood_icon(band), face);
    ui.interact(banner, ui.id().with("morale"), Sense::hover()).on_hover_text(
        format!("全镇士气 · {}\n居民平均心情 {:.0} / 100", band.label(), sh_sim::survival::morale_for(world, owner)));
}

//居民表与城镇旗使用同一套五档士气原图。
pub(crate) fn mood_icon(band: MoodBand) -> &'static str {
    match band {
        MoodBand::Depressed => "stonehearth/data/buffs/mood/forlorn/forlorn.png",
        MoodBand::Gloomy => "stonehearth/data/buffs/mood/glum/glum.png",
        MoodBand::Content => "stonehearth/data/buffs/mood/content/content.png",
        MoodBand::Cheerful => "stonehearth/data/buffs/mood/merry/merry.png",
        MoodBand::Ecstatic => "stonehearth/data/buffs/mood/jubilant/jubilant.png",
    }
}

//战役剧情、实体敌营定位与终局泰坦入口。
fn draw_campaigns(
    ui: &mut Ui,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    world: &GameWorld,
    owner: u8,
    actions: &mut UiActions,
) {
    let c = &world.town(owner).story;
    ui.heading(sh_assets::i18n::t("ui.town.campaigns"));
    ui.label(format!("建城旗帜祝福：{}", world.town(owner).banner_buff.label()));
    let town = world.town(owner);
    ui.label(format!("本城军力 {} · 装备、工具和职业能力合计", world.town_military_strength(owner)));
    if let Some(day) = town.cheer_day {
        ui.label(format!("晨间祝福 · {}，次日六点更替", day.label()));
    }
    if let Some(wave) = town.town_progression.glory_wave {
        let count = world.hostiles.iter().filter(|h| h.wave_id == wave && h.hp > 0.0 && world.hostile_in_view(h)).count();
        ui.label(format!("荣耀挑战 · 视野内有 {count} 名亡灵。放弃本轮不提升荣耀。"));
    } else if town.town_progression.glory_level > 511 {
        ui.label("荣耀挑战已全部完成。");
    }
    ui.label(format!(
        "已清剿敌营：{} 座   ·   已斩杀 Boss：{} 名   ·   营地小猫：{}",
        c.camps_cleared,
        c.bosses_defeated,
        if c.visits.cats_active() { "正在拜访" } else { "暂未到访" }
    ));
    ui.separator();

    let gw = match c.goblin_war {
        sh_sim::GoblinWarStage::NotStarted | sh_sim::GoblinWarStage::RaidCampActive => world.tribute_status(owner),
        sh_sim::GoblinWarStage::ForwardScoutsPending => "酋长已倒下，留意前锋狼群的动向",
        sh_sim::GoblinWarStage::ForwardScoutsActive => "第二幕：前锋狼笼哨站交战中",
        sh_sim::GoblinWarStage::OgoPending => "奥戈大军集结中",
        sh_sim::GoblinWarStage::OgoInvasionActive => world.expedition_status(owner),
        sh_sim::GoblinWarStage::Completed => "哥布林战争已结束",
    };
    let ow = world.khan_status(owner);
    let am = match c.amberstone {
        sh_sim::AmberstoneStage::NotStarted => "未开始（二级城镇开放）",
        sh_sim::AmberstoneStage::Waiting => "等待下次来访",
        sh_sim::AmberstoneStage::WaitingForDawn => "等待清晨四点",
        sh_sim::AmberstoneStage::Pursuit => "阻止追赶兔人的狗头人",
        sh_sim::AmberstoneStage::Charging => "安放并守护充能基座",
        sh_sim::AmberstoneStage::HoodedVisitorSent => "查看氏族来信",
        sh_sim::AmberstoneStage::EnvoyRequestSent => "履行氏族委托",
        sh_sim::AmberstoneStage::AwaitingDispatch => "打开任务选择居民",
        sh_sim::AmberstoneStage::FinalTrialSent => "居民外派中",
        sh_sim::AmberstoneStage::Housing => "为两名兔人准备住所",
    };
    let tg = match world.titan_stage(owner) {
        sh_sim::TitanGaryStage::Locked if world.titan_summoner(owner).is_some() => "琥珀石巨弩已部署，可召唤泰坦",
        sh_sim::TitanGaryStage::Locked => "战酋落败后答复泰坦委托，或摆放琥珀石巨弩",
        sh_sim::TitanGaryStage::GongReady if world.titan_summoner(owner).is_some() => "召唤装置已就绪",
        sh_sim::TitanGaryStage::GongReady => "请从家具面板放置战锣或巨弩",
        sh_sim::TitanGaryStage::Active => "风暴中，消灭腐化生物并清除邪根",
        sh_sim::TitanGaryStage::Defeated => "风暴平息，居民长期心情 +12",
    };
    ui.label(format!("• 哥布林战争：{gw}"));
    if let Some((n, total)) = world.tribute_raid_progress(owner) {
        ui.label(format!("  酋长已派出 {n} / {total} 波掠夺队"));
    }
    ui.label(format!("• 老可汗兽人战争：{ow}"));
    let relations = match c.amberstone_progress.stage {
        0 => "初遇", 1 => "往来", 10 => "朋友", 20 => "结盟",
        30 => "地术研修", 40 => "工艺交流", _ => "共同抗敌",
    };
    ui.label(format!("• 琥珀石氏族 · {relations} · 声望 {} · {am}", c.amberstone_progress.reputation));
    if c.amberstone == sh_sim::AmberstoneStage::Charging {
        ui.label(format!("  水晶充能 {}/70 · 安放后每小时增加 2 点", c.amberstone_progress.charge));
    }
    if c.amberstone == sh_sim::AmberstoneStage::Housing {
        if let Some(h) = world.amberstone_housing(owner) {
            ui.label(format!("  {} 格内可达空床 {}/{} · 魅力 {:.1}/{}", h.radius, h.beds.len(), h.required, h.appeal, h.min_appeal));
            ui.horizontal_wrapped(|ui| {
                let locate = crate::ui_game_skin::skin_button(ui, tex, assets, "定位定居基座", Vec2::new(160.0, 32.0), false);
                if locate.on_hover_text("只计算从营地能走到床边、未占用且未分配的居民床。旅客床和准备搬走或拆除的床不计入。").clicked() {
                    actions.focus_pos = Some(h.pos);
                    actions.clicked_ui = true;
                    actions.small_click = true;
                }
                if !h.has_entry {
                    ui.colored_label(GOLD, "营地旁没有可供迁入的落脚点");
                } else if !h.unreachable.is_empty() {
                        let key = ui.id().with(("blocked_bed", h.pedestal));
                    let previous = ui.data(|d| d.get_temp::<u32>(key));
                    let next = h.unreachable.iter().position(|&(id, _)| Some(id) == previous)
                        .map_or(0, |index| (index + 1) % h.unreachable.len());
                    let label = format!("定位受阻床位 {}/{}", next + 1, h.unreachable.len());
                    if crate::ui_game_skin::skin_button(ui, tex, assets, &label, vec2(190.0, 32.0), false)
                        .on_hover_text("检查床边空位、门锁和楼梯。再次点击可查看下一张床。").clicked() {
                        let (id, pos) = h.unreachable[next];
                        ui.data_mut(|d| d.insert_temp(key, id));
                        actions.focus_pos = Some(pos);
                        actions.select_target = Some(crate::ui::SelectedTarget::Furniture(id));
                        actions.clicked_ui = true;
                        actions.small_click = true;
                    }
                }
            });
        } else {
            ui.label("  请先放置氏族赠送的定居基座");
        }
    }
    ui.label(format!("• 终局·腐化泰坦　{tg}"));
    if let Some(guard) = c.visits.dragon_guard.filter(|g| g.visible()) {
        use sh_sim::campaigns_visitors::DragonGuard;
        if guard.fighting() {
            let enemies = world.hostiles.iter().filter(|h| h.wave_id == guard.wave && h.hp > 0.0 && world.hostile_in_view(h)).count();
            ui.label(format!("龙王守卫 · 视野内有 {enemies} 名亡灵，限时 {:.1} 小时", guard.hours_left(world)));
            let gate = guard.gate_hp.map_or_else(|| "城门已破".into(), |hp| format!("闸门 {hp:.0}/{:.0}", DragonGuard::GATE_HEALTH));
            ui.label(format!("{gate} · 龙王 {:.0}/{:.0} · 请保护龙蛋", guard.king_hp, DragonGuard::KING_HEALTH));
        } else {
            ui.label("追兵已清除 · 龙王正在托付铜色幼龙");
        }
        ui.horizontal_wrapped(|ui| {
            for (text, point) in [("定位闸门", guard.gate), ("定位龙王", guard.king), ("定位铜龙蛋", guard.egg)] {
                if crate::ui_game_skin::skin_button(ui, tex, assets, text, Vec2::new(120.0, 32.0), false).clicked() {
                    actions.focus_pos = Some(glam::Vec3::from_array(point));
                    actions.clicked_ui = true;
                }
            }
        });
    }

    titan::draw(ui, tex, assets, world, owner, actions);
    if let Some(furniture_id) = world.titan_summoner(owner) {
        ui.add_space(6.0);
        if crate::ui_game_skin::skin_button(
            ui,
            tex,
            assets,
            if world.furniture.iter().any(|f| f.id == furniture_id && f.uri == sh_sim::campaigns_titan::GONG) {
                "敲响兽人战锣，召唤腐化泰坦"
            } else { "通过琥珀石巨弩召唤腐化泰坦" },
            Vec2::new(340.0, 36.0),
            false,
        )
        .clicked()
        {
            actions.player_commands.push(PlayerCommand::SummonTitan { furniture_id });
            actions.clicked_ui = true;
        }
    }

    ui.add_space(10.0);
    let camps = world.known_enemy_camps();
    let count = camps.clone().count();
    ui.heading(format!("已发现的敌方营地 ({count})"));
    if count == 0 {
        ui.weak("尚未发现活跃的敌方营地。");
    }
    for camp in camps {
        let alive = world.visible_camp_guards(camp.id);
        ui.horizontal(|ui| {
            let status = if camp.peaceful_truce { "停火中" } else { "敌对" };
            ui.label(format!(
                "⛺ {} [{status}] · 可见守军 {alive} 名 · 悬赏 {}G",
                camp.name, camp.reward_gold
            ));
            if ui.small_button("定位镜头").clicked() {
                actions.focus_pos = Some(glam::Vec3::from_array(camp.center));
                actions.small_click = true;
            }
            if !camp.peaceful_truce {
                ui.menu_button("清剿营地", |ui| {
                    let mut available = false;
                    for party in &town.parties {
                        if !world.citizens.iter().any(|c| c.owner == owner && c.party == Some(party.index) && !c.is_incapacitated()) {
                            continue;
                        }
                        available = true;
                        if ui.button(&party.name).clicked() {
                            actions.player_commands.push(PlayerCommand::AttackCamp {
                                party_idx: party.index, citizen_id: None, camp_id: camp.id, part: None,
                            });
                            actions.select_target = Some(crate::ui::SelectedTarget::Party(party.index));
                            actions.small_click = true;
                            ui.close_menu();
                        }
                    }
                    if !available { ui.weak("请先将战士编入小队"); }
                });
            }
        });
    }
}
