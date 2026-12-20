use super::*;
use sh_assets::i18n::resolve_text;
use sh_sim::shop::{MarketChoice, MarketNotice, MarketPriority};

//偏好只向房主提交选择，显示值沿用本城最新的权威状态。
fn choose(actions: &mut UiActions, choice: MarketChoice) {
    actions.player_commands.push(PlayerCommand::SetMarketPreference { choice });
    actions.small_click = true;
    actions.clicked_ui = true;
}

//来客、摊位和营业进度均按城镇归属展示。
pub(super) fn draw(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld,
    state: &mut UiState, owner: u8, actions: &mut UiActions) {
    let Some(market) = &world.resources.encounters.market else { return };
    let prefs = world.market_preferences(owner);
    let (n, scheduled, pending) = world.market_outlook(owner);
    let [open, close] = market.hours;
    let mut stalls = [0; 3];
    let mut exclusive = std::collections::BTreeSet::new();
    for f in world.furniture.iter().filter(|f| f.owner == owner && f.built && !f.should_restock) {
        if let Some(&tier) = market.stalls.get(&f.uri) { stalls[usize::from(tier - 1)] += 1; }
        else if let Some(kind) = world.resources.find(&f.uri) { exclusive.insert(kind); }
    }
    ui.colored_label(GOLD, format!("营业时间  {open:02}:00 至 {close:02}:00    预计 {}–{} 人    今日安排 {scheduled} 人    途中 {pending} 人",
        n.floor() as u8, n.ceil() as u8));
    ui.label(format!("普通摊位    一级 {}    二级 {}    三级 {}", stalls[0], stalls[1], stalls[2]));
    if market.bad_weather.contains(&world.weather) {
        ui.label("当前天气不宜行商，开市时不会安排新的商队。");
    } else if stalls == [0; 3] {
        ui.label("没有可用摊位的城镇，营火旁最多接待一位普通商人。");
    }
    for shop in world.traders.iter().filter(|t| t.owner == owner && t.merchant.is_some()) {
        ui.horizontal(|ui| {
            if ui.button("交易").clicked() {
                state.active_shop_trader_id = Some(shop.id);
                actions.clicked_ui = true;
            }
            ui.strong(&shop.shop_name);
            if let (Some(town), Some(name)) = (&shop.origin, &shop.artisan) {
                ui.label(format!("{town} · {name}"));
            }
            if shop.market { ui.label(format!("还有 {:.1} 小时收摊", shop.remaining_hours)); }
            ui.colored_label(GOLD, format!("{} 枚金币", shop.shopkeeper_gold));
        });
    }
    ui.horizontal(|ui| {
        ui.label("来访通知");
        for (n, label) in [(MarketNotice::All, "全部"), (MarketNotice::Exclusive, "仅专属"), (MarketNotice::None, "关闭")] {
            if ui.selectable_label(n == prefs.notice, label).clicked() { choose(actions, MarketChoice::Notice(n)); }
        }
    });
    ui.separator();
    let used = prefs.used();
    let limits = world.market_limits(owner);
    ui.colored_label(GOLD, format!("下次开市    暂停 {}/{}    鼓励 {}/{}    鼓励权重 ×{}", used[0], limits[0],
        used[1], limits[1], market.encouraged_weight));
    for c in &market.categories {
        let current = prefs.priority(&c.id);
        ui.push_id(&c.id, |ui| ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
            skin::picture(ui, tex, assets, &c.icon, rect);
            ui.add_sized(vec2(178.0, 30.0), egui::Label::new(resolve_text(&c.label)).truncate())
                .on_hover_text(resolve_text(&c.description));
            if world.city_tier(owner) < c.min_tier {
                ui.label(format!("城镇 {} 级开放", c.min_tier));
                return;
            }
            for (priority, text) in [(MarketPriority::Block, "暂停"), (MarketPriority::Normal, "正常"), (MarketPriority::Encourage, "鼓励")] {
                let index = usize::from(priority == MarketPriority::Encourage);
                let enabled = priority == current || priority == MarketPriority::Normal || used[index] < limits[index];
                ui.add_enabled_ui(enabled, |ui| {
                    if skin_tab(ui, tex, assets, text, vec2(92.0, 31.0), priority == current).clicked() && current != priority {
                        choose(actions, MarketChoice::Category { id: c.id.clone(), priority });
                    }
                });
            }
        }));
    }
    ui.separator();
    ui.colored_label(GOLD, "专属商队");
    for (id, entry) in &market.merchants {
        if entry.category.is_some() { continue; }
        let merchant = &world.resources.encounters.merchants[id];
        let Some(stall) = merchant.stall else { continue };
        let mut enabled = prefs.enabled(id);
        let name = resolve_text(&merchant.name);
        let cooldown = world.market_cooldown(owner, id);
        ui.horizontal(|ui| {
            if ui.checkbox(&mut enabled, name).changed() {
                choose(actions, MarketChoice::Exclusive { id: id.clone(), enabled });
            }
            if !exclusive.contains(&stall) { ui.weak(format!("需建造{}", world.resources.get(stall).display_name)); }
            else if cooldown > 0 { ui.weak(format!("还要休息 {cooldown} 天")); }
            else { ui.label("摊位已建成"); }
        });
    }
    if market.history.is_some() {
        ui.separator();
        let mut enabled = prefs.history;
        if ui.checkbox(&mut enabled, "允许本城参与过往城镇商贸").changed() {
            choose(actions, MarketChoice::History(enabled));
        }
        ui.weak("开启后，房主会在本机保存本城名称、工匠和代表作，其他城镇可能遇到这些商人。联机时还需房主开启。");
    }
}
