use sh_assets::i18n as lang;
use egui::{Color32, RichText, Ui};
use sh_assets::{components::Kind, i18n::resolve_text};
use sh_sim::{Citizen, GameWorld, PlayerCommand, titles::Choice};
use crate::ui::UiActions;

//上游词条可带接在人名后面的逗号，单独展示时只显示称号本身。
fn label(raw: &str) -> String {
    resolve_text(raw).trim_start_matches([',', '，', ' ']).to_owned()
}

//姓名输入框只编辑真名。查看他人档案时也能看到当前称号。
pub(super) fn heading(world: &GameWorld, c: &Citizen) -> String {
    let base = super::text("title");
    let rank = world.title_record(Kind::Citizen, c.id).and_then(|r| r.displayed(&world.resources.titles.population));
    if let Some(r) = rank { format!("{base} · {}", label(&r.name)) } else { base }
}

//等级、下一阶、声望和装备的战绩均从已同步的履历读取。
pub(super) fn draw(ui: &mut Ui, world: &GameWorld, c: &Citizen, actions: &mut UiActions) {
    let defs = &world.resources.titles;
    let empty = Default::default();
    let record = world.title_record(Kind::Citizen, c.id).unwrap_or(&empty);
    let mut choice = record.choice.clone();
    let display = record.displayed(&defs.population);
    ui.horizontal(|ui| {
        ui.heading(RichText::new(lang::trf("ui.character_sheet.reputation", &[format_args!("{}", world.renown(c))])).color(Color32::GOLD));
        if let Some(rank) = display { ui.strong(label(&rank.name)).on_hover_text(resolve_text(&rank.description)); }
    });
    ui.add_enabled_ui(c.owner == world.viewer, |ui| {
        ui.horizontal(|ui| {
            ui.selectable_value(&mut choice, Choice::Latest, lang::tr("ui.character_sheet.latest"));
            ui.selectable_value(&mut choice, Choice::Highest, lang::tr("ui.character_sheet.highest_reputation"));
            ui.selectable_value(&mut choice, Choice::Hidden, lang::tr("ui.character_sheet.hide_name"));
        });
        ui.separator();
        if record.counts.is_empty() { ui.label(lang::tr("ui.character_sheet.after_completion_work_participation_combat")); }
        for (stat, &count) in &record.counts {
            let Some(def) = defs.population.get(stat) else { continue };
            let rank = def.achieved(count);
            ui.horizontal(|ui| {
                ui.label(resolve_text(&def.group));
                if let Some(rank) = rank {
                    ui.selectable_value(&mut choice, Choice::Fixed(stat.clone()), label(&rank.name))
                        .on_hover_text(resolve_text(&rank.description));
                }
                if let Some(next) = def.ranks.iter().find(|r| r.required > count) {
                    let unit = if stat.starts_with("buffs_duration/") { lang::tr("ui.character_sheet.minutes") } else { "" };
                    ui.weak(format!("{count} / {}{unit}", next.required)).on_hover_text(label(&next.name));
                } else { ui.weak(lang::tr("ui.character_sheet.highest_achieved")); }
            });
        }
    });
    if choice != record.choice {
        actions.player_commands.push(PlayerCommand::ChooseTitle { citizen_id: c.id, choice });
    }
    let mut first = true;
    for gear in c.gear.slots.iter().flatten() {
        let Some(r) = gear.component_id.and_then(|id| world.title_record(Kind::Object, id.get())) else { continue };
        if first { ui.separator(); ui.strong(lang::tr("ui.character_sheet.following_equipment")); first = false; }
        ui.horizontal_wrapped(|ui| {
            ui.label(&gear.name);
            for key in r.counts.keys() {
                if let Some(rank) = r.rank(&defs.equipment, key) {
                    ui.colored_label(Color32::GOLD, label(&rank.name)).on_hover_text(resolve_text(&rank.description));
                }
            }
            if let Some(n) = r.counts.get("totals/kills") { ui.weak(lang::trf("ui.character_sheet.beating", &[format_args!("{n}")])); }
        });
    }
}
