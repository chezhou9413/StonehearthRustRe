use sh_assets::i18n as lang;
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
    ui.colored_label(GOLD, lang::trf("ui.hud.business_hours_projected_hearthlings_today", &[format_args!("{open:02}"),
        format_args!("{close:02}"),
        format_args!("{}", n.floor() as u8),
        format_args!("{}", n.ceil() as u8),
        format_args!("{scheduled}"),
        format_args!("{pending}")]));
    ui.label(lang::trf("ui.hud.normal_booths_level_i_level", &[format_args!("{}", stalls[0]), format_args!("{}", stalls[1]), format_args!("{}", stalls[2])]));
    if market.bad_weather.contains(&world.weather) {
        ui.label(lang::tr("ui.hud.s_right_weather_do_business"));
    } else if stalls == [0; 3] {
        ui.label(lang::tr("ui.hud.s_available_booth_town_s"));
    }
    for shop in world.traders.iter().filter(|t| t.owner == owner && t.merchant.is_some()) {
        ui.horizontal(|ui| {
            if ui.button(lang::tr("ui.hud.trade")).clicked() {
                state.active_shop_trader_id = Some(shop.id);
                actions.clicked_ui = true;
            }
            ui.strong(lang::resolve_text(&shop.shop_name));
            if let (Some(town), Some(name)) = (&shop.origin, &shop.artisan) {
                ui.label(format!("{town} · {name}"));
            }
            if shop.market { ui.label(lang::trf("ui.hud.hourly_stand", &[format_args!("{:.1}", shop.remaining_hours)])); }
            ui.colored_label(GOLD, lang::trf("ui.hud.gold_coin", &[format_args!("{}", shop.shopkeeper_gold)]));
        });
    }
    ui.horizontal(|ui| {
        ui.label(lang::tr("ui.hud.announcements_visits"));
        for (n, label) in [(MarketNotice::All, lang::tr("ui.hud.all")), (MarketNotice::Exclusive, lang::tr("ui.hud.only")), (MarketNotice::None, lang::tr("ui.hud.close"))] {
            if ui.selectable_label(n == world.town(owner).preferences.merchant_notifications, label).clicked() {
                choose(actions, MarketChoice::Notice(n));
            }
        }
    });
    ui.separator();
    let used = prefs.used();
    let limits = world.market_limits(owner);
    ui.colored_label(GOLD, lang::trf("ui.hud.next_time_we_open_market", &[format_args!("{}", used[0]),
        format_args!("{}", limits[0]),
        format_args!("{}", used[1]),
        format_args!("{}", limits[1]),
        format_args!("{}", market.encouraged_weight)]));
    for c in &market.categories {
        let current = prefs.priority(&c.id);
        ui.push_id(&c.id, |ui| ui.horizontal(|ui| {
            let (rect, _) = ui.allocate_exact_size(vec2(30.0, 30.0), Sense::hover());
            skin::picture(ui, tex, assets, &c.icon, rect);
            ui.add_sized(vec2(178.0, 30.0), egui::Label::new(resolve_text(&c.label)).truncate())
                .on_hover_text(resolve_text(&c.description));
            if world.city_tier(owner) < c.min_tier {
                ui.label(lang::trf("ui.hud.town_level_open", &[format_args!("{}", c.min_tier)]));
                return;
            }
            for (priority, text) in [(MarketPriority::Block, lang::tr("ui.hud.pause")), (MarketPriority::Normal, lang::tr("ui.hud.normal")), (MarketPriority::Encourage, lang::tr("ui.hud.encourage"))] {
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
    ui.colored_label(GOLD, lang::tr("ui.hud.exclusive_merchants"));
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
            if !exclusive.contains(&stall) { ui.weak(lang::trf("ui.hud.constructed", &[format_args!("{}", world.resources.get(stall).display_name)])); }
            else if cooldown > 0 { ui.weak(lang::trf("ui.hud.rest_days", &[format_args!("{cooldown}")])); }
            else { ui.label(lang::tr("ui.hud.booth_built")); }
        });
    }
    if market.history.is_some() {
        ui.separator();
        let mut enabled = prefs.history;
        if ui.checkbox(&mut enabled, lang::tr("ui.hud.allowing_city_participate_trades_past")).changed() {
            choose(actions, MarketChoice::History(enabled));
        }
        ui.weak(lang::tr("ui.hud.owner_will_keep_name_city"));
    }
}
