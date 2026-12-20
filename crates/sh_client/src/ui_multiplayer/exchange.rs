use sh_assets::i18n as lang;
mod catalog;
mod review;

use egui::{Align, Align2, Color32, Context, Layout, Rect, RichText, Ui, pos2, vec2};
use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, PlayerCommand, PlayerId, PlayerTradeOffer};

use crate::ui::{UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_game_skin::{SkinButtonStyle, fitted_modal, skin_button_variant, window_content};
use crate::ui_hud::skin::{fitted_caption, region};

const GOLD: Color32 = Color32::from_rgb(252, 212, 116);
const SHORT: Color32 = Color32::from_rgb(255, 134, 125);

//双方分别保留选货条件，核对时仍能返回原来的列表。
#[derive(Default)]
struct Filters {
    search: String,
    selected: Option<(usize, sh_sim::storage::ItemQuality)>,
}

//已发出的提案和收到的提案只读，另存一份本地草稿。
#[derive(Default)]
pub(crate) struct TradeUi {
    draft: Option<PlayerTradeOffer>,
    active: Option<u32>,
    reviewing: bool,
    filters: [Filters; 2],
}

impl UiState {
    //同一城镇可以继续编辑未发出的提案，切换交易对象时清空旧清单。
    pub(crate) fn open_trade(&mut self, partner: PlayerId, active: Option<u32>) {
        if self.trade.draft.as_ref().is_none_or(|d| d.to_player != partner) {
            self.trade = TradeUi::default();
        }
        self.trade_target_player = Some(partner);
        self.trade.active = active;
        self.trade.reviewing = false;
    }

    //避免已打开的提案被通知列表重复打开。
    pub(crate) fn reading_trade(&self, id: u32) -> bool {
        self.trade_target_player.is_some() && self.trade.active == Some(id)
    }
}

//从联机玩家菜单或收到的来信进入同一份双栏交易清单。
pub(crate) fn draw_player_trade_window(ctx: &Context, tex: &mut UiTextures, assets: &AssetDatabase,
    world: &GameWorld, local: PlayerId, state: &mut UiState, actions: &mut UiActions) {
    let Some(other) = state.trade_target_player else { return };
    let Some(town) = world.players.iter().find(|p| p.player_id == other && other != local) else {
        state.trade_target_player = None;
        state.trade = TradeUi::default();
        return;
    };
    let screen = ctx.available_rect();
    let size = vec2((screen.width() - 32.0).clamp(900.0, 1020.0), (screen.height() - 48.0).clamp(600.0, 735.0));
    let title = lang::trf("ui.multiplayer.trade", &[format_args!("{}", town.town_name)]);
    let trade = &mut state.trade;
    let offers: Vec<_> = world.pending_trades.iter().filter(|t| t.accepted.is_none() && (
        (t.from_player == local && t.to_player == other) || (t.from_player == other && t.to_player == local)
    )).collect();
    let mut close = false;
    let dismissed = fitted_modal(ctx, "sh_trade_menu", size, |ui, _| {
        let closed = window_content(ui, tex, assets, &title, size, true, |ui, tex| {
            let body = ui.available_rect_before_wrap();
            let header = Rect::from_min_size(body.min, vec2(body.width(), 38.0));
            region(ui, header, |ui| tabs(ui, local, trade, &offers, actions));
            let main = Rect::from_min_max(body.min + vec2(0.0, 42.0), body.max - vec2(0.0, 56.0));
            let footer = Rect::from_min_max(pos2(body.left(), main.bottom() + 9.0), body.max);
            let draft = trade.draft.get_or_insert_with(|| PlayerTradeOffer {
                id: 0, from_player: local, to_player: other, offered_items: Vec::new(), offered_gold: 0,
                requested_items: Vec::new(), requested_gold: 0, accepted: None,
            });
            let pending = offers.iter().copied().find(|t| Some(t.id) == trade.active);
            if trade.active.is_some() && pending.is_none() {
                fitted_caption(ui, main, Align2::CENTER_CENTER, lang::tr("ui.multiplayer.offer_already_handled_withdrawn"), 17.0, 13.0, GOLD);
                return;
            }
            let checking = pending.is_some() || trade.reviewing;
            let mut supplied = true;
            let half = (main.width() - 16.0) * 0.5;
            for (index, owner) in [local, other].into_iter().enumerate() {
                let rect = Rect::from_min_size(main.min + vec2(index as f32 * (half + 16.0), 0.0), vec2(half, main.height()));
                ui.painter().rect_filled(rect, 5.0, Color32::from_black_alpha(96));
                region(ui, rect.shrink(9.0), |ui| {
                    ui.push_id(("trade_side", owner, trade.active, checking), |ui| {
                        let Some(p) = world.players.iter().find(|p| p.player_id == owner) else { return };
                        let direction = if index == 0 { lang::tr("ui.multiplayer.give") } else { lang::tr("ui.multiplayer.receive") };
                        let title = format!("{} · {}{}  ｜  {direction}", p.town_name, p.display_name, if index == 0 { lang::tr("ui.multiplayer.you") } else { "" });
                        let (heading, _) = ui.allocate_exact_size(vec2(ui.available_width(), 24.0), egui::Sense::hover());
                        let [r, g, b] = p.color_rgb;
                        ui.painter().rect_filled(Rect::from_min_size(heading.min, vec2(5.0, 22.0)), 1.0, Color32::from_rgb(r, g, b));
                        fitted_caption(ui, heading.shrink2(vec2(10.0, 0.0)), Align2::LEFT_CENTER, &title, 17.0, 12.0, GOLD);
                        ui.add_space(5.0);
                        if checking {
                            let offer = pending.unwrap_or(draft);
                            let (goods, gold) = if owner == offer.from_player { (&offer.offered_items, offer.offered_gold) }
                                else { (&offer.requested_items, offer.requested_gold) };
                            supplied &= review::draw(ui, tex, assets, world, owner, goods, gold);
                        } else {
                            let (goods, gold) = if index == 0 { (&mut draft.offered_items, &mut draft.offered_gold) }
                                else { (&mut draft.requested_items, &mut draft.requested_gold) };
                            supplied &= edit_side(ui, tex, assets, world, owner, &mut trade.filters[index], goods, gold, actions);
                        }
                    });
                });
            }
            let offer = pending.unwrap_or(draft);
            let problem = world.trade_balances(offer).err().or_else(|| (!supplied).then_some(lang::tr("ui.multiplayer.enough_items_check_entries_red")));
            let tip = if !checking { lang::tr("ui.multiplayer.select_item_then_add_remove") }
                else if pending.is_none() { lang::tr("ui.multiplayer.check_both_sides_trade_then") }
                else if offer.from_player == local { lang::tr("ui.multiplayer.waiting_reply_withdraw_offer_until") }
                else { lang::tr("ui.multiplayer.accepting_completes_trade_immediately_goods") };
            let text = Rect::from_min_max(footer.min, footer.max - vec2(306.0, 0.0));
            fitted_caption(ui, text, Align2::LEFT_CENTER, problem.unwrap_or(tip), 14.0, 11.0,
                if problem.is_some() { SHORT } else { Color32::WHITE });
            region(ui, footer, |ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let mut button = |title, style, enabled| {
                        let click = ui.add_enabled_ui(enabled, |ui| {
                            skin_button_variant(ui, tex, assets, title, vec2(138.0, 40.0), style).clicked()
                        }).inner;
                        if click { actions.small_click = true; }
                        click
                    };
                    if let Some(t) = pending {
                        let recipient = t.to_player == local;
                        let accept = recipient && button(lang::tr("ui.multiplayer.accept_trade"), SkinButtonStyle::Green, problem.is_none());
                        if accept || button(if recipient { lang::tr("ui.multiplayer.decline") } else { lang::tr("ui.multiplayer.withdraw_offer") }, SkinButtonStyle::Warn, true) {
                            actions.player_commands.push(PlayerCommand::RespondTradeOffer { trade_id: t.id, accept });
                            close = true;
                        }
                    } else if trade.reviewing {
                        if button(lang::tr("ui.multiplayer.send_trade_request"), SkinButtonStyle::Green, problem.is_none()) {
                            actions.player_commands.push(PlayerCommand::SendTradeOffer {
                                to_player: other, offered_items: std::mem::take(&mut draft.offered_items),
                                offered_gold: std::mem::take(&mut draft.offered_gold),
                                requested_items: std::mem::take(&mut draft.requested_items),
                                requested_gold: std::mem::take(&mut draft.requested_gold),
                            });
                            trade.filters = Default::default();
                            close = true;
                        }
                        if button(lang::tr("ui.multiplayer.edit_offer"), SkinButtonStyle::Metal, true) { trade.reviewing = false; }
                    } else {
                        if button(lang::tr("ui.multiplayer.review_trade"), SkinButtonStyle::Gold, problem.is_none()) { trade.reviewing = true; }
                        if button(lang::tr("ui.multiplayer.clear_selection"), SkinButtonStyle::Metal, true) {
                            draft.offered_items.clear();
                            draft.requested_items.clear();
                            draft.offered_gold = 0;
                            draft.requested_gold = 0;
                            trade.filters = Default::default();
                        }
                    }
                });
            });
        });
        close |= closed;
    });
    if close || dismissed {
        state.trade_target_player = None;
        actions.closed_menu = true;
    }
}

