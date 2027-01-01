use sh_assets::i18n::{self as lang, ExpectText as _};
mod activity;
mod arrows;
mod animals;
mod beds;
mod devices;
use sh_assets::encounters::devices::Device;
mod engineer;
mod field;
mod filling;
mod guide;
mod meal;
pub(crate) mod planters;
mod activities;
mod extensions;
pub(crate) mod care;
pub(crate) mod item;
pub(crate) mod skin;
mod rescue;
mod status_icons;
mod stockpile;
pub(crate) use stockpile::StorageLinks;
mod town;
pub(crate) mod tonics;

pub use town::draw_original_town_window;
pub(crate) use town::{mood_icon, town_mood};

use crate::ui::{SelectedTarget, ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_farm::draw_farm_window;
use egui::{Align2, Color32, Context, Order, Rect, Sense, Stroke, Ui, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::installation::{ItemSource, StockSelection};
use sh_sim::GameWorld;

//造价单和资源选中框给出相同的采集受阻原因。
pub(crate) fn harvest_issue(problem: sh_sim::HarvestBlock) -> &'static str {
    use sh_sim::HarvestBlock::*;
    match problem {
        InventoryFull => lang::tr("ui.hud.stock_full_please_make_room"),
        Alert => lang::tr("ui.hud.town_alert_hold_collection"),
        WorkDisabled => lang::tr("ui.hud.town_wide_collection_division_suspended"),
        NoWorkers => lang::tr("ui.hud.we_t_collect_any_workers"),
        TooFar => lang::tr("ui.hud.beyond_collection_please_approach_workers"),
        NoRoute => lang::tr("ui.hud.road_blocked_please_fix_collection"),
        Retry => lang::tr("ui.hud.we_ll_reassign_later"),
        NoSource => lang::tr("ui.hud.collectable_material_found"),
    }
}

//居民与实体使用底边的选中框，区域使用各自的管理窗口。
#[allow(clippy::too_many_arguments)]
pub fn draw_original_unit_frame(
    ctx: &Context,
    tex: &mut UiTextures,
    assets: &AssetDatabase,
    state: &mut UiState,
    tool: &mut ToolMode,
    world: &GameWorld,
    owner: u8,
    target: SelectedTarget,
    settings: &mut crate::settings::GameSettings,
    actions: &mut UiActions,
) {
    let mut quality = sh_sim::storage::ItemQuality::Normal;
    let mut maker = None;
    let mut production = None;
    let mut service = None;
    let mut replacement_recipe = None;
    let mut book = None;
    let mut bill = None;
    let mut care_tip = None;
    let mut active_citizen = None;
    let mut local_citizen = None;
    let mut arrow_command = None;
    let mut trap_command = false;
    let mut cancel_haul = false;
    let mut pick_up = false;
    let player = target.command_owner(world);
    let remote = player.is_some_and(|p| p.player_id != owner);
    use crate::ui_mods::panels;
    let extension = if remote { None } else { panels::selection(assets, world, target) };
    if let Some((panel, id, subject)) = extension
        && let Some(open) = panels::takeover(ctx, tex, assets, world, &panel.id, id, subject, actions) {
        if !open { actions.clear_selection = true; }
        return;
    }
    let (name, details, activity, portrait, buttons) = match target {
        SelectedTarget::Citizen(id) => {
            let Some(c) = world.citizens.by_id(id) else {
                return;
            };
            let hp_text = if c.is_incapacitated() {
                lang::trf("ui.hud.he_s_coma_serious_injuries", &[format_args!("{:.1}", c.guts.max(0.0)), format_args!("{}", world.resources.max_guts())])
            } else {
                format!("HP {:.0}/{:.0}", c.hp, c.max_hp)
            };
            let golem = c.golem_spec(world);
            let details = if let Some((eaten, target)) = world.child_growth(c) {
                lang::trf("ui.hud.cubs_grow_feeding", &[format_args!("{hp_text}"),
                            format_args!("{eaten:.0}"),
                            format_args!("{target:.0}"),
                            format_args!("{:.0}", c.food_percent(world.resources.meal_rules()))])
            } else if let Some(spec) = golem {
                format!("{} · {hp_text}", spec.job.description())
            } else {
                format!(
                    "{} · {hp_text} · {} {:.0}% · {} {:.0}/{:.0} · {}({:.0})",
                    world.job_title(c),
                    sh_assets::i18n::t("ui.sheet.food"),
                    c.food_percent(world.resources.meal_rules()),
                    lang::tr("ui.hud.sleepiness"),
                    c.effective_sleepiness(&world.resources),
                    world.resources.sleep_rules().maximum,
                    c.mood_band(&world.resources).label(),
                    c.happiness
                )
            };
            if c.owner == owner && golem.is_none() {
                local_citizen = Some(c);
                arrow_command = c.arrow_command(&assets.vanilla.constants.archery.arrows);
                trap_command = crate::ui_mods::map::fishing::available(world, c);
            }
            let buttons = if golem.is_some() { usize::from(c.owner == owner) }
                else { usize::from(c.job.is_crafter(&world.resources)) + usize::from(care::rescue_command(c, owner).is_some())
                    + usize::from(c.owner == owner && !world.is_child(c) && !c.is_incapacitated())
                        * (1 + usize::from(world.ace_enabled() && settings.show_job_toggle_button))
                    + usize::from(arrow_command.is_some()) + usize::from(trap_command)
                    + usize::from(world.can_control_citizen(owner, c)) + 2 };
            if golem.is_none() { care_tip = Some(care::describe(world, c)); }
            service = engineer::Service::worker(world, c);
            let farming = field::visible(c);
            if farming || golem.is_none() && activity::visible(world, c) { active_citizen = Some(c); }
            let activity = if farming { field::label(world, c) }
            else if let Some(label) = world.duty_status(c) { label.to_owned() }
            else if c.is_incapacitated() || c.task.resting_from_injury()
                || (matches!(c.task, sh_sim::CitizenTask::Sleep { in_bed: true, .. })
                    && world.town(c.owner).medic_requests.contains(&c.id)) {
                care_tip.as_ref().map(|s| s.label.clone()).unwrap_or_else(|| c.status_text(&world.resources))
            } else if let Some(reason) = world.meal_wait_reason(c) {
                reason.to_owned()
            } else { c.status_text(&world.resources) };
            (
                c.name.clone(),
                details,
                activity,
                if let Some(item) = c.golem {
                    let def = world.resources.get(item.kind);
                    def.meta.furniture.as_ref().and_then(|s| tex.subject_icon(ctx, assets, &s.placed_qb))
                } else {
                    tex.get_or_render_member_portrait(ctx, assets, c.race, c.outfit_style, c.appearance_id, c.has_trait_uri("stonehearth:traits:magnificent_beard"))
                },
                buttons,
            )
        }
        SelectedTarget::HarvestNode(id) => {
            let Some(node) = world.harvest_node(id) else {
                return;
            };
            let plant = node.kind.landscape(&world.resources, world.biome);
            let ready = node.can_harvest(&world.resources);
            let next = world.next_plant_growth(node);
            let whole = node.transplant_item(&world.resources, world.biome, owner);
            let fixed = node.harvest_products(&world.resources, world.biome).next();
            let plant = plant.filter(|p| !node.clear_permanently || p.timber.is_none());
            let extras = plant.map_or(&[][..], |p| p.extra_items.as_slice());
            let gold = plant.is_some_and(|p| p.extra_gold);
            let icon = crate::model_cache::harvest_portrait(assets, world, node)
                .and_then(|path| tex.subject_icon(ctx, assets, path));
            let mut detail = if node.uproot && let Some(id) = whole {
                lang::trf("ui.hud.put_whole_plant_away", &[format_args!("{}", world.resources.get(id).display_name)])
            } else if !ready && next.is_some() {
                lang::tr("ui.hud.growing_yet_able_collect").to_owned()
            } else if fixed.is_some() || !extras.is_empty() || gold {
                let mut detail = node.harvest_products(&world.resources, world.biome)
                    .map(|id| world.resources.get(id).display_name.as_str()).collect::<Vec<_>>().join(lang::tr("ui.common.list_separator"));
                let mut first = true;
                let names = extras.iter().filter(|id| !plant.is_some_and(|p| p.guaranteed.contains(id)))
                    .map(|&id| world.resources.get(id).display_name.as_str()).chain(gold.then_some(lang::tr("ui.hud.gold_2")));
                for name in names {
                    if first {
                        if !detail.is_empty() { detail.push_str(" · "); }
                        detail.push_str(lang::tr("ui.hud.possible"));
                        first = false;
                    } else {
                        detail.push('、');
                    }
                    detail.push_str(name);
                }
                detail
            } else if matches!(node.kind, sh_sim::HarvestKind::Flora { .. }) {
                lang::tr("ui.hud.clearable_plants").to_owned()
            } else {
                use sh_sim::HarvestKind::*;
                match node.kind {
                    EvilRoot => lang::tr("ui.hud.dig_tunnel_collect_weaken_titan"),
                    Bramble(0) => lang::tr("ui.hud.four_hours_later_ll_grow"),
                    Bramble(1 | 2) => lang::tr("ui.hud.blocked_access_four_hours_later"),
                    _ => lang::tr("ui.hud.blocking_access_cleaning_up_mood"),
                }.to_owned()
            };
            if node.pollinated_until > world.tick_count { detail.push_str(lang::tr("ui.hud.pollination")); }
            if node.quality as u8 > 1 { detail.push_str(&format!(" · {}", node.quality.label())); }
            let status = if node.depleted && node.uproot {
                lang::trf("ui.hud.approximately_game_will_reborn_after", &[format_args!("{:.1}", node.regrow_timer / sh_sim::calendar::SIM_SECONDS_PER_HOUR)])
            } else if node.depleted && !node.clear_permanently {
                lang::trf("ui.hud.approximately_play_hours_regenerate", &[format_args!("{:.1}", node.regrow_timer / sh_sim::calendar::SIM_SECONDS_PER_HOUR)])
            } else if !ready && !node.clear_permanently && let Some((name, hours)) = next {
                lang::trf("ui.hud.approximately_game_will_grow_hours", &[format_args!("{hours:.1}"), format_args!("{name}")])
            } else if let Some(id) = node.reserved_by
                && let Some(c) = world.citizens.by_id(id) {
                format!("{} · {}", c.name, c.status_text(&world.resources))
            } else if !remote && let Some(reason) = world.harvest_block(owner, node) {
                let prefix = if node.harvest_owner.is_some() { lang::tr("ui.hud.marked") } else { "" };
                format!("{prefix}{}", harvest_issue(reason))
            } else if node.harvest_owner.is_some() {
                if node.transplant_target().is_some() { lang::tr("ui.hud.waiting_transfer").to_owned() }
                else if node.uproot { lang::tr("ui.hud.waiting_whole_plant_collected").to_owned() }
                else if node.clear_permanently { lang::tr("ui.hud.waiting_clearance").to_owned() }
                else { lang::tr("ui.hud.waiting_collection").to_owned() }
            } else if let Some((name, hours)) = next {
                lang::trf("ui.hud.collectable_approximately_after_game_hour", &[format_args!("{hours:.1}"), format_args!("{name}")])
            } else {
                lang::tr("ui.hud.collectable").to_owned()
            };
            (
                plant.map_or_else(|| node.kind.label().to_owned(), |p| p.name.clone()),
                detail,
                status,
                icon,
                usize::from(node.harvest_owner == Some(owner) || ready && node.harvest_owner.is_none())
                    + usize::from(whole.is_some() && node.harvest_owner.is_none())
                    + usize::from(world.movable_plant(owner, id).is_some())
                    + usize::from(node.can_clear(owner) && !node.clear_permanently && !node.uproot),
            )
        }
        SelectedTarget::EnemyCampPiece(id, part) => {
            let Some(camp) = world.camp_scenery().find(|c| c.id == id && c.attackable_piece(&assets.vanilla, part)) else {
                return;
            };
            let piece = &camp.props[part];
            (
                lang::trf("ui.hud.buildings_2", &[format_args!("{}", camp.name), format_args!("{}", part + 1)]),
                lang::trf("ui.hud.long_time_visible_guard_hearthlings", &[format_args!("{:.0}", piece.hp),
                            format_args!("{:.0}", piece.max_hp),
                            format_args!("{}", world.visible_camp_guards(id))]),
                lang::tr("ui.hud.select_soldier_team_back_right").to_owned(),
                tex.subject_icon(ctx, assets, &piece.qb_path),
                0,
            )
        }
        SelectedTarget::Hostile(id) => {
            let Some(m) = world.hostiles.by_id(id).filter(|h| h.hp > 0.0 && world.hostile_on_map(h)) else {
                return;
            };
            let mut camp_info = m
                .camp_id
                .and_then(|cid| world.known_enemy_camps().find(|c| c.id == cid))
                .map(|c| lang::trf("ui.hud.camp_which_he_belongs", &[format_args!("{}", c.name)]))
                .or_else(|| world.campaigns.titan.tentacles.iter().find(|t| t.unit == id).map(|t| t.objective(world)))
                .unwrap_or_else(|| lang::tr("ui.hud.swinging_hostile_creatures").to_owned());
            if let Some(climate) = m.climate_modifiers() {
                camp_info.push_str(match climate.rank.cmp(&0) {
                    std::cmp::Ordering::Less => lang::tr("ui.hud.s_cold"),
                    std::cmp::Ordering::Greater => lang::tr("ui.hud.heat"),
                    std::cmp::Ordering::Equal => lang::tr("ui.hud.wet"),
                });
            }
            (
                format!("{}{}", m.custom_name.as_deref().map(lang::resolve_text).unwrap_or_else(|| m.kind.localized_label()),
                    if m.kind.is_boss() { lang::tr("ui.hud.chief") } else { "" }),
                lang::trf("ui.hud.life_attack_armored_deterrence", &[format_args!("{:.0}", m.hp.max(0.0)),
                        format_args!("{:.0}", m.max_hp),
                        format_args!("{:.0}", world.hostile_power(m)),
                        format_args!("{:.0}", m.armor),
                        format_args!("{:.0}", world.hostile_menace(m))]),
                if m.hit_stunned() { lang::trf("ui.hud.hard_s", &[format_args!("{:.1}", m.attack_anim_timer), format_args!("{camp_info}")]) } else { camp_info },
                tex.unit_icon(ctx, assets, world.hostile_model(m), world.expedition_outfit(m)),
                if world.can_target_enemy(m) { sh_sim::PARTY_COUNT } else { 0 },
            )
        }
        SelectedTarget::WildCritter(id) => {
            let Some(w) = world.wild_critters.iter().find(|c| c.id == id && world.wildlife_in_view(c)) else {
                return;
            };
            let visit = world.visits().find_map(|v| v.cat_status(id));
            let guest = visit.is_some();
            let person = world.pet_owner(w);
            let species = w.species_name(&world.resources);
            let raised = w.raised_bird(&world.resources);
            let health = world.hunt_health(w);
            let huntable = health.is_some() && world.hostile_to_animals(owner);
            let pet_line = if let Some(status) = visit { status }
            else if let sh_sim::CritterKind::Aquatic { fry, dry, .. } = w.kind {
                if dry > 0 { lang::tr("ui.hud.water_shortage_suffocation_please_restore").to_owned() }
                else if fry { lang::trf("ui.hud.approximately_grown_up_game_hours", &[format_args!("{:.1}", w.growth_left)]) }
                else if w.wool_left < w.growth_left { lang::trf("ui.hud.approximately_egging_after_game_hour", &[format_args!("{:.1}", w.wool_left.max(0.0))]) }
                else { lang::tr("ui.hud.swinging").to_owned() }
            }
            else if let (Some(c), Some(pet), Some(profile)) = (person, w.pet, w.pet_profile(&world.resources)) {
                lang::trf("ui.hud.master", &[format_args!("{}", c.name), format_args!("{}", pet.status(profile))])
            } else if matches!(w.kind, sh_sim::CritterKind::OstrichEgg(_)) {
                lang::trf("ui.hud.approximately_incubation_after_game_hours", &[format_args!("{:.1}", w.growth_left)])
            } else if raised.is_some() {
                if w.growth_left > 0.0 { lang::trf("ui.hud.approximately_grown_up_game_hours", &[format_args!("{:.1}", w.growth_left)]) }
                else { lang::tr("ui.hud.i_ve_giving_birth_big").to_owned() }
            } else if let Some(at) = w.release_at() {
                let hours = (at - world.sim_time) / sh_sim::calendar::SIM_SECONDS_PER_HOUR;
                let status = match w.pasture_visit {
                    Some(v) if v.owner != owner => lang::tr("ui.hud.animals_other_towns"),
                    Some(_) if w.growth_left > 0.0 => lang::tr("ui.hud.we_ll_able_claim_when"),
                    Some(_) => lang::tr("ui.hud.town_s_shepherd_claim"),
                    None => lang::tr("ui.hud.s_released"),
                };
                if hours > 0.0 { lang::trf("ui.hud.approximately_leave_after_game_hours", &[format_args!("{status}"), format_args!("{hours:.1}")]) }
                else { lang::trf("ui.hud.get_out_here_when_re", &[format_args!("{status}")]) }
            } else if huntable {
                animals::hunt_hint(world, owner, id)
            } else {
                match w.kind {
                    sh_sim::CritterKind::DuckDuck | sh_sim::CritterKind::Ostrich => lang::tr("ui.hud.wild_birds_get_poultry_meat"),
                    sh_sim::CritterKind::Deer | sh_sim::CritterKind::Caribou | sh_sim::CritterKind::Boar =>
                        if health.is_some() { lang::tr("ui.hud.large_prey_northern_union_archers") } else { lang::tr("ui.hud.wildlife") },
                    sh_sim::CritterKind::Grazing(_) => lang::tr("ui.hud.shepherds_take_animals_back_their"),
                    _ => lang::tr("ui.hud.second_degree_hunters_have_opportunity"),
                }.to_owned()
            };
            (
                if matches!(w.kind, sh_sim::CritterKind::Aquatic { .. }) { sh_assets::i18n::resolve_text(species) }
                else { w.pet_name().unwrap_or(species).to_owned() },
                //猎手所属城镇可以查看猎物的剩余与总生命值。
                if guest { lang::tr("ui.hud.mysterious_guests").to_owned() }
                else if let Some((hp, max)) = w.aquatic_health(&world.resources) {
                    lang::trf("ui.hud.aquatic_animals_life", &[format_args!("{hp}"), format_args!("{max}")])
                }
                else if w.pet_malnourished(&world.resources) { lang::trf("ui.hud.malnutrition", &[format_args!("{species}")]) }
                else if w.pet.as_ref().is_some_and(sh_sim::PetState::is_companion) { lang::trf("ui.hud.speciality_companionship", &[format_args!("{species}")]) }
                else if w.pet_of.is_some() { lang::trf("ui.hud.town_pets", &[format_args!("{species}")]) }
                else if let sh_sim::CritterKind::OstrichEgg(town) = w.kind {
                    if town == owner { lang::tr("ui.hud.city_s_hatching") } else { lang::tr("ui.hud.other_towns_hatching") }.to_owned()
                }
                else if let Some((town, hp)) = raised {
                    let animal = if town == owner { lang::tr("ui.hud.animals_city") } else { lang::tr("ui.hud.animals_other_towns") };
                    lang::trf("ui.hud.life_cap", &[format_args!("{animal}"), format_args!("{hp:.0}")])
                }
                else if let Some(v) = w.pasture_visit {
                    let status = if v.released { lang::tr("ui.hud.released_2") } else { lang::tr("ui.hud.waiting_quote") };
                    format!("{species} · {status}")
                }
                else if w.release_at().is_some() { lang::trf("ui.hud.released", &[format_args!("{species}")]) }
                else if let Some((hp, max_hp)) = health && (huntable || hp < max_hp || w.kind == sh_sim::CritterKind::Ostrich) {
                    lang::trf("ui.hud.wildlife_life", &[format_args!("{:.0}", hp.ceil()), format_args!("{:.0}", max_hp.ceil())])
                } else { lang::tr("ui.hud.wildlife").to_owned() },
                pet_line,
                tex.subject_icon(ctx, assets, w.qb_path(world)),
                usize::from(person.is_some()) + usize::from(person.is_some_and(|c| c.owner == owner)),
            )
        }
        SelectedTarget::Livestock(id) => {
            let Some(a) = world.livestock.iter().find(|c| c.id == id) else {
                return;
            };
            let stages = &a.kind.pasture_definition(&world.resources).stages;
            let status = if a.waiting_for_promotion() {
                lang::tr("ui.hud.waiting_shepherds_change_their_posts").to_owned()
            } else if a.following() {
                lang::tr("ui.hud.follow_shepherds_back_ranch").to_owned()
            } else if a.stray {
                lang::tr("ui.hud.lost_waiting_shepherd_recover").to_owned()
            } else if a.eating() {
                lang::tr("ui.hud.we_re_eating_feed").to_owned()
            } else if a.going_to_bed() {
                lang::tr("ui.hud.pasture_to_bed").to_owned()
            } else if a.sleeping() {
                lang::tr("ui.hud.pasture_sleeping").to_owned()
            } else if a.slaughter_marked {
                lang::tr("ui.hud.waiting_shepherds_slaughter_cancel").to_owned()
            } else if a.malnourished(&world.resources) {
                lang::tr("ui.hud.malnutrition_sustained_loss_blood_suspension").to_owned()
            } else if a.hungry(&world.resources) {
                lang::tr("ui.hud.hungry_looking_feed").to_owned()
            } else if let Some(action) = a.chat_status() {
                action.to_owned()
            } else if let Some(hours) = stages.hatch_in(a.growth_left) {
                lang::trf("ui.hud.eggs_joe_incubation_hours", &[format_args!("{hours:.1}")])
            } else if a.growth_left > 0.0 {
                lang::trf("ui.hud.young_animals_about_adults_hours", &[format_args!("{:.1}", a.growth_left)])
            } else if let Some((item, _)) = a.kind.habitat(world).renewable {
                let action = if a.kind.pasture_definition(&world.resources).products.as_ref().is_some_and(|p| p.collect_node) {
                    lang::tr("ui.hud.may_find")
                } else { lang::tr("ui.hud.produces") };
                lang::trf("ui.hud.approximately_hours_later", &[format_args!("{:.1}", a.renewal_left),
                            format_args!("{action}"),
                            format_args!("{}", world.resources.get(item).display_name)])
            } else if matches!(a.kind, sh_sim::LivestockKind::Rabbit | sh_sim::LivestockKind::Custom(_)) {
                lang::tr("ui.hud.adults_who_participate_breeding").to_owned()
            } else {
                let Some(data) = &world.resources.vanilla else { return };
                let rule = if a.kind == sh_sim::LivestockKind::Sheep {
                    &data.animal_products.wool
                } else {
                    &data.animal_products.eggs
                };
                let product = &world.resources.get(rule.product.item).display_name;
                if a.wool_ready(&world.resources) {
                    lang::trf("ui.hud.s_available_waiting_shepherds", &[format_args!("{product}")])
                } else if a.renewal_left == 0.0 {
                    lang::trf("ui.hud.waiting_production_begin", &[format_args!("{product}")])
                } else {
                    lang::trf("ui.hud.approximately_outputs_hours", &[format_args!("{:.1}", a.renewal_left), format_args!("{product}")])
                }
            };
            (
                lang::trf("ui.hud.pasture_3", &[format_args!("{}", a.kind.pasture_definition(&world.resources).display_name)]),
                if let Some(stats) = &a.stage(&world.resources).animal {
                    lang::trf("ui.hud.pasture_life_heat_social", &[format_args!("{}", a.pasture_id),
                        format_args!("{}", a.hp),
                        format_args!("{}", stats.health),
                        format_args!("{:.0}", a.calories),
                        format_args!("{:.0}", a.social_satisfaction()),
                        format_args!("{}", stats.social.maximum)])
                } else { lang::trf("ui.hud.pasture", &[format_args!("{}", a.pasture_id)]) },
                if let Some(effect) = a.climate {
                    lang::trf("ui.hud.move_down", &[format_args!("{}", a.climate_label().unwrap()),
                        format_args!("{:.0}", (1.0 - effect.speed) * 100.0),
                        format_args!("{status}")])
                } else { status },
                tex.subject_icon(ctx, assets, a.stage(&world.resources).model(a.id, a.renewal_left > 0.0, world.biome)),
                usize::from(a.can_slaughter(&world.resources) || a.slaughter_marked),
            )
        }
        SelectedTarget::Visitor(id) => {
            let Some(v) = world.visitor_info(id) else { return; };
            (
                lang::resolve_text(v.name),
                lang::resolve_text(v.activity),
                v.notice.map_or_else(String::new, |b| lang::resolve_text(&b.title)),
                if let Some(look) = v.outfit {
                    tex.traveler_portrait(ctx, assets, look.appearance, None, &look.layers)
                } else { tex.subject_icon(ctx, assets, v.model) },
                usize::from(v.notice.is_some()) + usize::from(world.find_action(owner, id).is_some()),
            )
        }
        SelectedTarget::Traveler(id) => {
            let Some(t) = world.travelers.iter().find(|c| c.id == id) else {
                return;
            };
            use sh_sim::traveler::VisitStage;
            let (status, description) = match t.stage {
                VisitStage::Sightseeing => (t.sightseeing_status(world),
                    lang::tr("ui.hud.we_ve_booked_bed_time")),
                VisitStage::ToBed => (lang::tr("ui.hud.travel_passenger_beds").into(), lang::tr("ui.hud.take_seven_hour_rest_while")),
                VisitStage::Sleeping => (lang::trf("ui.hud.resting_remaining_hours", &[format_args!("{:.1}", t.stay_hours_left)]),
                    lang::tr("ui.hud.when_i_wake_up_i")),
                VisitStage::Leaving => (lang::tr("ui.hud.leaving_town").into(), lang::tr("ui.hud.s_heading_out_town")),
            };
            (
                lang::trf("ui.hud.travelers", &[format_args!("{}", t.name)]),
                status,
                description.to_owned(),
                tex.traveler_portrait(ctx, assets, t.appearance_id, t.hat, &[]),
                0,
            )
        }
        SelectedTarget::StandaloneLadder(id) => {
            let Some(lad) = world.standalone_ladders.iter().find(|l| l.id == id) else {
                return;
            };
            let built_n = lad.built.iter().filter(|&&b| b).count();
            (
                lang::trf("ui.hud.independent_ladders", &[format_args!("{}", lad.id)]),
                lang::trf("ui.hud.height_blocks_built", &[format_args!("{}", lad.height), format_args!("{built_n}"), format_args!("{}", lad.height)]),
                if lad.teardown {
                    lang::tr("ui.hud.dismantling_ladder_top_down").to_owned()
                } else {
                    lang::tr("ui.hud.hearthlings_cross_cliffs_walls_mines").to_owned()
                },
                tex.subject_icon(ctx, assets, "stonehearth/data/build/prototypes/ladder/ladder.qb"),
                usize::from(!lad.teardown),
            )
        }
        SelectedTarget::DroppedItem(id) => {
            let Some(d) = world.dropped_items.by_id(id) else { return; };
            let def = world.resources.get(d.kind);
            cancel_haul = world.can_cancel_item_haul(owner, d);
            pick_up = world.can_loot_directly(owner, d);
            let usable = d.build_voxels == 0 && d.reserved_by.is_none() && world.drop_owner(d) == Some(owner);
            quality = d.quality;
            maker = world.maker_name(d.maker);
            let placeable = d.build_voxels == 0 && def.meta.furniture.is_some();
            let seed = world.can_use_seed(owner, d.kind);
            let loose = world.loose_seed_stock(owner, d.kind);
            let tonic = world.resources.tonics().find(d.kind);
            let detail = if d.build_voxels > 0 {
                lang::trf("ui.hud.building_materials_surplus_s_still", &[format_args!("{}", d.build_voxels)])
            } else if seed {
                sh_assets::i18n::t("stonehearth.data.commands.use_seeds.description")
            } else if let Some((have, need)) = loose {
                lang::trf("ui.farm.loose_seed_cost", &[format_args!("{}", def.display_name), format_args!("{have}"), format_args!("{need}")])
            } else if world.resources.encounters.scrolls.contains_key(&d.kind) {
                lang::tr("ui.hud.read_scrolls_learn_picture_s").into()
            } else if let Some(t) = tonic {
                tonics::description(world.resources.tonics(), t)
            } else if placeable {
                lang::tr("ui.hud.s_finished_product_2").to_owned()
            } else if let Some(description) = world.decay_stage(d.kind, d.food).and_then(|s| s.description.as_ref()) {
                description.clone()
            } else if def.meta.food.is_some() {
                lang::trf("ui.hud.food_items_remaining_grandpa", &[format_args!("{}", d.food.portions)])
            } else if def.meta.equipment.is_some() {
                lang::tr("ui.hud.equipment_items_self_replacement_hearthlings").to_owned()
            } else if let Some(labels) = &def.meta.herb_properties {
                labels.to_string()
            } else {
                lang::trf("ui.hud.ground_materiel_value_g", &[format_args!("{}", def.meta.net_worth_gold)])
            };
            (
                def.display_name.clone(),
                detail,
                if d.clear_requested_by.is_some() { lang::tr("ui.hud.waiting_clearance") }
                else if d.reserved_by.is_some() { lang::tr("ui.hud.he_s_moved_worker_s") } else if d.loot_requested_by.is_some() { lang::tr("ui.hud.marked_pick_up") }
                else if remote { lang::tr("ui.hud.materials_other_towns") }
                else if d.haul_paused { lang::tr("ui.hud.haul_paused") }
                else if d.camp_loot.is_some_and(|loot| loot.camp == 0) { lang::tr("ui.hud.unclaimed_loot") }
                else if d.camp_loot.is_some() { lang::tr("ui.hud.camp_loot") }
                else if seed { lang::tr("ui.hud.feeds_used_unlock_crops") }
                else if tonic.is_some() && world.drop_owner(d) == Some(owner) { lang::tr("ui.hud.reagents_used_cover_city_s") }
                else if placeable { lang::tr("ui.hud.click_put_directly_right") }
                else if d.stored_slot.is_some() { lang::tr("ui.hud.in_stockpile") }
                else { lang::tr("ui.hud.waiting_move_storage_area_use") }.to_owned(),
                world.decay_stage(d.kind, d.food).and_then(|s| s.model.as_deref())
                    .and_then(|p| tex.subject_icon(ctx, assets, p)).or_else(|| Some(tex.resource_icon(ctx, assets, d.kind))),
                usize::from(pick_up || cancel_haul)
                    + usize::from(usable && (placeable || seed || tonic.is_some() || world.resources.encounters.scrolls.contains_key(&d.kind)))
                    + usize::from(usable && loose.is_some()),
            )
        }
        SelectedTarget::Building(id) => {
            let Some(b) = world.building(id) else {
                return;
            };
            let is_designing = b.phase == sh_sim::ConstructionPhase::Designing;
            let (scaffolds, ladders) = b.active_support_counts();
            let resume = b.editable() && state.revising_site(id);
            if b.owner == owner && !resume && !b.free_build && !b.work_phase().evacuating()
                && b.phase != sh_sim::ConstructionPhase::Completed {
                bill = Some(crate::ui_build_designer::SiteBill::selected(ctx, world, b));
            }
            let detail_line = if is_designing && bill.is_some() {
                lang::trf("ui.hud.we_re_going_work_structure", &[format_args!("{}", b.voxels.len()), format_args!("{}", b.fixtures.len())])
            } else if is_designing {
                let cells = b.remaining_voxels(&world.resources);
                let (materials, fragments) = world.building_material_stock(b.owner);
                let need = world.resources.building_materials()
                    .filter(|mat| cells[mat.slot()] > 0)
                    .map(|mat| {
                        let rule = world.resources.building_resource(mat);
                        let name = &rule.name;
                        let left = fragments[mat.slot()];
                        let n = cells[mat.slot()].saturating_sub(left).div_ceil(rule.stacks);
                        let stock = materials[mat.slot()];
                        if left == 0 { lang::trf("ui.hud.inventory_3", &[format_args!("{name}"), format_args!("{n}"), format_args!("{stock}")]) }
                        else { lang::trf("ui.hud.inventory_rest_blocks", &[format_args!("{name}"), format_args!("{n}"), format_args!("{stock}"), format_args!("{left}")]) }
                    }).collect::<Vec<_>>().join(" · ");
                lang::trf("ui.hud.we_re_going_work_spare", &[format_args!("{need}"), format_args!("{}", b.fixtures.len())])
            } else if let Some(status) = b.closing_status() {
                if scaffolds + ladders == 0 { status.to_owned() }
                else { lang::trf("ui.hud.scaffold_blocks_ladder_section", &[format_args!("{status}"), format_args!("{scaffolds}"), format_args!("{ladders}")]) }
            } else if bill.is_some() && !b.unreachable_cells.is_empty() {
                lang::trf("ui.hud.we_re_blocked_we_re", &[format_args!("{}", b.phase.label()), format_args!("{}", b.unreachable_cells.len())])
            } else if let Some(help) = bill.as_ref().and_then(|b| b.staffing) {
                lang::trf("ui.hud.open_site_see_details", &[format_args!("{}", help.title)])
            } else if scaffolds + ladders > 0 {
                lang::trf("ui.hud.scaffold_blocks_ladder_section", &[format_args!("{}", b.phase.label()), format_args!("{scaffolds}"), format_args!("{ladders}")])
            } else {
                format!("{} × {} × {}　{}", b.size.x, b.size.z, b.size.y, b.phase.label())
            };
            let activity_line = if resume {
                lang::tr("ui.hud.blueprint_being_modified_so_modified").to_owned()
            } else if b.owner == owner && b.phase == sh_sim::ConstructionPhase::Completed && world.town(owner).orders.barracks == Some(id) {
                lang::trf("ui.hud.barracks_status", &[format_args!("{}", world.barracks_guards(b.owner))])
            } else if b.owner == owner && b.phase.evacuating() && !b.unreachable_cells.is_empty() {
                lang::trf("ui.hud.evacuation_blocked_point_magnifier_position", &[format_args!("{}", b.unreachable_cells.len())])
            } else if b.debris_settling() {
                lang::tr("ui.hud.all_structures_dismantled").to_owned()
            } else if b.phase == sh_sim::ConstructionPhase::Demolishing {
                lang::trf("ui.hud.dismantling_shang_yu_blocks", &[format_args!("{}", b.voxels.len())])
            } else if is_designing {
                if b.owner == owner { lang::tr("ui.hud.confirms_when_construction_begins_workers").to_owned() } else { lang::tr("ui.hud.waiting_town_confirm_start_work").to_owned() }
            } else if b.phase == sh_sim::ConstructionPhase::Paused {
                crate::ui_build_designer::paused_summary(world, b)
            } else if let Some(ref miss) = b.missing_reason {
                format!("⚠ {miss}")
            } else if b.phase == sh_sim::ConstructionPhase::Clearing {
                crate::ui_build_designer::ground_summary(world, b)
            } else if matches!(b.phase, sh_sim::ConstructionPhase::TeardownScaffolding | sh_sim::ConstructionPhase::Completed) {
                lang::trf("ui.hud.built_blocks_spare_parts_installed", &[format_args!("{}", b.placed_voxel_count()), format_args!("{}", b.placed_fixture_count())])
            } else if bill.is_some() || b.free_build {
                lang::trf("ui.hud.construction_spare_parts_2", &[format_args!("{}", b.placed_voxel_count()),
                            format_args!("{}", b.voxels.len()),
                            format_args!("{}", b.placed_fixture_count()),
                            format_args!("{}", b.fixtures.len())])
            } else {
                let cells = world.site_materials(b).unpaid();
                let (_, fragments) = world.building_material_stock(b.owner);
                let need = world.resources.building_costs_after(&cells, &fragments);
                let summary = world.resources.building_materials().zip(need).filter(|(_, n)| *n > 0)
                    .map(|(mat, n)| format!("{} {n}", world.resources.building_resource(mat).name))
                    .collect::<Vec<_>>().join(" / ");
                let remaining = if summary.is_empty() { String::new() } else { lang::trf("ui.hud.residual_requirements", &[format_args!("{summary}")]) };
                lang::trf("ui.hud.construction_spare_parts", &[format_args!("{}", b.placed_voxel_count()),
                        format_args!("{}", b.voxels.len()),
                        format_args!("{}", b.placed_fixture_count()),
                        format_args!("{}", b.fixtures.len()),
                        format_args!("{remaining}")])
            };
            (
                b.name.clone(),
                detail_line,
                activity_line,
                Some(tex.build_menu.clone()),
                if resume { 1 } else { usize::from(b.owner == owner && !b.unreachable_cells.is_empty())
                    + usize::from(b.owner == owner && b.phase != sh_sim::ConstructionPhase::Demolishing) * (usize::from(is_designing)
                    + usize::from(b.editable() && state.site_edit.is_none())
                    + usize::from(b.phase == sh_sim::ConstructionPhase::Completed)
                    + usize::from(!is_designing && b.phase != sh_sim::ConstructionPhase::Completed)
                    + usize::from(state.dev_god_mode && b.phase != sh_sim::ConstructionPhase::Completed) + 1) },
            )
        }
        SelectedTarget::CampProp(id) => {
            let Some(prop) = world.props.iter().find(|p| p.id == id) else { return };
            let Some(player) = world.players.iter().find(|p| p.player_id == prop.owner) else { return };
            let (name, activity, icon) = match prop.kind {
                sh_sim::PropKind::CampStandard => {
                    let buff = world.displayed_banner(prop.owner);
                    let description = if buff == sh_sim::TownBannerBuff::None { lang::tr("ui.hud.camp_flag_2") } else { buff.label() };
                    (lang::tr("ui.hud.camp_flag").to_owned(), description, Some("stonehearth/ui/game/start_menu/images/town.png"))
                }
                sh_sim::PropKind::Firepit => {
                    let uri = prop.hearth_uri.as_deref().unwrap_or("stonehearth:decoration:firepit");
                    let entry = assets.catalog.get(uri);
                    let name = entry.map_or_else(|| lang::tr("ui.hud.camp_fires").to_owned(), |e| e.display_name.clone());
                    let status = if prop.fire.is_lit() { lang::tr("ui.hud.flames_burning") }
                        else if prop.fire == sh_sim::firepit::FireState::Fueled { lang::tr("ui.hud.we_ve_got_wood_light") }
                        else { lang::tr("ui.hud.fire_out") };
                    (name, status, entry.and_then(|e| e.icon_path.as_deref()))
                }
            };
            let icon = icon.and_then(|path| tex.get_or_load_icon(ctx, assets, path));
            let details = if prop.owner == owner { lang::trf("ui.hud.rotated_relocated", &[format_args!("{}", player.town_name)]) }
                else { player.town_name.clone() };
            (name, details, activity.to_owned(), icon, 3 * usize::from(prop.owner == owner))
        }
        SelectedTarget::Furniture(id) => {
            let Some(b) = world.furniture.iter().find(|b| b.id == id) else {
                state.storage_links = None;
                actions.clear_selection = true;
                return;
            };
            if b.built && b.owner == owner {
                book = assets.vanilla.kingdoms.iter().filter_map(|k| k.guide.as_ref()).find(|g| g.item == b.uri);
                if let Some(guide) = book { guide::window(ctx, tex, assets, guide, id); }
            }
            if b.built && b.fish_trap().is_some() {
                activities::draw(ctx, tex, assets, world, b, !remote && b.owner == owner, actions);
                return;
            }
            if b.treasure.is_some() {
                let Some(entry) = assets.catalog.get(&b.uri) else { return };
                let Some(data) = &world.resources.vanilla else { return };
                let treasure = &data.treasure.objects[&b.uri];
                let available = world.can_open_loot(owner, b);
                let status = if available { lang::tr("ui.hud.openable") }
                    else if b.owner != owner { lang::tr("ui.hud.belongs_other_towns") } else { lang::tr("ui.hud.once_camp_s_cleared_s") };
                (entry.display_name.clone(), status.to_owned(), treasure.description.clone(),
                 tex.get_or_load_icon(ctx, assets, "stonehearth/data/commands/open_loot/open_loot.png"), usize::from(available))
            } else {
            let item = assets.catalog.get(&b.uri);
            let image = item
                .and_then(|e| e.icon_path.as_deref())
                .and_then(|p| tex.subject_icon(ctx, assets, p))
                .or_else(|| item.and_then(|e| tex.subject_icon(ctx, assets, &e.qb_path)));
            let is_door = world.can_lock_door(owner, b);
            let is_bed = b.is_bed;
            let is_lamp = b.lamp_mode != sh_sim::building::LampMode::None && !b.fire.is_pit();
            quality = b.quality;
            maker = world.maker_name(b.maker);
            let bench_job = crate::ui_workshop::workbench_job_for_uri(world, &b.uri);
            let is_bench = bench_job.is_some();
            if let Some(job) = bench_job && let Some(order) = world.bench_order(id)
                && let Some(recipe) = world.workshop_recipe(b.owner, job, &order.recipe_id) {
                production = Some((order, recipe));
            }
            if b.built && !b.should_restock && let Some(job) = world.filling_job(&b.uri)
                && world.workshop_recipes(b.owner, job).any(|r| r.processes_at(&b.uri)) {
                filling::draw(ctx, tex, assets, world, b, job, !remote && b.owner == owner, actions);
            } else if b.built && (world.resources.activities.training.contains_key(&b.uri)
                || world.resources.activities.aquatic.iter().any(|species| species.captive == b.uri)
                || world.resources.activities.piles.contains_key(&b.uri)
                || world.resources.activities.research.contains_key(&b.uri)
                || world.resources.activities.fishing.contains_key(&b.uri)
                || world.resources.activities.refits.contains_key(&b.uri)
                || matches!(b.activity.as_deref(), Some(sh_sim::activities::Activity::Recover { .. }))) {
                activities::draw(ctx, tex, assets, world, b, !remote && b.owner == owner, actions);
            } else if b.built && let Some(rule) = b.extension_rule(&world.resources)
                && rule.kind != sh_assets::fixtures::ExtensionKind::Pipe {
                extensions::draw(ctx, tex, assets, world, b, owner, rule, actions);
            } else if b.built && let Some(defs) = &world.crops.planters && let Some(pot) = defs.pots.get(&b.uri) {
                planters::draw(ctx, tex, assets, world, b, !remote && b.owner == owner, defs, pot,
                    &mut settings.classic_planter, actions);
            } else if !remote && b.built && !is_bed && let Some(st) = &b.storage
                && st.fuel.as_ref().is_none_or(|bin| world.resources.fuel_filters.contains_key(&bin.station)) {
                stockpile::draw_window(ctx, tex, assets, state, world, owner, stockpile::Store::Box(b, st), actions);
            }
            let mut detail = item.map_or(lang::tr("ui.hud.furniture"), |e| e.category.label()).to_owned();
            if let Some(food) = b.servings() {
                let d = &world.resources.activities.service[&b.uri];
                let kind = if d.cup.is_some() { lang::tr("ui.hud.drinks") } else { lang::tr("ui.hud.food_2") };
                detail = lang::trf("ui.hud.remaining_grandpa", &[format_args!("{kind}"), format_args!("{}", food.portions), format_args!("{}", d.count)]);
                if d.replace { detail.push_str(lang::tr("ui.hud.we_ll_make_up_when")); }
            }
            if b.built && let Some(rule) = world.crops.pollinators.get(&b.uri) {
                let status = if !rule.active[world.season as usize] { lang::tr("ui.hud.sleeping_season") }
                    else if world.terrain.is_sheltered(b.cell.x, b.cell.y + 3, b.cell.z) { lang::tr("ui.hud.s_cover_top") }
                    else { match b.pollination.and_then(|s| s.available) {
                        Some(0) => lang::tr("ui.hud.missing_flower_source"),
                        Some(n) if n > rule.targets.saturating_mul(4) => lang::tr("ui.hud.s_plenty_flowers"),
                        Some(_) => lang::tr("ui.hud.normal_pollination"),
                        None => lang::tr("ui.hud.waiting_pollination"),
                    } };
                let score = b.pollination.map_or(0, |s| s.score);
                detail = lang::trf("ui.hud.scope_blocks_score", &[format_args!("{status}"),
                    format_args!("{}", rule.range),
                    format_args!("{score}"),
                    format_args!("{}", rule.max_score)]);
            } else if b.built && let Some(ward) = b.titan_ward {
                let spec = world.resources.get(ward.kind).meta.titan_ward.as_ref().expect_text("ui.hud.deployed_boundary_defined_halo");
                if b.owner == owner && !b.should_restock {
                    service = Some(engineer::Service::fixture(world, b));
                }
                detail = lang::trf("ui.hud.boundaries_blocks_long_time", &[format_args!("{:.0}", spec.radius),
                    format_args!("{:.0}", b.hp),
                    format_args!("{:.0}", b.max_hp)]);
            } else if b.built && b.barrier_work_units.is_some() {
                if b.owner == owner && !b.should_restock && b.hp < b.max_hp {
                    service = Some(engineer::Service::fixture(world, b));
                }
                let state = if !is_door { detail.as_str() } else if b.locked { lang::tr("ui.hud.locked") } else { lang::tr("ui.hud.open_access") };
                detail = lang::trf("ui.hud.long_time_2", &[format_args!("{state}"), format_args!("{:.0}", b.hp), format_args!("{:.0}", b.max_hp)]);
            } else if is_door {
                detail = format!("{detail} · {}", if b.locked { lang::tr("ui.hud.locked") } else { lang::tr("ui.hud.open_access") });
            } else if is_bed {
                let owner_name = b
                    .owner_citizen
                    .and_then(|oid| world.citizens.by_id(oid))
                    .map(|c| c.name.as_str())
                    .or_else(|| world.travelers.iter().find(|t| t.bed_id == b.id).map(|t| t.name.as_str()))
                    .unwrap_or(if b.priority_care { lang::tr("ui.hud.priority_care") } else if b.for_travelers { lang::tr("ui.hud.s_travelers") } else { lang::tr("ui.hud.public_beds") });
                detail = format!("{detail} · {owner_name}");
            } else if b.delivery == sh_sim::installation::Delivery::AwaitingReplacement {
                let kind = world.resources.find(&b.uri).expect_text("ui.hud.supplementary_blueprint_must_registered_kind");
                if b.owner == owner {
                    replacement_recipe = world.blueprint_recipe(owner, kind, None);
                }
                detail = lang::tr("ui.hud.rebuilding_original_address_waiting_same").to_owned();
            } else if b.is_siege_gizmo() {
                if b.owner == owner && b.built && !b.should_restock {
                    service = Some(engineer::Service::fixture(world, b));
                }
                detail = lang::trf("ui.hud.remaining_long_time", &[format_args!("{}", if b.siege_is_turret { lang::tr("ui.hud.defense_cannons") } else { lang::tr("ui.hud.mechanical_trap") }),
                        format_args!("{}", b.ammo),
                        format_args!("{}", b.max_ammo),
                        format_args!("{:.0}", b.hp.max(0.0)),
                        format_args!("{:.0}", b.max_hp)]);
            } else if let Some(text) = devices::status(world, b) {
                detail = text;
            } else if b.is_market_stall() {
                detail = if let Some(t) = world.traders.iter().find(|t| t.stall == Some(id)) {
                    format!("{} · {}", lang::resolve_text(&t.shop_name), if world.stall_ready(id) { lang::tr("ui.hud.open_business") } else { lang::tr("ui.hud.i_m_getting_ready_show") })
                } else if world.managed_stall(b) { lang::tr("ui.hud.market_booths_when_market_opens").to_owned() }
                    else if world.weather == sh_sim::WeatherKind::Titanstorm { lang::tr("ui.hud.market_booths_timeout_storm").to_owned() }
                    else if !world.trader_calls_open(b.owner) { lang::tr("ui.hud.market_booths_wait_commercial_open").to_owned() }
                    else if b.stall_cooldown_hours > 0.0 { lang::trf("ui.hud.market_booths_cool_h", &[format_args!("{:.1}", b.stall_cooldown_hours)]) }
                    else { lang::tr("ui.hud.market_booths_call_merchants").to_owned() };
            } else if world.is_sale_shelf(id) {
                let units: u32 = world.shelf_offers(id).iter().map(|row| row.3).sum();
                detail = lang::trf("ui.hud.sales_shelf_s_sale_passengers", &[format_args!("{units}")]);
            } else if let Some(bin) = b.storage.as_ref().and_then(|s| s.fuel.as_ref()) {
                let rule = &world.resources.fuels[&bin.station];
                let status = if b.has_fuel(&world.resources) { lang::tr("ui.hud.fuel") } else { lang::tr("ui.hud.fuel_shortage") };
                detail = lang::trf("ui.hud.appointments_each_batch", &[format_args!("{status}"),
                    format_args!("{}", bin.units(rule)),
                    format_args!("{}", world.fuel_reserved(b)),
                    format_args!("{}", rule.per_use)]);
            } else if let Some(st) = &b.storage {
                let used = st.items.len() + st.installation_claims.len();
                let filter = if st.categories.is_none() { lang::tr("ui.hud.all_2") } else { lang::tr("ui.hud.filtered") };
                detail = lang::trf("ui.hud.storage_crate_blocks", &[format_args!("{used}"), format_args!("{}", st.capacity), format_args!("{filter}")]);
                if st.reserved_slots > 0 {
                    detail.push_str(&lang::trf("ui.hud.retention", &[format_args!("{}", st.reserved_slots)]));
                }
            }
            (
                {
                    let name = item.map_or_else(|| b.uri.clone(), |e| e.display_name.clone());
                        if world.town(b.owner).story.amberstone == sh_sim::AmberstoneStage::Housing
                            && let Some(h) = world.amberstone_housing_at(b)
                        {
                            lang::trf("ui.hud.s_empty_bed_charm", &[format_args!("{}", h.beds.len()),
                                format_args!("{}", h.required),
                                format_args!("{:.1}", h.appeal),
                                format_args!("{}", h.min_appeal),
                                format_args!("{name}")])
                        } else {
                            match b.uri.as_str() {
                                "stonehearth:amberstone:charging_pedestal" if b.built =>
                                    format!("{name} [{}%]", u32::from(world.town(b.owner).story.amberstone_progress.charge) * 100 / 70),
                                sh_sim::campaigns_titan::SLAYER if b.built && world.campaigns.titan.owner == Some(b.owner) =>
                                    format!("{name} [{}%]", world.town(b.owner).story.titan.percent()),
                                _ => name,
                            }
                    }
                },
                if b.should_restock {
                    b.reserved_by.and_then(|cid| world.citizens.by_id(cid))
                        .map_or_else(|| lang::tr("ui.hud.waiting_porters_available_warehouse_slots").into(),
                            |c| lang::trf("ui.hud.fetching_unlockable", &[format_args!("{}", c.name)]))
                } else if b.is_patch_stone(&world.resources) { lang::tr("ui.hud.terrain_being_generated_t_move").into() }
                else if let Some(status) = world.nest_status(b) { status }
                else if world.ceremony_monument(id) { lang::tr("ui.hud.s_promotion_monument_being_upgraded").into() }
                else if world.summoner_locked(id) { lang::tr("ui.hud.call_storm_t_move_now").into() } else { detail },
                if b.should_restock {
                    if b.reserved_by.is_some() { lang::tr("ui.hud.other_organiser") } else { lang::tr("ui.hud.waiting_close") }
                } else if b.built && is_bed && b.owner == owner {
                    world.bed_change_problem(owner, b).unwrap_or(lang::tr("ui.hud.free_adjustable_bed_use"))
                } else { match b.delivery {
                    sh_sim::installation::Delivery::Landmark => lang::tr("ui.hud.landmark_fixture"),
                    _ if b.built => lang::tr("ui.hud.placed"),
                    sh_sim::installation::Delivery::AwaitingReplacement if b.owner == owner && world.installation_stock(owner, &b.uri) > 0 =>
                        lang::tr("ui.hud.same_product_waiting_workers_delivery"),
                    sh_sim::installation::Delivery::AwaitingReplacement => lang::tr("ui.hud.waiting_same_product_completed_automatically"),
                    sh_sim::installation::Delivery::AwaitingCraft { .. } => lang::tr("ui.hud.waiting_craft_and_place"),
                    sh_sim::installation::Delivery::Construct => lang::tr("ui.build.build_on_site"),
                    sh_sim::installation::Delivery::AwaitingPlant(_) => lang::tr("ui.hud.waiting_workers_gather_their_plants"),
                    sh_sim::installation::Delivery::Relocating(_) => lang::tr("ui.hud.pending_relocation_originals"),
                    sh_sim::installation::Delivery::Waiting(_) if b.requires_geomancer(&world.resources) => lang::tr("ui.hud.waiting_geologist_placed"),
                    sh_sim::installation::Delivery::Waiting(_) => lang::tr("ui.hud.waiting_builders_pick_up_pieces"),
                    sh_sim::installation::Delivery::Carrying(id) => match world.citizens.by_id(id) {
                        Some(c) if c.anim_state == sh_sim::AnimState::CastGeomancer => {
                            if c.anim_time >= c.geomancer_cast_seconds(&world.resources) {
                                lang::tr("ui.hud.waiting_hearthlings_give_up_their")
                            } else { lang::tr("ui.hud.geologist_s_working") }
                        }
                        Some(c) if c.placing_fixture() => lang::tr("ui.hud.workers_dropping_finished_product"),
                        Some(c) if c.path.is_empty() && c.anim_state == sh_sim::AnimState::CarryIdle =>
                            lang::tr("ui.hud.waiting_hearthlings_move_out_installation"),
                        Some(c) if c.anim_state == sh_sim::AnimState::Work => lang::tr("ui.hud.workers_being_installed"),
                        _ => lang::tr("ui.hud.workers_delivering_finished_product"),
                    },
                    sh_sim::installation::Delivery::OnSite if b.reserved_by.and_then(|id| world.citizens.by_id(id))
                        .is_some_and(|c| c.anim_state == sh_sim::AnimState::Work) => lang::tr("ui.hud.workers_being_installed"),
                    sh_sim::installation::Delivery::OnSite => lang::tr("ui.hud.finished_product_arrived_awaiting_installation"),
                } }.to_owned(),
                image,
                if b.owner != owner || world.ceremony_monument(id) { 0 }
                else if world.nest_locked(id) { usize::from(world.egg_model(b).is_none()) }
                else if world.summoner_locked(id) { usize::from(b.uri == sh_sim::campaigns_titan::SLAYER) }
                else { 1 + usize::from(world.can_undeploy(owner, b)) + usize::from(is_door)
                    + usize::from(replacement_recipe.is_some())
                    + usize::from(world.placed_tonic(owner, b).is_some())
                    + usize::from(world.can_move_furniture(owner, b))
                    + usize::from(b.owner == owner && b.built && matches!(b.uri.as_str(),
                        sh_sim::campaigns_titan::GONG | sh_sim::campaigns_titan::SLAYER)
                        && (world.titan_summoner(owner).is_some() || (b.uri == sh_sim::campaigns_titan::SLAYER
                            && world.campaigns.titan.owner == Some(owner))))
                    + usize::from(is_bed && b.built && !b.should_restock)
                    + usize::from(is_bed && world.bed_change_problem(owner, b).is_none())
                    + usize::from(is_bench && b.built && b.owner == owner)
                    + usize::from(world.travel_stall_icon(owner, b).is_some())
                    + usize::from(book.is_some())
                    + usize::from(world.nursery(b).is_some())
                    + usize::from(b.is_market_stall() && b.built && b.owner == owner)
                    + usize::from(is_lamp && !is_door && !is_bed) },
            )
            }
        }
        SelectedTarget::PastureZone(id) | SelectedTarget::TrappingZone(id)
        | SelectedTarget::FarmZone(id) | SelectedTarget::StockpileZone(id) if remote => {
            let (label, details) = match target {
                SelectedTarget::PastureZone(_) => {
                    let Some(z) = world.pasture_zones.iter().find(|z| z.id == id) else { return };
                    let count = world.livestock.iter().filter(|a| a.pasture_id == id).count();
                    (lang::tr("ui.hud.pasture_2").to_owned(), lang::trf("ui.hud.livestock", &[format_args!("{count}"), format_args!("{}", z.max_animals)]))
                }
                SelectedTarget::TrappingZone(_) => {
                    let Some(z) = world.trapping_zones.iter().find(|z| z.id == id) else { return };
                    (lang::tr("ui.hud.hunting_grounds").to_owned(), lang::trf("ui.hud.installed_trap", &[format_args!("{}", z.traps.len())]))
                }
                SelectedTarget::FarmZone(_) => {
                    let Some(z) = world.farm_zones.iter().find(|z| z.id == id) else { return };
                    (lang::resolve_text(&z.name), lang::trf("ui.hud.farm_blocks", &[format_args!("{}", z.size_xz.x), format_args!("{}", z.size_xz.y)]))
                }
                _ => {
                    let Some(z) = world.stockpile_zones.iter().find(|z| z.id == id) else { return };
                    let slots = world.stockpile_slots.iter().filter(|s| s.zone_id == id);
                    let used = slots.clone().filter(|s| s.occupied_by.is_some()).count();
                    (z.name.clone(), lang::trf("ui.hud.stockpile_used_blocks", &[format_args!("{used}"), format_args!("{}", slots.count())]))
                }
            };
            (label, details, lang::tr("ui.hud.teammate_area_click_player_name").to_owned(), None, 0)
        }
        SelectedTarget::PastureZone(_) | SelectedTarget::TrappingZone(_) => {
            crate::ui_animal_zones::draw(ctx, tex, assets, state, tool, world, owner, target, actions);
            return;
        }
        SelectedTarget::Ore(p) => {
            let Some(name) = world.ore_name(world.terrain.get(p.x, p.y, p.z)) else { return };
            (name.to_owned(), lang::tr("ui.hud.ore_vein").to_owned(),
                format!("X {}   Y {}   Z {}", p.x, p.y, p.z), None, 0)
        }
        SelectedTarget::MiningZone(id) => {
            let Some(mz) = world.mining_zones.iter().find(|z| z.id == id) else {
                return;
            };
            let rem = mz.remaining_count();
            (
                format!("{} {}", if mz.is_tunnel { lang::tr("ui.hud.mine_area") } else { lang::tr("ui.hud.custom_mine") }, mz.id),
                lang::trf("ui.hud.rest_diamonds_dig_up", &[format_args!("{rem}"), format_args!("{}", mz.cells.len()),
                    format_args!("{}", mz.min.y), format_args!("{}", mz.max.y), format_args!("{}", mz.max.y - mz.min.y + 1)]),
                if mz.paused { lang::tr("ui.hud.paused_undrilled").to_owned() }
                else if mz.exposed_indices.is_empty() { lang::tr("ui.hud.s_job_opening_we_need").to_owned() }
                else { lang::trf("ui.hud.number_extractives", &[format_args!("{}", mz.miners())]) },
                None,
                2,
            )
        }
        SelectedTarget::FarmZone(id) => {
            draw_farm_window(ctx, tex, assets, state, tool, world, owner, id, settings.classic_farm, actions);
            return;
        }
        SelectedTarget::StockpileZone(id) => {
            if let Some(zone) = world.stockpile_zones.iter().find(|z| z.id == id) {
                stockpile::draw_window(ctx, tex, assets, state, world, owner, stockpile::Store::Zone(zone), actions);
            }
            return;
        }
        SelectedTarget::Mount(id) => {
            use crate::settings::hotkeys::{Command, WALK, WALKING};
            let biome = &world.resources.biomes[world.mount_slot() as usize];
            let Some(spec) = &biome.mount else { return };
            let perch = world.players.iter().find(|p| p.player_id == id).and_then(|p| p.perch);
            let drake = world.walkers.get(&id).and_then(|w| w.mount)
                .map_or_else(|| perch.is_some_and(|p| p.fire_drake), |m| m.fire_drake);
            let name = spec.display_name(drake);
            let icon = spec.fire_drake.as_ref().filter(|_| drake).map(|d| d.icon.as_str())
                .or(spec.icon.as_deref()).unwrap_or(&biome.card);
            let mount = settings.shown_key(WALKING, Command::Interact);
            let walk = settings.key_label(WALK);
            let circling = perch.is_some_and(|anchor| anchor.circling);
            (name.to_owned(),
                lang::trf("client.walk.mount_now", &[format_args!("{mount}")]),
                if circling { lang::tr("client.walk.circling").to_owned() }
                else { lang::trf("client.walk.visit", &[format_args!("{walk}"), format_args!("{name}")]) },
                tex.get_or_load_icon(ctx, assets, icon), 0)
        }
        SelectedTarget::Signal(id) => {
            let Some(ping) = world.signal_pings.iter().find(|p| p.id == id) else { return };
            (lang::tr("ui.hud.map_signal").to_owned(), lang::trf("ui.hud.s_signal", &[format_args!("{}", ping.sender_name)]),
                lang::trf("ui.hud.approximately_disappear_seconds", &[format_args!("{:.0}", ping.ttl.ceil())]), None, 0)
        }
        SelectedTarget::Party(idx) | SelectedTarget::AlliedParty(_, idx) => {
            let pidx = (idx as usize).min(sh_sim::PARTY_COUNT - 1);
            let leader = if let SelectedTarget::AlliedParty(id, _) = target { id } else { owner };
            let party = &world.town(leader).parties[pidx];
            let count = world.citizens.iter().filter(|c| c.owner == leader && c.party == Some(idx)).count();
            let icon_path = format!("stonehearth/ui/game/start_menu/images/party_{}.png", pidx + 1);
            (
                party.name.clone(),
                if party.pending_count() > 0 {
                    lang::trf("ui.hud.people_execute_orders", &[format_args!("{}", party.order_label()),
                        format_args!("{}", party.pending_count()),
                        format_args!("{}", count)])
                } else { lang::trf("ui.hud.prepared_members_hearthlings", &[format_args!("{count}"), format_args!("{}", party.order_label())]) },
                if remote { lang::tr("ui.hud.teammate_s_flag_click_player") }
                else { lang::tr("ui.hud.use_flag_action_above_give") }.to_owned(),
                tex.get_or_load_icon(ctx, assets, &icon_path),
                1 + usize::from(party.order.target_pos().is_some()),
            )
        }
    };
    if let Some(c) = local_citizen.filter(|c| state.rescue_patient == Some(c.id) && care::rescue_command(c, owner).is_some()) {
        if !rescue::panel(ctx, world, c, actions) { state.rescue_patient = None; }
    } else {
        state.rescue_patient = None;
    }
    let info = world.ace_enabled() && settings.show_component_info && !details.is_empty();
    if !info || state.entity_info != Some(target) { state.entity_info = None; }
    if state.entity_info.is_some() {
        let mut opened = true;
        egui::Window::new(&name).id(egui::Id::new("ace_entity_details")).open(&mut opened)
            .default_width(340.0).resizable(false).show(ctx, |ui| {
                ui.label(&details);
                if !activity.is_empty() { ui.separator(); ui.label(&activity); }
                if let SelectedTarget::Citizen(id) = target && let Some(c) = world.citizens.by_id(id) {
                    ui.separator();
                    for item in c.gear.slots.iter().flatten() { ui.label(&item.name); }
                }
            });
        if !opened { state.entity_info = None; }
    }
    let alteration = match target {
        SelectedTarget::Furniture(id) | SelectedTarget::HarvestNode(id) if !remote => Some(id),
        _ => None,
    };
    let pending = alteration.and_then(|id| world.alteration_order(owner, id));
    let choices = alteration.filter(|_| pending.is_none()).map_or(&[][..], |id| world.alteration_choices(owner, id));
    let extra = extension.into_iter().flat_map(|(panel, id, subject)| panel.widgets.iter()
        .filter(move |w| w.matches(subject) && (w.action.is_empty() || owner == 0 || w.remote))
        .map(move |w| (panel, id, w)));
    let buttons = if remote { 0 } else { buttons + choices.len() + usize::from(pending.is_some()) + extra.clone().count() };
    let screen = ctx.screen_rect();
    //在排版后依据活动、描述和命令宽度扩展选中框。
    let measure = |text: &str, size| ctx.fonts(|f| {
        f.layout_no_wrap(text.to_owned(), crate::ui_game_skin::control_font(size), Color32::WHITE).size().x
    });
    let signature = maker.map(item::signature);
    let status_width = if production.is_some() || service.is_some() { 324.0 }
        else if active_citizen.is_some() { 246.0 }
        else if let Some(bill) = &bill { 64.0 + measure(bill.label(&activity), 15.0).min(350.0) }
        else if let Some(text) = &signature { measure(text, 13.0).min(350.0) }
        else { measure(&activity, 15.0) };
    let text_w = measure(&details, 17.0).max(status_width);
    if !screen.is_positive() { return; }
    let (menu_left, _, dock_scale) = crate::ui_menu::dock_geometry(ctx);
    let available = menu_left - screen.left() - 8.0 * dock_scale;
    let requested = (text_w + 126.0 + buttons as f32 * 51.0).max(500.0);
    //长描述可以稍微缩小，超长内容通过悬停阅读，避免选中单位时把底栏顶到第二行。
    let scale = (available / requested).clamp(dock_scale * 0.88, dock_scale);
    let width = requested.min(available / scale).max(500.0);
    let left = (screen.right() - screen.width() * 0.695 - width * scale).max(screen.left() + 4.0 * dock_scale);
    let slot = extension.filter(|_| assets.ui.slots.contains_key("slot:selection"));
    let extra_h = if slot.is_some() { 46.0 } else { 0.0 };
    let bottom = screen.bottom() - 13.0 - extra_h * scale;
    let pos = egui::pos2(left, (bottom - 116.0 * scale).max(screen.top()));
    let frame = Rect::from_min_size(pos, Vec2::new(width, 116.0) * scale);
    if let SelectedTarget::Citizen(id) = target && let Some(c) = world.citizens.by_id(id).filter(|c| c.golem.is_none()) {
        status_icons::draw(ctx, tex, assets, world, c, frame);
    } else if let SelectedTarget::Hostile(id) = target
        && let Some(unit) = world.hostiles.by_id(id).filter(|m| m.hp > 0.0)
    {
        status_icons::combat(ctx, tex, assets, &unit.buffs, frame);
    } else if let SelectedTarget::WildCritter(id) = target
        && let Some(buffs) = world.wild_critters.iter().find(|w| w.id == id).and_then(|w| w.hunt_buffs())
    {
        status_icons::combat(ctx, tex, assets, buffs, frame);
    } else if let SelectedTarget::Livestock(id) = target
        && let Some(a) = world.livestock.iter().find(|a| a.id == id)
    {
        status_icons::livestock(ctx, tex, assets, a, frame);
    }
    let transform = egui::emath::TSTransform::new(pos.to_vec2(), scale);
    let area = egui::Area::new(egui::Id::new("selection_details"))
        .order(Order::Background)
        .fixed_pos(egui::Pos2::ZERO)
        .default_size(Vec2::new(width, 116.0 + extra_h))
        .constrain_to(transform.inverse() * screen)
        .movable(false)
        .sense(Sense::click());
    ctx.set_transform_layer(area.layer(), transform);
    area.show(ctx, |ui| {
            let (outer, _) = ui.allocate_exact_size(Vec2::new(width, 116.0), Sense::hover());
        if let Some((panel, id, subject)) = slot {
            use crate::ui_mods::slots::{self, Detail};
            let r = Rect::from_min_size(outer.left_bottom(), Vec2::new(width, extra_h));
            let object = match target {
                SelectedTarget::DroppedItem(_) => world.dropped_items.by_id(id).map_or(0, |d| d.component_id.map_or(id, |v| v.get())),
                SelectedTarget::Furniture(_) => world.furniture.iter().find(|f| f.id == id)
                    .and_then(|f| f.component_id).map_or(0, |v| v.get()),
                _ => 0,
            };
            let kind = match panel.id.rsplit(':').next().unwrap() { "unit" => "citizen", other => other };
            ui.painter().rect_filled(r, 2.0_f32, Color32::from_black_alpha(180));
            skin::region(ui, r.shrink(4.0), |ui| {
                egui::ScrollArea::vertical().id_salt("extra_selection").show(ui, |ui| {
                    slots::draw(ui, tex, assets, world, id, subject, Detail {
                        slot: "slot:selection", kind, object, quality: quality as u8, ..Default::default()
                    }, actions);
                });
            });
        }
            let frame = Rect::from_min_max(
                outer.min + egui::vec2(0.0, 10.0),
                outer.max - egui::vec2(0.0, 4.0),
            );
            skin::picture(
                ui,
                tex,
                assets,
                "stonehearth/ui/game/unit_frame/images/unit-frame-bg.png",
                frame.shrink(7.0),
            );
            skin::border(
                ui,
                tex,
                assets,
                "stonehearth/ui/game/unit_frame/images/frame.png",
                frame,
                [10.0, 10.0, 10.0, 9.0],
            );
            let portrait_rect =
                Rect::from_min_size(frame.min + Vec2::splat(11.0), egui::vec2(86.0, 79.0));
            skin::picture(
                ui,
                tex,
                assets,
                "stonehearth/ui/game/unit_frame/images/image-bg.png",
                portrait_rect,
            );
            if let Some(t) = portrait {
                skin::icon(ui, &t, portrait_rect, Color32::WHITE);
            }
            if info {
                let r = Rect::from_min_size(portrait_rect.min, Vec2::splat(20.0));
                if ui.put(r, egui::Button::new("i")).on_hover_text(lang::tr("ace_info")).clicked() {
                    state.entity_info = (state.entity_info != Some(target)).then_some(target);
                    actions.clicked_ui = true;
                }
            }
            let x = portrait_rect.right() + 3.0;
            //红心血量气泡与可视血条（居民重伤时显示红色意志/救援条，怪物与正常居民显示红心+数值+血条）
            let health_info: Option<(f32, f32, bool, bool)> = match target {
                SelectedTarget::Citizen(id) => world.citizens.by_id(id)
                    .map(|c| {
                        if c.is_incapacitated() {
                            (c.guts.max(0.0), world.resources.max_guts(), true, false)
                        } else {
                            (c.hp.max(0.0), c.max_hp.max(1.0), false, false)
                        }
                    }),
                SelectedTarget::EnemyCampPiece(id, part) => world.camp_scenery().find(|c| c.id == id)
                    .and_then(|c| c.props.get(part)).map(|p| (p.hp, p.max_hp, false, true)),
                SelectedTarget::Hostile(id) => world.hostiles.by_id(id).filter(|h| h.hp > 0.0)
                    .map(|h| (h.hp.max(0.0), h.max_hp.max(1.0), false, true)),
                _ => None,
            };
            let bubble_w = if health_info.is_some() { 132.0 } else { 0.0 };
            let name_box = Rect::from_min_max(
                egui::pos2(x - 8.0, outer.top()),
                egui::pos2((frame.right() - 11.0 - bubble_w).max(x + 90.0), outer.top() + 39.0),
            );
            skin::border(
                ui,
                tex,
                assets,
                "stonehearth/ui/game/unit_frame/images/name-bg.png",
                name_box,
                [32.0, 4.0, 32.0, 4.0],
            );
            let name_color = item::name_color(ui, tex, assets, name_box, quality, maker);
            let mut name_space = name_box.shrink2(egui::vec2(23.0, 2.0));
            if let Some(p) = player {
                let mut tag = name_space.shrink2(egui::vec2(0.0, 3.0));
                tag.min.x = tag.right() - (measure(&p.display_name, 16.0) + 26.0).min(tag.width() * 0.48);
                name_space.max.x = tag.left() - 6.0;
                let [r, g, b] = p.color_rgb;
                let response = ui.interact(tag, ui.id().with("owner"), Sense::click())
                    .on_hover_text(lang::trf("ui.hud.click_see_player", &[format_args!("{}", p.display_name), format_args!("{}", p.town_name)]));
                ui.painter().rect_filled(tag, 3.0, Color32::from_gray(if response.hovered() { 66 } else { 34 }));
                ui.painter().circle_filled(tag.left_center() + egui::vec2(8.0, 0.0), 4.5, Color32::from_rgb(r, g, b));
                tag.min.x += 14.0;
                skin::fitted_caption(ui, tag, Align2::CENTER_CENTER, &p.display_name, 16.0, 11.0, Color32::WHITE);
                if response.clicked() {
                    state.mp_selected_player = Some(p.player_id);
                    state.mp_reveal_selected = true;
                    state.show_mp_menu = true;
                    actions.opened_menu = true;
                }
            }
            if let Some(c) = local_citizen {
                let size = (22.0 * name_space.width() / measure(&name, 22.0).max(1.0)).clamp(14.0, 22.0);
                let field = crate::ui_character_sheet::name_field(ui, name_space, c, true, actions, size, name_color);
                if field.has_focus() || field.hovered() {
                    ui.painter().hline(name_space.x_range(), name_space.bottom() - 3.0, Stroke::new(1.0_f32, Color32::GOLD));
                }
                field.on_hover_text(format!("{}\n{}", name, lang::tr("ui.hud.edit_citizen_name")));
            } else {
                skin::fitted_caption(ui, name_space, Align2::LEFT_CENTER, &name, 22.0, 13.0, name_color);
                if measure(&name, 22.0) > name_space.width() {
                    ui.interact(name_space, ui.id().with("entity_name"), Sense::hover()).on_hover_text(&name);
                }
            }
            if let Some((cur_v, max_v, is_downed, is_hostile)) = health_info {
                let hp_bubble = Rect::from_min_max(
                    egui::pos2(name_box.right() + 4.0, outer.top() + 3.0),
                    egui::pos2(frame.right() - 11.0, outer.top() + 36.0),
                );
                skin::border(
                    ui,
                    tex,
                    assets,
                    "stonehearth/ui/game/unit_frame/images/health-appeal-bg.png",
                    hp_bubble,
                    [10.0, 6.0, 10.0, 6.0],
                );
                let heart_r = Rect::from_min_size(
                    hp_bubble.min + egui::vec2(7.0, 5.0),
                    egui::vec2(22.0, 22.0),
                );
                if let Some(ht) = tex.get_or_load_icon(
                    ctx,
                    assets,
                    "stonehearth/ui/game/unit_frame/images/health-heart.png",
                ) {
                    let tint = if is_downed {
                        Color32::from_rgb(255, 165, 68)
                    } else {
                        Color32::WHITE
                    };
                    skin::icon(ui, &ht, heart_r, tint);
                }
                let val_txt = if is_downed {
                    lang::trf("ui.hud.will_2", &[format_args!("{:.0}", cur_v.floor()), format_args!("{:.0}", max_v)])
                } else {
                    format!("{:.0} / {:.0}", cur_v, max_v)
                };
                skin::caption(
                    ui,
                    Rect::from_min_max(
                        egui::pos2(heart_r.right() + 4.0, hp_bubble.top()),
                        egui::pos2(hp_bubble.right() - 6.0, hp_bubble.bottom()),
                    ),
                    Align2::LEFT_CENTER,
                    &val_txt,
                    15.5,
                    if is_downed {
                        Color32::from_rgb(255, 206, 112)
                    } else if is_hostile {
                        Color32::from_rgb(255, 186, 180)
                    } else {
                        Color32::WHITE
                    },
                );
                if let Some(tip) = &care_tip {
                    ui.interact(hp_bubble, ui.id().with("care_tip"), Sense::hover()).on_hover_text(&tip.details);
                }
                //肖像下方的进度条与上方数值使用同一份生命或意志数据。
                let bar_r = Rect::from_min_max(
                    egui::pos2(portrait_rect.left() + 2.0, portrait_rect.bottom() - 12.0),
                    egui::pos2(portrait_rect.right() - 2.0, portrait_rect.bottom() - 2.0),
                );
                let ratio = (cur_v / max_v.max(1.0)).clamp(0.0, 1.0);
                let style = if is_downed {
                    crate::ui_game_skin::VanillaBarStyle::Warn
                } else if is_hostile || ratio <= 0.25 {
                    crate::ui_game_skin::VanillaBarStyle::Danger
                } else if ratio > 0.55 {
                    crate::ui_game_skin::VanillaBarStyle::Health
                } else {
                    crate::ui_game_skin::VanillaBarStyle::Warn
                };
                crate::ui_game_skin::paint_vanilla_progress_bar(
                    ui.painter(),
                    ctx,
                    tex,
                    assets,
                    bar_r,
                    ratio,
                    style,
                    None,
                );
            }
            let button_w = 48.0;
            let span = buttons as f32 * (button_w + 3.0);
            let details_rect = Rect::from_min_max(
                egui::pos2(x, name_box.bottom()),
                egui::pos2(frame.right() - 8.0, outer.top() + 67.0),
            );
            skin::caption(
                ui,
                details_rect,
                Align2::LEFT_CENTER,
                &details,
                17.0,
                Color32::WHITE,
            );
            if measure(&details, 17.0) > details_rect.width() {
                ui.interact(details_rect, ui.id().with("entity_details"), Sense::hover()).on_hover_text(&details);
            }
            let status_rect = Rect::from_min_max(
                egui::pos2(x, details_rect.bottom()),
                egui::pos2((frame.right() - span - 12.0).max(x), frame.bottom() - 9.0),
            );
            if remote {
                skin::fitted_caption(ui, status_rect, Align2::LEFT_CENTER, &activity, 15.0, 11.0, Color32::LIGHT_GREEN);
                ui.interact(status_rect, ui.id().with("ally_activity"), Sense::hover()).on_hover_text(&activity);
                return;
            }
            if let Some((order, recipe)) = production {
                item::progress(ui, tex, assets, world, status_rect, order, recipe);
            } else if let Some(service) = &service {
                service.draw(ui, tex, assets, world, status_rect, signature.as_deref(), actions);
            } else if let Some(c) = active_citizen {
                activity::draw(ui, tex, assets, world, c, status_rect, &activity, state, actions);
            } else if let Some(bill) = &bill {
                bill.draw(ui, status_rect, &activity, state, tool, actions);
            } else {
                let (text, size, color) = if let Some(credit) = &signature {
                    (credit, 13.0, Color32::from_rgb(168, 147, 93))
                } else {
                    (&activity, 15.0, Color32::from_rgb(149, 204, 92))
                };
                skin::fitted_caption(ui, status_rect, Align2::LEFT_CENTER, text, size, 11.0, color);
                ui.interact(status_rect, ui.id().with("entity_activity"), Sense::hover()).on_hover_ui(|ui| {
                    ui.label(&activity);
                    if let Some(credit) = &signature { ui.label(credit); }
                });
            }
            let origin = egui::pos2(outer.right() - span - 8.0, outer.bottom() - button_w);
            let mut i = 0usize;
            const MOVE: &str = "stonehearth/data/commands/move_item/move_item.png";
            const PACK: &str = "stonehearth/data/commands/undeploy_item/undeploy_item.png";
            const HARVEST: &str = "stonehearth/ui/game/start_menu/images/harvest.png";
            const REMOVE: &str = "stonehearth/data/commands/destroy_item/destroy_item.png";
            const LOOT: &str = "stonehearth/data/commands/loot_item/loot_item.png";
            //待办按钮保留动作图案，只在右上角标注可取消。
            let cancel_icon = match target {
                SelectedTarget::DroppedItem(_) if cancel_haul => Some(LOOT),
                SelectedTarget::HarvestNode(id) => world.harvest_node(id).filter(|n| n.harvest_owner == Some(owner))
                    .map(|n| if n.transplant_target().is_some() { MOVE } else if n.uproot { PACK }
                        else if n.clear_permanently { REMOVE } else { HARVEST }),
                SelectedTarget::Furniture(id) => world.furniture.iter().find(|f| f.id == id).and_then(|f| {
                    use sh_sim::installation::Delivery;
                    if f.should_restock { Some(PACK) }
                    else if f.built { None }
                    else if matches!(f.delivery, Delivery::Relocating(_) | Delivery::AwaitingPlant(_)) { Some(MOVE) }
                    else { Some("stonehearth/data/commands/place_item/place_item.png") }
                }),
                _ => None,
            };
            let mut command = |ui: &mut Ui, tex: &mut UiTextures, path: &str, tip: &str| {
                let r = Rect::from_min_size(
                    origin + egui::vec2(i as f32 * (button_w + 3.0), 0.0),
                    Vec2::splat(button_w),
                );
                i += 1;
                skin::picture(
                    ui,
                    tex,
                    assets,
                    "stonehearth/ui/game/unit_frame/images/command-button-bg.png",
                    r,
                );
                if let Some(t) = tex.get_or_load_icon(ctx, assets, path) {
                    skin::icon(ui, &t, r.shrink(5.0), Color32::WHITE);
                }
                let cancel = cancel_icon == Some(path);
                if cancel {
                    let center = r.right_top() + egui::vec2(-7.0, 7.0);
                    ui.painter().circle_filled(center, 7.0, Color32::from_rgb(176, 38, 27));
                    for dy in [-3.0, 3.0] {
                        let d = egui::vec2(3.0, dy);
                        ui.painter().line_segment([center - d, center + d], (1.8, Color32::WHITE));
                    }
                }
                use crate::settings::hotkeys::{Command, MAP};
                let key = match path {
                    MOVE if !cancel && matches!(target, SelectedTarget::Furniture(_) | SelectedTarget::HarvestNode(_) | SelectedTarget::CampProp(_)) =>
                        settings.command_label(MAP, Command::MoveSelected),
                    PACK if !cancel => settings.command_label(MAP, Command::PackSelected),
                    _ => "",
                };
                ui.interact(r, ui.id().with(tip), Sense::click())
                    .on_hover_text(if key.is_empty() { tip.to_owned() } else { format!("{tip}  [{key}]") })
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            };
            for (panel, actor, widget) in extra {
                if ui.push_id(&widget.id, |ui| command(ui, tex, &widget.icon, lang::label(&widget.title))).inner {
                    panels::click(assets, world, panel, widget, actor, actions);
                }
            }
            if let Some(id) = alteration {
                let opts = &world.resources.encounters.alterations.options;
                if let Some(n) = pending {
                    let tip = lang::trf("ui.hud.cancel", &[format_args!("{}", sh_assets::i18n::resolve_text(&opts[n as usize].label))]);
                    if command(ui, tex, "stonehearth/data/commands/cancel_marker/cancel_marker.png", &tip) {
                        actions.player_commands.push(sh_sim::PlayerCommand::Alter { id, order: None });
                        actions.clicked_ui = true;
                    }
                }
                for &n in choices {
                    let opt = &opts[n as usize];
                    let mut tip = sh_assets::i18n::resolve_text(&opt.label);
                    let mut icon = opt.icon.as_str();
                    let mut needs_item = !opt.inputs.is_empty();
                    if let Some(device) = &opt.device {
                        let f = world.furniture.iter().find(|b| b.id == id).unwrap();
                        match device {
                            Device::Weather { models, use_icon, .. } if f.charge as usize == models.len() => {
                                tip = lang::tr("ui.hud.please_change_weather").into();
                                icon = use_icon;
                                needs_item = false;
                            }
                            Device::Barrier { .. } if f.charge != 0 => tip = lang::tr("ui.hud.open_barrier").into(),
                            Device::Recycler => {
                                let clicked = command(ui, tex, icon, &tip);
                                devices::recycler(ctx, world, owner, id, clicked, actions);
                                continue;
                            }
                            _ => {}
                        }
                    }
                    if needs_item {
                        let items = opt.inputs.iter().map(|&k| world.resources.get(k).display_name.as_str()).collect::<Vec<_>>();
                        tip.push_str(&lang::trf("ui.hud.we_need_one_them", &[format_args!("{}", items.join(lang::tr("ui.common.list_separator")))]));
                    }
                    if command(ui, tex, icon, &tip) {
                        actions.player_commands.push(sh_sim::PlayerCommand::Alter { id, order: Some(n) });
                        actions.clicked_ui = true;
                    }
                }
            }
            match target {
                SelectedTarget::Visitor(id) => {
                    if let Some(reveal) = world.find_action(owner, id)
                        && command(ui, tex, "stonehearth/ui/game/start_menu/images/harvest.png", if reveal { lang::tr("ui.hud.unmask_disguise") } else { lang::tr("ui.hud.collection") }) {
                        actions.player_commands.push(sh_sim::PlayerCommand::SearchFind { id, reveal });
                        actions.clicked_ui = true;
                    }
                    if let Some(b) = world.visitor_info(id).and_then(|v| v.notice)
                        && command(ui, tex, "stonehearth/data/commands/trigger_trader_encounter/trigger_trader_encounter.png",
                            if b.kind == sh_sim::BulletinKind::Shop { lang::tr("ui.hud.dealing_businessmen") } else { lang::tr("ui.hud.open_client_s_commission") }) {
                        state.open_bulletin(b, world, owner, actions);
                        actions.clicked_ui = true;
                    }
                }
                SelectedTarget::DroppedItem(id) => {
                    if cancel_haul && command(ui, tex, LOOT, lang::tr("ui.hud.cancel_item_haul")) {
                        actions.player_commands.push(sh_sim::PlayerCommand::CancelItemHaul { id });
                        actions.clicked_ui = true;
                    } else if pick_up && command(ui, tex, LOOT, lang::tr("ui.menu.loot_items")) {
                        actions.player_commands.push(sh_sim::PlayerCommand::LootItem { id });
                        actions.clicked_ui = true;
                    }
                    let Some(d) = world.dropped_items.by_id(id).filter(|d| d.build_voxels == 0 && d.reserved_by.is_none()) else { return; };
                    if world.drop_owner(d) == Some(owner) {
                        let source = StockSelection::Exact(ItemSource::Ground(id));
                        let def = world.resources.get(d.kind);
                        if let Some((have, need)) = world.loose_seed_stock(owner, d.kind) {
                            let tip = lang::trf("ui.farm.loose_seed_cost", &[format_args!("{}", def.display_name), format_args!("{have}"), format_args!("{need}")]);
                            if command(ui, tex, "stonehearth/data/commands/use_seeds/use_seeds.png", &tip) {
                                if have >= need {
                                    actions.player_commands.push(sh_sim::PlayerCommand::UseCropSeed { item_key: def.key.clone(), source });
                                    actions.clear_selection = true;
                                } else { state.placement_notice = Some((ui.input(|i| i.time) + 5.0, tip)); }
                                actions.clicked_ui = true;
                            }
                        }
                        if world.can_use_seed(owner, d.kind) {
                            let tip = sh_assets::i18n::t("stonehearth.data.commands.use_seeds.description");
                            if command(ui, tex, "stonehearth/data/commands/use_seeds/use_seeds.png", &tip) {
                                actions.player_commands.push(sh_sim::PlayerCommand::UseCropSeed { item_key: def.key.clone(), source });
                                actions.clicked_ui = true;
                                actions.clear_selection = true;
                            }
                        } else if world.resources.encounters.scrolls.contains_key(&d.kind) {
                            if command(ui, tex, "stonehearth/data/commands/use_consumable/use_consumable.png", lang::tr("ui.hud.study_scrolls")) {
                                actions.player_commands.push(sh_sim::PlayerCommand::UseRecipeScroll { item_key: def.key.clone(), source });
                                actions.clicked_ui = true;
                            }
                        } else if let Some(t) = world.resources.tonics().find(d.kind) {
                            let mut tip = lang::trf("ui.hud.use_bottle", &[format_args!("{}", def.display_name),
                                format_args!("{}", tonics::description(world.resources.tonics(), t))]);
                            if def.meta.furniture.is_some() { tip.push_str(lang::tr("ui.hud.hold_shift_click_place_patch")); }
                            if command(ui, tex, "stonehearth/data/commands/use_consumable/use_consumable.png", &tip) {
                                if def.meta.furniture.is_some() && ui.input(|i| i.modifiers.shift) {
                                    actions.place_stored_item = Some((d.kind, source));
                                } else {
                                    actions.player_commands.push(sh_sim::PlayerCommand::UseTownTonic {
                                        item_key: def.key.clone(), source: sh_sim::TonicSource::Stock(source),
                                    });
                                }
                                actions.clicked_ui = true;
                            }
                        } else if def.meta.furniture.is_some()
                            && command(ui, tex, "stonehearth/ui/game/start_menu/images/place_item.png", lang::tr("ui.hud.place")) {
                            actions.place_stored_item = Some((d.kind, source));
                            actions.clicked_ui = true;
                        }
                    }
                }
                SelectedTarget::Hostile(id) => {
                    if let Some(enemy) = world.hostiles.by_id(id).filter(|h| world.can_target_enemy(h)) {
                        use crate::settings::hotkeys::{Command, MAP};
                        let mut ready = [false; sh_sim::PARTY_COUNT];
                        for c in world.citizens.iter().filter(|c| c.owner == owner && !c.is_incapacitated()) {
                            if let Some(p) = c.party { ready[p as usize] = true; }
                        }
                        for (n, party) in world.town(owner).parties.iter().enumerate() {
                            let party_idx = n as u8;
                            let r = Rect::from_min_size(origin + egui::vec2(n as f32 * (button_w + 3.0), 0.0), Vec2::splat(button_w));
                            let [red, green, blue] = sh_sim::PARTY_COLORS[n];
                            let color = Color32::from_rgb(red, green, blue);
                            ui.painter().rect_filled(r, 3.0, color.gamma_multiply(if ready[n] { 0.9 } else { 0.32 }));
                            if let Some(icon) = tex.get_or_load_icon(ctx, assets, "stonehearth/ui/game/unit_frame/images/attack_entity_or_place.png") {
                                skin::icon(ui, &icon, r.shrink(6.0), if ready[n] { Color32::WHITE } else { Color32::GRAY });
                            }
                            skin::caption(ui, r.shrink(3.0), Align2::RIGHT_BOTTOM, &(n + 1).to_string(), 14.0, Color32::WHITE);
                            let mut tip = if ready[n] {
                                lang::trf("ui.hud.attack_with_party", &[format_args!("{}", party.name)])
                            } else { format!("{} · {}", party.name, lang::tr("ui.hud.form_attack_party")) };
                            let key = settings.command_label(MAP, Command::AttackSelected(party_idx));
                            if !key.is_empty() { tip.push_str(&format!("  [{key}]")); }
                            if !ui.interact(r, ui.id().with(("attack_party", n)), Sense::click())
                                .on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() { continue; }
                            state.selected_party_idx = party_idx;
                            if ready[n] {
                                actions.player_commands.push(sh_sim::PlayerCommand::SetPartyOrder {
                                    party_idx, citizen_id: None, order_kind: 2, target_pos: enemy.pos, target_id: Some(id),
                                });
                            } else {
                                state.show_party_editor = true;
                                actions.opened_menu = true;
                            }
                        }
                    }
                }
                SelectedTarget::WildCritter(id) => {
                    if let Some(w) = world.wild_critters.iter().find(|w| w.id == id)
                        && let Some(person) = world.pet_owner(w) && let Some(name) = w.pet_name()
                    {
                        let profile = command(ui, tex, "stonehearth/ui/game/character_sheets/pet_character_sheet/images/edit.png",
                            if person.owner == owner { lang::tr("ui.hud.check_pet_files_change_names") } else { lang::tr("ui.hud.check_pet_files") });
                        let release = person.owner == owner && command(ui, tex, "stonehearth/data/commands/release_pet/release_pet.png",
                            if w.pet.as_ref().is_some_and(sh_sim::PetState::is_companion) {
                                lang::tr("ui.hud.owner_loses_his_friends_animals")
                            } else { lang::tr("ui.hud.let_pet_go_disconnect_master") });
                        if profile || release {
                            state.pet_window = Some(crate::ui_character_sheet::pet::PetWindow::new(id, name, release));
                            actions.opened_menu = true;
                        }
                    }
                }
                SelectedTarget::Livestock(id) => {
                    if let Some(a) = world.livestock.iter().find(|c| c.id == id)
                        && (a.can_slaughter(&world.resources) || a.slaughter_marked)
                        && world.pasture_zones.iter().any(|p| p.id == a.pasture_id && p.owner == owner)
                        && command(
                            ui,
                            tex,
                            if a.slaughter_marked { "stonehearth/data/commands/cancel_marker/cancel_marker.png" }
                            else { "stonehearth/data/commands/slaughter/slaughter.png" },
                            if a.slaughter_marked { lang::tr("ui.hud.cancel_slaughter") } else { lang::tr("ui.hud.assign_shepherds_slaughter_selected_adult") },
                        )
                    {
                        actions.player_commands.push(sh_sim::PlayerCommand::SetZoneConfig {
                            zone_kind: 2,
                            zone_id: a.pasture_id,
                            mask: u128::from(a.id),
                            sub_opt: 99,
                            crop_key: None,
                            delete: false,
                        });
                        actions.clear_selection = true;
                        actions.clicked_ui = true;
                    }
                }
                SelectedTarget::StandaloneLadder(id) => {
                    if let Some(lad) = world.standalone_ladders.iter().find(|l| l.id == id && !l.teardown)
                        && command(
                            ui,
                            tex,
                            "stonehearth/data/commands/destroy_item/destroy_item.png",
                            lang::tr("ui.hud.give_orders_remove_stand_alone"),
                        )
                    {
                        actions.player_commands.push(sh_sim::PlayerCommand::FurnitureControl {
                            furniture_id: lad.id,
                            op: 9,
                            cell: [0, 0, 0],
                            yaw: 0.0,
                            target_id: 0,
                        });
                        actions.clicked_ui = true;
                    }
                }
                SelectedTarget::Citizen(id) => {
                    let c = world.citizens.by_id(id)
                        .expect_text("ui.hud.selected_hearthlings_should_exist");
                    if c.golem.is_some() {
                        if c.owner != owner { return; }
                        let clicked = command(ui, tex, "stonehearth/data/commands/undeploy_golem/undeploy_golem.png",
                            lang::tr("ui.hud.put_away_statue_keep_statue"));
                        if clicked {
                            actions.player_commands.push(sh_sim::PlayerCommand::UndeployGolem { citizen_id: id });
                            actions.clear_selection = true;
                            actions.small_click = true;
                        }
                        return;
                    }
                    if command(
                        ui,
                        tex,
                        "stonehearth/ui/game/unit_frame/images/thought_bubbles.png",
                        &sh_assets::i18n::t("ui.sheet.title"),
                    ) {
                        state.character_sheet_citizen_id = Some(id);
                        actions.opened_menu = true;
                    }
                    if world.can_control_citizen(owner, c) {
                        use crate::settings::hotkeys::{CAMERA, Command, Hold};
                        let key = |h| settings.shown_key(CAMERA, Command::Held(h));
                        let moving = matches!(c.task, sh_sim::CitizenTask::Manual { .. });
                        let tip = if moving { lang::t("ui.hud.release_citizen") } else {
                            let keys = [Hold::Forward, Hold::Left, Hold::Back, Hold::Right].map(key).join(" / ");
                            let climb = [Hold::LookUp, Hold::LookDown].map(key).join(" / ");
                            lang::trf("ui.hud.control_citizen", &[format_args!("{keys}"), format_args!("{climb}")])
                        };
                        if command(ui, tex, if moving { "stonehearth/ui/game/start_menu/images/cancel.png" } else { MOVE }, &tip) {
                            actions.control_citizen = Some(id);
                            actions.small_click = true;
                        }
                    }
                    if world.ace_enabled() && settings.show_job_toggle_button && c.owner == owner && !world.is_child(c)
                        && c.golem.is_none() && !c.is_incapacitated() {
                        let flags = c.work_orders;
                        let (icon, tip) = if flags.job {
                            ("stonehearth/ui/game/show_workshop/images/pause_button.png", "ace_job_pause")
                        } else { ("stonehearth/ui/game/images/job.png", "ace_job_resume") };
                        if command(ui, tex, icon, lang::tr(tip)) {
                            actions.player_commands.push(sh_sim::PlayerCommand::SetCitizenWorkOrders {
                                citizen_id: id, haul: flags.haul, mine: flags.mine, build: flags.build, job: !flags.job,
                            });
                            actions.clicked_ui = true;
                        }
                    }
                    if c.owner == owner && !world.is_child(c) && !c.is_incapacitated() && command(ui, tex, "stonehearth/ui/game/images/job.png", lang::tr("ui.hud.change_profession")) {
                        state.open_promotion(c, actions);
                    }
                    if trap_command {
                        use crate::ui_mods::map::fishing;
                        let (used, limit) = world.fish_trap_slots(owner);
                        let tip = lang::trf("ui.hud.trap_command", &[format_args!("{used}"), format_args!("{limit}")]);
                        if command(ui, tex, "stonehearth_ace/data/commands/place_fish_trap/place_fish_trap.png", &tip) {
                            actions.mod_picker = crate::ui_mods::map::Picker::new(fishing::ACTION.into(), "point", id.into());
                            actions.small_click = true;
                            actions.clicked_ui = true;
                        }
                    }
                    if let Some((accessory, current, next)) = arrow_command {
                        let tip = arrows::tip(current.mode, next, &assets.vanilla.constants.archery.arrows);
                        if command(ui, tex, &current.icon, &tip) {
                            actions.player_commands.push(sh_sim::PlayerCommand::CycleArrows {
                                citizen_id: id, accessory, from: current.mode,
                            });
                            actions.small_click = true;
                            actions.clicked_ui = true;
                        }
                    }
                    if c.job.is_crafter(&world.resources)
                        && command(
                            ui,
                            tex,
                            "stonehearth/data/commands/show_workshop/show_workshop.png",
                            lang::tr("ui.hud.open_workshop"),
                        )
                    {
                        state.open_workshop(c.job, None);
                        actions.opened_menu = true;
                    }
                    if command(
                        ui,
                        tex,
                        "stonehearth/ui/game/start_menu/images/citizens.png",
                        lang::tr("ui.hud.hearthlings"),
                    ) {
                        state.show_citizens_panel = true;
                        actions.play_jobs_open = true;
                    }
                    if let Some(tip) = care::rescue_command(c, owner)
                        && command(ui, tex, "stonehearth/data/commands/rescue/rescue.png", tip)
                    {
                        state.rescue_patient = Some(id);
                        if c.rescue_reserved_by.is_none() {
                            actions.player_commands.push(sh_sim::PlayerCommand::SetRescue {
                                citizen_id: id, requested: true, rescuer_id: None,
                            });
                        }
                        actions.small_click = true;
                        actions.clicked_ui = true;
                    }
                }
                SelectedTarget::HarvestNode(id) => {
                    let node = world.harvest_node(id).expect_text("ui.hud.selected_acquisition_target_should_exist");
                    if let Some(icon) = cancel_icon {
                        let tip = if node.clear_permanently && world.buildings.iter().any(|site|
                            site.phase == sh_sim::ConstructionPhase::Clearing && site.clear_nodes.contains(&id)) {
                            lang::tr("ui.hud.reassign_work_resume_work")
                        } else if node.transplant_target().is_some() { lang::tr("ui.hud.unplant_target_blueprints") }
                        else if node.uproot { lang::tr("ui.hud.unlock_whole_plant") }
                        else if node.clear_permanently { lang::tr("ui.hud.cancel_clear") } else { lang::tr("ui.hud.cancel_collection") };
                        if command(ui, tex, icon, tip) {
                            actions.cancel_harvest_node = Some(id);
                        }
                    } else if node.harvest_owner.is_none() {
                        if node.can_harvest(&world.resources)
                            && command(ui, tex, HARVEST, lang::tr("ui.hud.gathering")) {
                            actions.request_harvest_node = Some(id);
                        }
                        if let Some(item) = world.movable_plant(owner, id)
                            && command(ui, tex, MOVE,
                                lang::tr("ui.hud.moves_given_open_space_emptied")) {
                            state.begin_move(tool, ToolMode::MovePlant(id), &world.resources.get(item).uri, node.yaw);
                            actions.clear_selection = true;
                            actions.clicked_ui = true;
                        }
                        if node.transplant_item(&world.resources, world.biome, owner).is_some()
                            && command(ui, tex, PACK,
                                lang::tr("ui.hud.collect_whole_plant_workshop_acquisition")) {
                            actions.uproot_plant = Some(id);
                        }
                    }
                    if node.can_clear(owner) && !node.clear_permanently && !node.uproot
                        && command(ui, tex, REMOVE,
                            lang::tr("ui.hud.clean_up_when_worker_arrives")) {
                        actions.player_commands.push(sh_sim::PlayerCommand::ClearHarvestNode { node_id: id });
                        actions.small_click = true;
                        actions.clicked_ui = true;
                    }
                }
                SelectedTarget::Building(id) => {
                    let Some(b) = world.building(id).filter(|b| b.owner == owner) else { return; };
                    let is_designing = b.phase == sh_sim::ConstructionPhase::Designing;
                    if !b.unreachable_cells.is_empty() && !state.revising_site(id)
                        && command(ui, tex, "stonehearth/ui/game/modes/build_mode/building_designer_3/fixture_list/images/search_icon.png",
                            &state.custom_build.issue_tip(world, b)) {
                        state.custom_build.focus_issue(b, actions);
                    }
                    if b.phase == sh_sim::ConstructionPhase::Demolishing { return; }
                    let is_done = b.phase == sh_sim::ConstructionPhase::Completed;
                    if is_done && !state.revising_site(id) {
                        let active = world.town(owner).orders.barracks == Some(id);
                        let tip = lang::tr(if active { "ui.hud.remove_barracks" } else { "ui.hud.set_barracks" });
                        if command(ui, tex, "stonehearth/ui/game/unit_frame/images/defend_location.png", tip) {
                            actions.player_commands.push(sh_sim::PlayerCommand::SetBarracks { building_id: id, enabled: !active });
                            actions.clicked_ui = true;
                        }
                    }
                    if b.editable() && (state.site_edit.is_none() || state.revising_site(id)) {
                        let resume = state.revising_site(id);
                        if command(ui, tex, "stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/pointer.png",
                            if resume { lang::tr("ui.hud.back_change") } else if is_done { lang::tr("ui.build_designer.remodel_tip") }
                            else { lang::tr("ui.hud.edit_blueprints_adjust_rooms_roofs") }) {
                            actions.site_edit = Some(crate::ui_build::SiteEditAction::Open(id));
                        }
                        if resume { return; }
                    }
                    if is_designing
                        && command(
                            ui,
                            tex,
                            "stonehearth/ui/game/start_menu/images/build.png",
                            lang::tr("ui.hud.checks_blueprints_starts_construction_autodowns"),
                        )
                    {
                        actions.start_blueprint = Some(id);
                    }
                    if !is_designing
                        && !is_done
                        && command(
                            ui,
                            tex,
                            "stonehearth/ui/game/start_menu/images/build.png",
                            if b.phase == sh_sim::ConstructionPhase::Paused { lang::tr("ui.hud.restoration_construction_work_building") } else { lang::tr("ui.hud.suspension_construction_work") },
                        )
                    {
                        actions.toggle_construction(id);
                    }
                    if state.dev_god_mode
                        && !is_done
                        && command(
                            ui,
                            tex,
                            "stonehearth/ui/game/bulletin/bulletin_notification/images/lvlup_icon.png",
                            lang::tr("ui.hud.god_s_model_immediate_completion"),
                        )
                    {
                        actions.dev_actions.push(sh_sim::DevAction::FinishSingleBuilding(id));
                        actions.clicked_ui = true;
                    }
                    if command(
                        ui,
                        tex,
                        "stonehearth/data/commands/destroy_item/destroy_item.png",
                        if is_designing { lang::tr("ui.hud.cancel_blueprints") } else { lang::tr("ui.hud.dismantling_buildings") },
                    ) {
                        state.build_confirmation = Some(crate::ui_build_designer::BuildConfirmation::Remove(id));
                    }
                }
                SelectedTarget::CampProp(id) => {
                    if let Some(prop) = world.props.iter().find(|p| p.id == id && p.owner == owner) {
                        for (left, icon, tip) in [
                            (true, "stonehearth/ui/shell/mods/images/left_arrow.png", lang::tr("ui.hud.rotate_left_situ")),
                            (false, "stonehearth/ui/shell/mods/images/right_arrow.png", lang::tr("ui.hud.rotate_right_situ")),
                        ] {
                            if command(ui, tex, icon, tip) {
                                actions.player_commands.push(sh_sim::PlayerCommand::RotateCampProp { id, left });
                                actions.clicked_ui = true;
                            }
                        }
                        let tip = if prop.kind == sh_sim::PropKind::CampStandard && prop.pos == world.player_camp(owner) {
                            lang::tr("ui.hud.relocation_battalion_flags_town_centres")
                        } else { lang::tr("ui.hud.relocation_camp_facility_location_selection") };
                        if command(ui, tex, MOVE, tip) {
                            state.activate_tool(tool, ToolMode::MoveCampProp(id));
                            state.placement_rot_steps = i32::from(prop.turns());
                            actions.clear_selection = true;
                            actions.clicked_ui = true;
                        }
                    }
                }
                SelectedTarget::Furniture(id) => {
                    if let Some(f) = world.furniture.iter().find(|b| b.id == id) {
                        if f.owner != owner && f.treasure.is_none() { return; }
                        if let Some(recipe) = replacement_recipe
                            && command(ui, tex, "stonehearth/data/commands/show_workshop/show_workshop.png",
                                &lang::trf("ui.hud.open_s_recipe_ll_here", &[format_args!("{}", recipe.job.localized_label()), format_args!("{}", recipe.name)]))
                        {
                            state.activate_tool(tool, ToolMode::Select);
                            state.open_workshop(recipe.job, Some(recipe.id.clone()));
                            actions.opened_menu = true;
                            actions.clicked_ui = true;
                            actions.clear_selection = true;
                        }
                        if let Some(t) = world.placed_tonic(owner, f) {
                            let def = world.resources.get(t.item);
                            let tip = lang::trf("ui.hud.use_bottle", &[format_args!("{}", def.display_name),
                                format_args!("{}", tonics::description(world.resources.tonics(), t))]);
                            if command(ui, tex, "stonehearth/data/commands/use_consumable/use_consumable.png", &tip) {
                                actions.player_commands.push(sh_sim::PlayerCommand::UseTownTonic {
                                    item_key: def.key.clone(), source: sh_sim::TonicSource::Placed(id),
                                });
                                actions.clicked_ui = true;
                            }
                        }
                        if f.treasure.is_some() {
                            if world.can_open_loot(owner, f)
                                && command(ui, tex, "stonehearth/data/commands/open_loot/open_loot.png", lang::tr("ui.hud.open_collect_treasure")) {
                                actions.player_commands.push(sh_sim::PlayerCommand::OpenLoot { id });
                                actions.clicked_ui = true;
                                actions.clear_selection = true;
                            }
                            return;
                        }

                        if let Some(icon) = world.travel_stall_icon(owner, f)
                            && command(ui, tex, icon, lang::tr("ui.hud.let_s_go_again_set")) {
                            if let Some(b) = world.reembark_notice(owner) {
                                state.open_bulletin(b, world, owner, actions);
                            } else {
                                actions.player_commands.push(sh_sim::PlayerCommand::OpenExpedition { furniture_id: id });
                            }
                            actions.clicked_ui = true;
                        }
                        if let Some(guide) = book && command(ui, tex, &guide.icon, &sh_assets::i18n::resolve_text(&guide.title)) {
                            guide::open(ctx, id);
                            actions.clicked_ui = true;
                        }
                        if f.owner == owner && let Some(nursery) = world.nursery(f) {
                            if world.egg_model(f).is_some() { return; }
                            let cancel = world.nest_locked(id);
                            let (icon, tip) = if cancel { (&nursery.cancel_icon, lang::tr("ui.hud.cancel_waiting_egg")) }
                                else { (&nursery.start_icon, lang::tr("ui.hud.get_clan_worker_give_us")) };
                            if command(ui, tex, icon, tip) {
                                actions.player_commands.push(sh_sim::PlayerCommand::Incubate { furniture_id: id, cancel });
                                actions.clicked_ui = true;
                            }
                            if cancel { return; }
                        }
                        if f.owner == owner && f.built && matches!(f.uri.as_str(),
                            sh_sim::campaigns_titan::GONG | sh_sim::campaigns_titan::SLAYER)
                        {
                            if world.titan_summoner(owner).is_some() {
                                if command(ui, tex, "stonehearth/data/commands/summon_titan/summon_titan.png",
                                    lang::tr("ui.hud.call_titan_we_t_move"))
                                {
                                    actions.player_commands.push(sh_sim::PlayerCommand::SummonTitan { furniture_id: id });
                                    actions.clicked_ui = true;
                                }
                            } else if f.uri == sh_sim::campaigns_titan::SLAYER
                                && world.campaigns.titan.owner == Some(owner) {
                                let ready = world.town(owner).story.titan.ready();
                                let tip = if ready { lang::tr("ui.hud.fire_crossbow") } else { lang::tr("ui.hud.crossbows_energy_capable_they_t") };
                                ui.add_enabled_ui(ready, |ui| {
                                    if command(ui, tex, "stonehearth/data/commands/fire_titan_slayer/fire_titan_slayer.png", tip)
                                        && ready
                                    {
                                        actions.player_commands.push(sh_sim::PlayerCommand::FireTitanSlayer);
                                        actions.clicked_ui = true;
                                    }
                                }).response.on_disabled_hover_text(tip);
                            }
                            if world.summoner_locked(id) || world.ceremony_monument(id) { return; }
                        }
                        if f.built && f.owner == owner
                            && let Some(t) = world.traders.iter().find(|t| t.stall == Some(id) && t.owner == owner)
                            && world.stall_ready(id)
                        {
                            let tip = if t.market { lang::trf("ui.hud.approximately_we_ll_have_stall", &[format_args!("{}", t.shop_name), format_args!("{:.1}", t.remaining_hours)]) }
                                else { lang::trf("ui.hud.trade_2", &[format_args!("{}", t.shop_name)]) };
                            if command(ui, tex, "stonehearth/data/commands/trigger_trader_encounter/trigger_trader_encounter.png", &tip) {
                                state.active_shop_trader_id = Some(t.id);
                                actions.clicked_ui = true;
                            }
                        } else if f.built && f.owner == owner && f.is_market_stall() && !world.managed_stall(f) {
                            let open = world.trader_calls_open(owner);
                            let ready = open && f.stall_cooldown_hours <= 0.0 && world.weather != sh_sim::WeatherKind::Titanstorm;
                            let tip = if world.weather == sh_sim::WeatherKind::Titanstorm { lang::tr("ui.hud.timeout_during_storm_titan").to_owned() }
                                else if !open { lang::tr("ui.hud.when_commercial_roads_open_call").to_owned() }
                                else if ready { lang::trf("ui.hud.call_merchants_cool_when_use", &[format_args!("{}", world.resources.shop_rules().call_cooldown_hours)]) }
                                else { lang::trf("ui.hud.we_have_wait_hours", &[format_args!("{:.1}", f.stall_cooldown_hours)]) };
                            ui.add_enabled_ui(ready, |ui| {
                                if command(ui, tex, "stonehearth/data/commands/trigger_trader_encounter/trigger_trader_encounter.png", &tip)
                                    && ready
                                {
                                    actions.player_commands.push(sh_sim::PlayerCommand::SummonTrader { stall_id: id });
                                    actions.clicked_ui = true;
                                }
                            }).response.on_disabled_hover_text(tip);
                        }
                        if world.can_lock_door(owner, f)
                            && command(
                                ui,
                                tex,
                                "stonehearth/data/commands/toggle_lock/toggle_lock.png",
                                if f.locked { lang::tr("ui.hud.unlock_door") } else { lang::tr("ui.hud.lock_door") },
                            )
                        {
                            actions.player_commands.push(sh_sim::PlayerCommand::FurnitureControl {
                                furniture_id: id,
                                op: 2,
                                cell: [0, 0, 0],
                                yaw: 0.0,
                                target_id: 0,
                            });
                            actions.clicked_ui = true;
                        } else if f.is_bed && f.built && !f.should_restock {
                            if command(
                                ui,
                                tex,
                                "stonehearth/data/commands/change_owner/change_owner.png",
                                lang::tr("ui.hud.check_use_beds_assign_hearthlings"),
                            ) {
                                state.bed_picker_open_for = if state.bed_picker_open_for == Some(id) {
                                    None
                                } else {
                                    state.bed_search.clear();
                                    Some(id)
                                };
                                actions.clicked_ui = true;
                            }
                            if world.bed_change_problem(owner, f).is_none() && command(
                                ui,
                                tex,
                                "stonehearth/ui/game/start_menu/images/zone.png",
                                if f.for_travelers { lang::tr("ui.hud.abolition_guest_beds_re_use") } else { lang::tr("ui.hud.set_up_room_tourists_attract") },
                            ) {
                                actions.player_commands.push(sh_sim::PlayerCommand::FurnitureControl {
                                    furniture_id: id,
                                    op: 4,
                                    cell: [0, 0, 0],
                                    yaw: 0.0,
                                    target_id: 0,
                                });
                                actions.clicked_ui = true;
                            }
                        } else if f.built && f.owner == owner && let Some(wjob) = crate::ui_workshop::workbench_job_for_uri(world, &f.uri) {
                            if command(
                                ui,
                                tex,
                                "stonehearth/data/commands/show_workshop/show_workshop.png",
                                &lang::trf("ui.hud.open_workshop_production_panel", &[format_args!("{}", wjob.localized_label())]),
                            ) {
                                state.open_workshop(wjob, None);
                                actions.opened_menu = true;
                                actions.clicked_ui = true;
                            }
                        } else if f.built && f.owner == owner && f.lamp_mode != sh_sim::building::LampMode::None && !f.fire.is_pit()
                            && command(
                                ui,
                                tex,
                                "stonehearth/ui/game/start_menu/images/town.png",
                                match f.lamp_mode {
                                    sh_sim::building::LampMode::WhenDark => lang::tr("ui.hud.automatic_lighting_light_night_dark"),
                                    sh_sim::building::LampMode::AlwaysOn => lang::tr("ui.hud.lantern_mode_always_light_click"),
                                    _ => lang::tr("ui.hud.lantern_mode_manual_closure_click"),
                                },
                            )
                        {
                            actions.player_commands.push(sh_sim::PlayerCommand::FurnitureControl {
                                furniture_id: id,
                                op: 7,
                                cell: [0, 0, 0],
                                yaw: 0.0,
                                target_id: 0,
                            });
                            actions.clicked_ui = true;
                        }
                        if world.can_move_furniture(owner, f)
                            && command(ui, tex, MOVE, lang::tr("ui.hud.move_furniture_workers_will_send"))
                        {
                            state.begin_move(tool, ToolMode::MoveFurniture(id), &f.uri, f.yaw);
                            actions.clear_selection = true;
                            actions.clicked_ui = true;
                        }
                        if world.can_undeploy(owner, f)
                            && command(
                                ui,
                                tex,
                                PACK,
                                if f.should_restock { lang::tr("ui.hud.unlock_keep_furniture_position") }
                                else if f.storage.is_some() { lang::tr("ui.hud.pack_up_lockers_hearthlings_will") }
                                else { lang::tr("ui.hud.let_hearthlings_collect_furniture_move") },
                            )
                        {
                            actions.player_commands.push(sh_sim::PlayerCommand::FurnitureControl {
                                furniture_id: id,
                                op: 6,
                                cell: [0, 0, 0],
                                yaw: 0.0,
                                target_id: 0,
                            });
                            actions.sfx.push(crate::audio::SfxKind::BulletinPopup);
                        }
                        let (icon, tip) = if f.built { (REMOVE, lang::tr("ui.hud.remove_furniture")) }
                            else { (cancel_icon.unwrap(), lang::tr("ui.hud.cancel_installation_relocation")) };
                        if command(ui, tex, icon, tip) {
                            actions.remove_furniture = Some(id);
                        }
                    }
                }
                SelectedTarget::MiningZone(id) => {
                    if let Some(zone) = world.mining_zones.iter().find(|z| z.id == id) {
                        let (icon, hint) = if zone.paused {
                            ("stonehearth/ui/game/citizens/images/resume.png", lang::tr("ui.hud.recovery_extractive_industries"))
                        } else {
                            ("stonehearth/ui/game/show_workshop/images/pause_button.png", lang::tr("ui.hud.suspension_extraction_withdrawal_workers"))
                        };
                        if command(ui, tex, icon, hint) {
                            actions.player_commands.push(sh_sim::PlayerCommand::SetZoneConfig {
                                zone_kind: 4, zone_id: id, mask: 0, sub_opt: u16::from(!zone.paused),
                                crop_key: None, delete: false,
                            });
                            actions.clicked_ui = true;
                        }
                    }
                    if command(
                        ui,
                        tex,
                        "stonehearth/data/commands/destroy_item/destroy_item.png",
                        lang::tr("ui.hud.cancel_remove_mine"),
                    ) {
                        actions.player_commands.push(sh_sim::PlayerCommand::SetZoneConfig {
                            zone_kind: 4,
                            zone_id: id,
                            mask: 0,
                            sub_opt: 0,
                            crop_key: None,
                            delete: true,
                        });
                        actions.clear_selection = true;
                        actions.clicked_ui = true;
                    }
                }
                SelectedTarget::Party(idx) => {
                    let pidx = (idx as usize).min(sh_sim::PARTY_COUNT - 1);
                    if command(
                        ui,
                        tex,
                        "stonehearth/data/commands/edit_party/edit_party.png",
                        lang::tr("ui.hud.editorial_team_members_addition_delete"),
                    ) {
                        state.selected_party_idx = pidx as u8;
                        state.show_party_editor = true;
                        actions.opened_menu = true;
                    }
                    if let Some(flag_pos) = world.town(owner).parties[pidx].order.target_pos()
                        && command(
                            ui,
                            tex,
                            "stonehearth/ui/game/party_editor/images/party_banner.png",
                            lang::tr("ui.hud.positioning_currently_inserted_tactical_flag"),
                        )
                    {
                        actions.focus_pos = Some(flag_pos);
                        actions.small_click = true;
                    }
                }
                _ => {}
            }
        });

    //小队和单兵共用战术栏，选中单兵时命令只对本人有效。
    if let Some(pidx) = target.combat_party(world, owner) {
        let party = &world.town(owner).parties[pidx as usize];
        let bar_pos = egui::pos2(left + 12.0 * scale, (pos.y - 46.0 * scale).max(screen.top() + 6.0));
        let bar_transform = egui::emath::TSTransform::new(bar_pos.to_vec2(), scale);
        let bar = egui::Area::new(egui::Id::new("unit_frame_combat_controls"))
            .order(Order::Background)
            .fixed_pos(egui::Pos2::ZERO)
            .default_size(Vec2::new(274.0, 44.0))
            .constrain_to(bar_transform.inverse() * screen)
            .movable(false)
            .sense(Sense::click());
        ctx.set_transform_layer(bar.layer(), bar_transform);
        bar.show(ctx, |ui| {
                let (bar_r, _) = ui.allocate_exact_size(Vec2::new(274.0, 44.0), Sense::hover());
                let btns: [(&str, &str, u8); 5] = [
                    ("stonehearth/ui/game/unit_frame/images/cancel_order.png", lang::tr("ui.hud.only_cancel_team_s_instructions"), 0),
                    ("stonehearth/ui/game/unit_frame/images/defend_location.png", lang::tr("ui.hud.only_order_person_selected"), 1),
                    ("stonehearth/ui/game/unit_frame/images/attack_entity_or_place.png", lang::tr("ui.hud.right_click_enemy_building_shift"), 2),
                    ("stonehearth/ui/game/unit_frame/images/move_to_icon.png", lang::tr("ui.hud.ignoring_enemy_along_way_returning"), 3),
                    ("stonehearth/ui/game/start_menu/images/town.png", lang::tr("ui.hud.recall_soldiers"), 6),
                ];
                for (bi, (icon_path, tip, kind)) in btns.iter().enumerate() {
                    let r = Rect::from_min_size(
                        bar_r.min + egui::vec2(bi as f32 * 45.0, 2.0),
                        Vec2::splat(40.0),
                    );
                    let is_active = (*kind == 1 && *tool == ToolMode::PartyDefend && state.selected_party_idx == pidx)
                        || (*kind == 2 && *tool == ToolMode::PartyAttack && state.selected_party_idx == pidx)
                        || (*kind == 3 && *tool == ToolMode::PartyMove && state.selected_party_idx == pidx);
                    skin::picture(
                        ui,
                        tex,
                        assets,
                        "stonehearth/ui/game/unit_frame/images/combat-button.png",
                        r,
                    );
                    if let Some(t) = tex.get_or_load_icon(ctx, assets, icon_path) {
                        skin::icon(ui, &t, r.shrink(5.0), Color32::WHITE);
                    }
                    if is_active {
                        ui.painter().rect_stroke(
                            r,
                            4.0,
                            egui::Stroke::new(2.0_f32, Color32::from_rgb(255, 212, 68)),
                            egui::StrokeKind::Inside,
                        );
                    }
                    let resp = ui
                        .interact(r, ui.id().with(("combat_ctl", bi)), Sense::click())
                        .on_hover_text(*tip)
                        .on_hover_cursor(egui::CursorIcon::PointingHand);
                    if resp.clicked() {
                        state.selected_party_idx = pidx;
                        state.ordering_citizen = match target {
                            SelectedTarget::Citizen(id) => Some(id),
                            _ => None,
                        };
                        match *kind {
                            0 | 6 => {
                                actions.player_commands.push(sh_sim::PlayerCommand::SetPartyOrder {
                                    party_idx: pidx,
                                    citizen_id: state.ordering_citizen,
                                    target_id: None,
                                    order_kind: *kind,
                                    target_pos: [0.0; 3],
                                });
                                *tool = ToolMode::Select;
                                actions.small_click = true;
                            }
                            1 => {
                                state.activate_tool(tool, ToolMode::PartyDefend);
                                actions.submenu_select = true;
                            }
                            2 => {
                                state.activate_tool(tool, ToolMode::PartyAttack);
                                actions.submenu_select = true;
                            }
                            _ => {
                                state.activate_tool(tool, ToolMode::PartyMove);
                                actions.submenu_select = true;
                            }
                        }
                    }
                }
                //队盾始终排在战术按钮之后。
                let shield_r = Rect::from_min_size(bar_r.min + egui::vec2(btns.len() as f32 * 45.0 + 4.0, 0.0), Vec2::new(40.0, 44.0));
                let p_icon = format!("stonehearth/ui/game/start_menu/images/party_{}.png", pidx + 1);
                if let Some(t) = tex.get_or_load_icon(ctx, assets, &p_icon) {
                    skin::icon(ui, &t, shield_r, Color32::WHITE);
                }
                let p_tip = lang::trf("ui.hud.click_open_group_management", &[format_args!("{}", party.name)]);
                if ui
                    .interact(shield_r, ui.id().with("combat_party_btn"), Sense::click())
                    .on_hover_text(p_tip)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
                {
                    state.selected_party_idx = pidx;
                    state.show_party_editor = true;
                    actions.opened_menu = true;
                }
            });
    }

    if let Some(id) = state.bed_picker_open_for && target == SelectedTarget::Furniture(id)
        && let Some(bed) = world.furniture.iter().find(|f| f.id == id && f.is_bed && f.owner == owner) {
        beds::window(ctx, tex, assets, world, bed, frame, state, actions);
    }
}