//同一玩家之间可分别查阅每封提案。收到新提案时保持当前选中的编号。
fn tabs(ui: &mut Ui, local: PlayerId, trade: &mut TradeUi, offers: &[&PlayerTradeOffer], actions: &mut UiActions) {
    ui.horizontal(|ui| {
        if ui.selectable_label(trade.active.is_none(), RichText::new(lang::tr("ui.multiplayer.my_draft")).size(15.0)).clicked() {
            trade.active = None;
            trade.reviewing = false;
            actions.small_click = true;
        }
        egui::ScrollArea::horizontal().id_salt("trade_tabs").show(ui, |ui| {
            ui.horizontal(|ui| {
                for (i, t) in offers.iter().enumerate() {
                    let label = if t.to_player == local { lang::tr("ui.multiplayer.awaiting_reply") } else { lang::tr("ui.multiplayer.sent") };
                    if ui.selectable_label(trade.active == Some(t.id), format!("{label} · {}", i + 1)).clicked() {
                        trade.active = Some(t.id);
                        trade.reviewing = false;
                        actions.small_click = true;
                    }
                }
            });
        });
    });
}

//库存和报价独立滚动，金币与本次出价始终留在各栏底部。
fn edit_side(ui: &mut Ui, tex: &mut UiTextures, assets: &AssetDatabase, world: &GameWorld, owner: u8,
    filter: &mut Filters, goods: &mut Vec<(String, u32)>, gold: &mut u32, actions: &mut UiActions) -> bool {
    let balance = world.player_gold(owner);
    ui.horizontal(|ui| {
        ui.colored_label(GOLD, lang::tr("ui.multiplayer.inventory"));
        ui.add(egui::TextEdit::singleline(&mut filter.search).desired_width(ui.available_width() - 12.0).hint_text(lang::tr("ui.multiplayer.search_item_quality")));
    });
    let area = ui.available_rect_before_wrap();
    let mut supplied = true;
    region(ui, Rect::from_min_max(area.min + vec2(0.0, 4.0), area.max - vec2(0.0, 39.0)), |ui| {
        supplied = catalog::draw(ui, tex, assets, world, owner, goods, filter, actions);
    });
    region(ui, Rect::from_min_max(area.left_bottom() - vec2(0.0, 32.0), area.max), |ui| {
        ui.horizontal(|ui| {
            ui.colored_label(GOLD, lang::tr("ui.multiplayer.gold_2"));
            if ui.add_enabled(*gold > 0, egui::Button::new("−")).clicked() { *gold -= 1; }
            ui.add(egui::DragValue::new(gold).range(0..=balance).clamp_existing_to_range(false));
            if ui.add_enabled(*gold < balance, egui::Button::new("+")).clicked() { *gold += 1; }
            ui.colored_label(if *gold > balance { SHORT } else { Color32::WHITE }, lang::trf("ui.multiplayer.available", &[format_args!("{balance}")]));
        });
    });
    supplied
}
