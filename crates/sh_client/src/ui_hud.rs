mod activity;
mod arrows;
mod animals;
mod beds;
mod devices;
use sh_assets::encounters::devices::Device;
mod engineer;
mod field;
mod guide;
mod meal;
mod planters;
mod activities;
mod extensions;
pub(crate) mod care;
pub(crate) mod item;
pub(crate) mod skin;
mod status_icons;
mod stockpile;
mod town;
pub(crate) mod tonics;

pub use town::draw_original_town_window;
pub(crate) use town::{mood_icon, town_mood};

use crate::ui::{SelectedTarget, ToolMode, UiActions, UiState};
use crate::ui_assets::UiTextures;
use crate::ui_farm::draw_farm_window;
use egui::{Align2, Color32, Context, Order, Rect, Sense, Ui, Vec2};
use sh_assets::AssetDatabase;
use sh_sim::installation::{ItemSource, StockSelection};
use sh_sim::GameWorld;

//造价单和资源选中框给出相同的采集受阻原因。
pub(crate) fn harvest_issue(problem: sh_sim::HarvestBlock) -> &'static str {
    use sh_sim::HarvestBlock::*;
    match problem {
        InventoryFull => "库存已满，请先腾出空间",
        Alert => "城镇警戒中，暂缓采集",
        WorkDisabled => "名册中已暂停全镇采集分工",
        NoWorkers => "暂无可采集工人，请检查名册",
        TooFar => "超出采集范围，请移近工人",
        NoRoute => "道路受阻，请修通采集点",
        Retry => "寻路失败，稍后重新派工",
        NoSource => "未找到可采集的材料",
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
    let mut arrow_command = None;
    let player = target.command_owner(world);
    let remote = player.is_some_and(|p| p.player_id != owner);
    let (name, details, activity, portrait, buttons) = match target {
        SelectedTarget::Citizen(id) => {
            let Some(c) = world.citizens.iter().find(|c| c.id == id) else {
                return;
            };
            let hp_text = if c.is_incapacitated() {
                format!("重伤昏迷 · 意志 {:.1}/{}", c.guts.max(0.0), world.resources.max_guts())
            } else {
                format!("HP {:.0}/{:.0}", c.hp, c.max_hp)
            };
            let golem = c.golem_spec(world);
            let details = if let Some((eaten, target)) = world.child_growth(c) {
                format!("幼崽 · {hp_text} · 成长 {eaten:.0}/{target:.0} · 饱食 {:.0}%", c.food_percent(world.resources.meal_rules()))
            } else if let Some(spec) = golem {
                format!("{} · {hp_text}", spec.job.description())
            } else {
                format!(
                    "{} · {hp_text} · {} {:.0}% · {}({:.0})",
                    world.job_title(c),
                    sh_assets::i18n::t("ui.sheet.food"),
                    c.food_percent(world.resources.meal_rules()),
                    c.mood_band(&world.resources).label(),
                    c.happiness
                )
            };
            if c.owner == owner && golem.is_none() {
                arrow_command = c.arrow_command(&assets.vanilla.constants.archery.arrows);
            }
            let buttons = if golem.is_some() { usize::from(c.owner == owner) }
                else { usize::from(c.job.is_crafter(&world.resources)) + usize::from(care::rescue_command(c, owner).is_some())
                    + usize::from(c.owner == owner && !world.is_child(c) && !c.is_incapacitated()) + usize::from(arrow_command.is_some()) + 2 };
            if golem.is_none() { care_tip = Some(care::describe(world, c)); }
            service = engineer::Service::worker(world, c);
            let farming = field::visible(c);
            if farming || golem.is_none() && activity::visible(world, c) { active_citizen = Some(c); }
            let activity = if farming { field::label(world, c) }
            else if c.is_incapacitated() || c.task.resting_from_injury()
                || (matches!(c.task, sh_sim::CitizenTask::Sleep { in_bed: true, .. })
                    && world.town(c.owner).medic_requests.contains(&c.id)) {
                care_tip.as_ref().map(|s| s.label.clone()).unwrap_or_else(|| c.status_text(&world.resources))
            } else { c.status_text(&world.resources) };
            (
                c.name.clone(),
                details,
                activity,
                tex.get_or_render_member_portrait(ctx, assets, c.race, c.outfit_style, c.appearance_id, c.has_trait_uri("stonehearth:traits:magnificent_beard")),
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
            let fixed = node.kind.harvest_products(&world.resources, world.biome).next();
            let extras = plant.map_or(&[][..], |p| p.extra_items.as_slice());
            let gold = plant.is_some_and(|p| p.extra_gold);
            let (mut detail, icon) = if node.uproot && let Some(id) = whole {
                (format!("收起整株{}", world.resources.get(id).display_name), Some(tex.resource_icon(ctx, assets, id)))
            } else if !ready && next.is_some() {
                ("生长中，尚不能采集".to_owned(), None)
            } else if fixed.is_some() || !extras.is_empty() || gold {
                let mut detail = node.kind.harvest_products(&world.resources, world.biome)
                    .map(|id| world.resources.get(id).display_name.as_str()).collect::<Vec<_>>().join("、");
                let mut first = true;
                let names = extras.iter().filter(|id| !plant.is_some_and(|p| p.guaranteed.contains(id)))
                    .map(|&id| world.resources.get(id).display_name.as_str()).chain(gold.then_some("金币"));
                for name in names {
                    if first {
                        if !detail.is_empty() { detail.push_str(" · "); }
                        detail.push_str("可能获得");
                        first = false;
                    } else {
                        detail.push('、');
                    }
                    detail.push_str(name);
                }
                let icon = fixed.or_else(|| extras.first().copied()).map(|id| tex.resource_icon(ctx, assets, id));
                (detail, icon)
            } else if matches!(node.kind, sh_sim::HarvestKind::Flora { .. }) {
                ("可清除的植株".to_owned(), None)
            } else {
                use sh_sim::HarvestKind::*;
                let (tip, file) = match node.kind {
                    EvilRoot => ("挖通地道后采集，削弱泰坦 10 点", "root_of_evil/root_of_evil"),
                    Bramble(0) => ("四小时后长成荆棘茎", "bramble/sprout/bramble_sprout"),
                    Bramble(1 | 2) => ("阻碍通行，四小时后长成荆棘", "bramble/stem/bramble_stem"),
                    _ => ("阻碍通行，清除后心情 +3", "bramble/bramble"),
                };
                (tip.to_owned(), tex.get_or_load_icon(ctx, assets, &format!("stonehearth/entities/corruption/{file}.png")))
            };
            if node.pollinated_until > world.tick_count { detail.push_str(" · 已授粉"); }
            if node.quality as u8 > 1 { detail.push_str(&format!(" · {}", node.quality.label())); }
            let status = if node.depleted && node.uproot {
                format!("约 {:.1} 游戏小时后再生并收起", node.regrow_timer / sh_sim::calendar::SIM_SECONDS_PER_HOUR)
            } else if node.depleted && !node.clear_permanently {
                format!("约 {:.1} 游戏小时后再生", node.regrow_timer / sh_sim::calendar::SIM_SECONDS_PER_HOUR)
            } else if !ready && !node.clear_permanently && let Some((name, hours)) = next {
                format!("约 {hours:.1} 游戏小时后长成{name}")
            } else if let Some(id) = node.reserved_by
                && let Some(c) = world.citizens.iter().find(|c| c.id == id) {
                format!("{} · {}", c.name, c.status_text(&world.resources))
            } else if !remote && let Some(reason) = world.harvest_block(owner, node) {
                let prefix = if node.harvest_owner.is_some() { "已标记 · " } else { "" };
                format!("{prefix}{}", harvest_issue(reason))
            } else if node.harvest_owner.is_some() {
                if node.transplant_target().is_some() { "等待移栽".to_owned() }
                else if node.uproot { "等待收起整株".to_owned() }
                else if node.clear_permanently { "等待清除".to_owned() }
                else { "等待采集".to_owned() }
            } else if let Some((name, hours)) = next {
                format!("可采集 · 约 {hours:.1} 游戏小时后变为{name}")
            } else {
                "可采集".to_owned()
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
                format!("{} · 建筑 {}", camp.name, part + 1),
                format!("耐久 {:.0}/{:.0} · 可见守军 {} 名", piece.hp, piece.max_hp, world.visible_camp_guards(id)),
                "选中战士或小队后右键攻击，Shift + 右键清剿整座营地".to_owned(),
                tex.subject_icon(ctx, assets, &piece.qb_path),
                0,
            )
        }
        SelectedTarget::Hostile(id) => {
            let Some(m) = world.hostiles.iter().find(|h| h.id == id && h.hp > 0.0 && world.hostile_in_view(h)) else {
                return;
            };
            let mut camp_info = m
                .camp_id
                .and_then(|cid| world.known_enemy_camps().find(|c| c.id == cid))
                .map(|c| format!("所属营地：{}", c.name))
                .or_else(|| world.campaigns.titan.tentacles.iter().find(|t| t.unit == id).map(|t| t.objective(world)))
                .unwrap_or_else(|| "游荡敌对生物".to_owned());
            if let Some(climate) = m.climate_modifiers() {
                camp_info.push_str(match climate.rank.cmp(&0) {
                    std::cmp::Ordering::Less => " · 受寒",
                    std::cmp::Ordering::Greater => " · 受热",
                    std::cmp::Ordering::Equal => " · 淋湿",
                });
            }
            (
                format!("{}{}", m.custom_name.clone().unwrap_or_else(|| m.kind.localized_label()),
                    if m.kind.is_boss() { " [首领]" } else { "" }),
                format!(
                    "生命 {:.0}/{:.0} · 攻击 {:.0} · 护甲 {:.0} · 威慑 {:.0}",
                    m.hp.max(0.0),
                    m.max_hp,
                    world.hostile_power(m),
                    m.armor,
                    world.hostile_menace(m)
                ),
                if m.hit_stunned() { format!("硬直 {:.1} 秒 · {camp_info}", m.attack_anim_timer) } else { camp_info },
                tex.subject_icon(ctx, assets, world.hostile_model(m)),
                0,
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
            let pet_line = if let Some(status) = visit { status }
            else if let sh_sim::CritterKind::Aquatic { fry, dry, .. } = w.kind {
                if dry > 0 { "缺水窒息中，请立即恢复水位".to_owned() }
                else if fry { format!("约 {:.1} 游戏小时后成年", w.growth_left) }
                else if w.wool_left < w.growth_left { format!("约 {:.1} 游戏小时后产卵", w.wool_left.max(0.0)) }
                else { "游动中".to_owned() }
            }
            else if let (Some(c), Some(pet), Some(profile)) = (person, w.pet, w.pet_profile(&world.resources)) {
                format!("主人 {} · {}", c.name, pet.status(profile))
            } else if matches!(w.kind, sh_sim::CritterKind::OstrichEgg(_)) {
                format!("约 {:.1} 游戏小时后孵化", w.growth_left)
            } else if raised.is_some() {
                if w.growth_left > 0.0 { format!("约 {:.1} 游戏小时后成年", w.growth_left) }
                else { "定期产下大鸟蛋".to_owned() }
            } else if let Some(at) = w.release_at() {
                let hours = (at - world.sim_time) / sh_sim::calendar::SIM_SECONDS_PER_HOUR;
                let status = match w.pasture_visit {
                    Some(v) if v.owner != owner => "其他城镇的动物",
                    Some(_) if w.growth_left > 0.0 => "成年后本城可认领",
                    Some(_) => "本城牧羊人可认领",
                    None => "已经放生",
                };
                if hours > 0.0 { format!("{status}，约 {hours:.1} 游戏小时后离开") }
                else { format!("{status}，空闲后离开") }
            } else {
                match w.kind {
                    sh_sim::CritterKind::DuckDuck | sh_sim::CritterKind::Ostrich => "野生鸟类 · 可获得禽肉、肉干和羽毛",
                    sh_sim::CritterKind::Deer | sh_sim::CritterKind::Caribou | sh_sim::CritterKind::Boar =>
                        "大型猎物 · 北方联盟弓箭手可狩猎",
                    sh_sim::CritterKind::Grazing(_) => "牧羊人可以将成畜领回对应的牧场",
                    _ => "二级捕兽者巡查狩猎区时有机会收养猎物",
                }.to_owned()
            };
            (
                if matches!(w.kind, sh_sim::CritterKind::Aquatic { .. }) { sh_assets::i18n::resolve_text(species) }
                else { w.pet_name().unwrap_or(species).to_owned() },
                //野生动物受伤时在标签旁简短显示剩余与总生命值。
                if guest { "神秘来客".to_owned() }
                else if let Some((hp, max)) = w.aquatic_health(&world.resources) {
                    format!("水生动物 · 生命 {hp}/{max}")
                }
                else if w.pet_malnourished(&world.resources) { format!("{species} · 营养不良") }
                else if w.pet.as_ref().is_some_and(sh_sim::PetState::is_companion) { format!("{species} · 特质伴宠") }
                else if w.pet_of.is_some() { format!("{species} · 城镇宠物") }
                else if let sh_sim::CritterKind::OstrichEgg(town) = w.kind {
                    if town == owner { "本城孵化中" } else { "其他城镇孵化中" }.to_owned()
                }
                else if let Some((town, hp)) = raised {
                    let animal = if town == owner { "本城动物" } else { "其他城镇的动物" };
                    format!("{animal} · 生命上限 {hp:.0}")
                }
                else if let Some(v) = w.pasture_visit {
                    let status = if v.released { "已放归" } else { "等待引种" };
                    format!("{species} · {status}")
                }
                else if w.release_at().is_some() { format!("{species} · 已放生") }
                else if let Some((hp, max_hp)) = world.hunt_health(w) && (hp < max_hp || w.kind == sh_sim::CritterKind::Ostrich) {
                    format!("野生动物 · 生命 {:.0}/{:.0}", hp.ceil(), max_hp.ceil())
                } else { "野生动物".to_owned() },
                pet_line,
                None,
                usize::from(person.is_some()) + usize::from(person.is_some_and(|c| c.owner == owner)),
            )
        }
        SelectedTarget::Livestock(id) => {
            let Some(a) = world.livestock.iter().find(|c| c.id == id) else {
                return;
            };
            let stages = &a.kind.pasture_definition(&world.resources).stages;
            let status = if a.waiting_for_promotion() {
                "等待牧羊人换岗".to_owned()
            } else if a.following() {
                "跟随牧羊人返回牧场".to_owned()
            } else if a.stray {
                "已走失，等待牧羊人找回".to_owned()
            } else if a.eating() {
                "正在吃饲料".to_owned()
            } else if a.slaughter_marked {
                "等待牧羊人屠宰，可取消".to_owned()
            } else if a.malnourished(&world.resources) {
                "营养不良，持续失血，暂停产出".to_owned()
            } else if a.hungry(&world.resources) {
                "饥饿，正在寻找饲料".to_owned()
            } else if let Some(action) = a.chat_status() {
                action.to_owned()
            } else if let Some(hours) = stages.hatch_in(a.growth_left) {
                format!("受精蛋，约 {hours:.1} 小时后孵化")
            } else if a.growth_left > 0.0 {
                format!("幼畜，约 {:.1} 小时后成年", a.growth_left)
            } else if let Some((item, _)) = a.kind.habitat(world).renewable {
                let action = if a.kind.pasture_definition(&world.resources).products.as_ref().is_some_and(|p| p.collect_node) {
                    "有机会找到"
                } else { "产出" };
                format!("约 {:.1} 小时后{action}{}", a.renewal_left, world.resources.get(item).display_name)
            } else if matches!(a.kind, sh_sim::LivestockKind::Rabbit | sh_sim::LivestockKind::Custom(_)) {
                "成年，可参与繁育".to_owned()
            } else {
                let Some(data) = &world.resources.vanilla else { return };
                let rule = if a.kind == sh_sim::LivestockKind::Sheep {
                    &data.animal_products.wool
                } else {
                    &data.animal_products.eggs
                };
                let product = &world.resources.get(rule.product.item).display_name;
                if a.wool_ready(&world.resources) {
                    format!("{product}可收取，等待牧羊人")
                } else if a.renewal_left == 0.0 {
                    format!("等待开始生产{product}")
                } else {
                    format!("约 {:.1} 小时后产出{product}", a.renewal_left)
                }
            };
            (
                format!("牧场{}", a.kind.pasture_definition(&world.resources).display_name),
                if let Some(stats) = &a.stage(&world.resources).animal {
                    format!("牧场 #{} · 生命 {}/{} · 热量 {:.0} · 社交 {:.0}/{}",
                        a.pasture_id, a.hp, stats.health, a.calories, a.social_satisfaction(), stats.social.maximum)
                } else { format!("牧场 #{}", a.pasture_id) },
                if let Some(effect) = a.climate {
                    format!("{} · 移速降低 {:.0}% · {status}", a.climate_label().unwrap(), (1.0 - effect.speed) * 100.0)
                } else { status },
                None,
                usize::from(a.can_slaughter(&world.resources) || a.slaughter_marked),
            )
        }
        SelectedTarget::Visitor(id) => {
            let Some(v) = world.visitor_info(id) else { return; };
            (
                v.name.to_owned(),
                v.activity.to_owned(),
                v.notice.map_or_else(String::new, |b| b.title.clone()),
                tex.subject_icon(ctx, assets, v.model),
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
                    "已预订床位，离店时有 40% 的机会留下谢礼"),
                VisitStage::ToBed => ("前往旅客床位".into(), "入住后休息七小时"),
                VisitStage::Sleeping => (format!("休息中 · 剩余 {:.1} 小时", t.stay_hours_left),
                    "醒来后退房，谢礼价值受床铺和环境魅力影响"),
                VisitStage::Leaving => ("正在离城".into(), "正在走向城外"),
            };
            (
                format!("旅人 · {}", t.name),
                status,
                description.to_owned(),
                None,
                0,
            )
        }
        SelectedTarget::StandaloneLadder(id) => {
            let Some(lad) = world.standalone_ladders.iter().find(|l| l.id == id) else {
                return;
            };
            let built_n = lad.built.iter().filter(|&&b| b).count();
            (
                format!("独立木梯 #{}", lad.id),
                format!("高度 {} 格 · 已搭建 {built_n}/{}", lad.height, lad.height),
                if lad.teardown {
                    "正在自顶向下拆除木梯".to_owned()
                } else {
                    "供居民跨越悬崖、高墙与矿坑".to_owned()
                },
                None,
                usize::from(!lad.teardown),
            )
        }
        SelectedTarget::DroppedItem(id) => {
            let Some(d) = world.dropped_items.iter().find(|d| d.id == id) else { return; };
            let def = world.resources.get(d.kind);
            quality = d.quality;
            maker = world.maker_name(d.maker);
            let placeable = d.build_voxels == 0 && def.meta.furniture.is_some();
            let seed = world.can_use_seed(owner, d.kind);
            let tonic = world.resources.tonics().find(d.kind);
            let detail = if d.build_voxels > 0 {
                format!("建材余料 · 还可砌 {} 格", d.build_voxels)
            } else if seed {
                sh_assets::i18n::t("stonehearth.data.commands.use_seeds.description")
            } else if world.resources.encounters.scrolls.contains_key(&d.kind) {
                "研读卷轴，学会一张尚未掌握的图样".into()
            } else if let Some(t) = tonic {
                tonics::description(world.resources.tonics(), t)
            } else if placeable {
                "可摆放成品".to_owned()
            } else if let Some(description) = world.decay_stage(d.kind, d.food).and_then(|s| s.description.as_ref()) {
                description.clone()
            } else if def.meta.food.is_some() {
                format!("食物物资 · 剩余 {} 份", d.food.portions)
            } else if def.meta.equipment.is_some() {
                "装备物品（居民满足条件将自动换装）".to_owned()
            } else {
                format!("地面物资 · 价值 {}G", def.meta.net_worth_gold)
            };
            (
                def.display_name.clone(),
                detail,
                if d.reserved_by.is_some() { "已被工人预约搬运" } else if d.loot_requested_by.is_some() { "已标记拾取" }
                else if remote { "其他城镇的物资" } else if seed { "可使用种子解锁作物" }
                else if tonic.is_some() && world.drop_owner(d) == owner { "可使用补剂，效果覆盖本城居民" }
                else if placeable { "可点击右侧直接放置" } else { "等待搬入仓储区或使用" }.to_owned(),
                Some(tex.resource_icon(ctx, assets, d.kind)),
                usize::from((placeable || seed || tonic.is_some()) && d.reserved_by.is_none() && world.drop_owner(d) == owner),
            )
        }
        SelectedTarget::Building(id) => {
            let Some(b) = world.buildings.iter().find(|b| b.id == id) else {
                return;
            };
            let is_designing = b.phase == sh_sim::ConstructionPhase::Designing;
            let (scaffolds, ladders) = b.active_support_counts();
            let resume = is_designing && state.revising_site(id);
            if b.owner == owner && !resume && !b.free_build && !b.work_phase().evacuating()
                && b.phase != sh_sim::ConstructionPhase::Completed {
                bill = Some(crate::ui_build_designer::SiteBill::selected(ctx, world, b));
            }
            let detail_line = if is_designing && bill.is_some() {
                format!("待开工 · 结构 {} 格 · 配件 {} 件", b.voxels.len(), b.fixtures.len())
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
                        if left == 0 { format!("{name} {n}（库存 {stock}）") }
                        else { format!("{name} {n}（库存 {stock}，余料 {left} 格）") }
                    }).collect::<Vec<_>>().join(" · ");
                format!("待开工 · {need} · 配件 {} 件", b.fixtures.len())
            } else if let Some(status) = b.closing_status() {
                if scaffolds + ladders == 0 { status.to_owned() }
                else { format!("{status} · 脚手架 {scaffolds} 格 · 木梯 {ladders} 节") }
            } else if bill.is_some() && !b.unreachable_cells.is_empty() {
                format!("{} · {} 处受阻，点放大镜定位", b.phase.label(), b.unreachable_cells.len())
            } else if let Some(help) = bill.as_ref().and_then(|b| b.staffing) {
                format!("{} · 打开工地查看详情", help.title)
            } else if scaffolds + ladders > 0 {
                format!("{} · 脚手架 {scaffolds} 格 · 木梯 {ladders} 节", b.phase.label())
            } else {
                format!("{} × {} × {}　{}", b.size.x, b.size.z, b.size.y, b.phase.label())
            };
            let activity_line = if resume {
                "正在修改这张蓝图，返回改图后可以应用修改或开始建造".to_owned()
            } else if b.owner == owner && b.phase.evacuating() && !b.unreachable_cells.is_empty() {
                format!("{} 处撤离受阻 · 点放大镜定位", b.unreachable_cells.len())
            } else if b.debris_settling() {
                "已拆除全部结构".to_owned()
            } else if b.phase == sh_sim::ConstructionPhase::Demolishing {
                format!("拆除中 · 尚余 {} 格", b.voxels.len())
            } else if is_designing {
                if b.owner == owner { "确认开始建造后，工人将清理地基并搬运建材".to_owned() } else { "等待所属城镇确认开工".to_owned() }
            } else if b.phase == sh_sim::ConstructionPhase::Paused {
                crate::ui_build_designer::paused_summary(world, b)
            } else if let Some(ref miss) = b.missing_reason {
                format!("⚠ {miss}")
            } else if b.phase == sh_sim::ConstructionPhase::Clearing {
                crate::ui_build_designer::ground_summary(world, b)
            } else if matches!(b.phase, sh_sim::ConstructionPhase::TeardownScaffolding | sh_sim::ConstructionPhase::Completed) {
                format!("已砌筑 {} 格 · 已安装配件 {} 件", b.placed_voxel_count(), b.placed_fixture_count())
            } else if bill.is_some() || b.free_build {
                format!("砌筑 {}/{} · 配件 {}/{}", b.placed_voxel_count(), b.voxels.len(),
                    b.placed_fixture_count(), b.fixtures.len())
            } else {
                let cells = world.site_materials(b).unpaid();
                let (_, fragments) = world.building_material_stock(b.owner);
                let need = world.resources.building_costs_after(&cells, &fragments);
                let summary = world.resources.building_materials().zip(need).filter(|(_, n)| *n > 0)
                    .map(|(mat, n)| format!("{} {n}", world.resources.building_resource(mat).name))
                    .collect::<Vec<_>>().join(" / ");
                let remaining = if summary.is_empty() { String::new() } else { format!(" · 余需{summary}") };
                format!(
                    "砌筑 {}/{} · 配件 {}/{}{remaining}",
                    b.placed_voxel_count(),
                    b.voxels.len(),
                    b.placed_fixture_count(),
                    b.fixtures.len()
                )
            };
            (
                b.name.clone(),
                detail_line,
                activity_line,
                Some(tex.build_menu.clone()),
                if resume { 1 } else { usize::from(b.owner == owner && !b.unreachable_cells.is_empty())
                    + usize::from(b.owner == owner && b.phase != sh_sim::ConstructionPhase::Demolishing) * (usize::from(is_designing)
                    + usize::from(is_designing && b.design.is_some() && state.site_edit.is_none())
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
                    let description = if buff == sh_sim::TownBannerBuff::None { "营地旗帜" } else { buff.label() };
                    ("营旗".to_owned(), description, Some("stonehearth/ui/game/start_menu/images/town.png"))
                }
                sh_sim::PropKind::Firepit => {
                    let uri = prop.hearth_uri.as_deref().unwrap_or("stonehearth:decoration:firepit");
                    let entry = assets.catalog.get(uri);
                    let name = entry.map_or_else(|| "营地火堆".to_owned(), |e| e.display_name.clone());
                    let status = if prop.fire.is_lit() { "火焰燃烧中" }
                        else if prop.fire == sh_sim::firepit::FireState::Fueled { "已添柴，等待点燃" }
                        else { "火堆已熄灭" };
                    (name, status, entry.and_then(|e| e.icon_path.as_deref()))
                }
            };
            let icon = icon.and_then(|path| tex.get_or_load_icon(ctx, assets, path));
            let details = if prop.owner == owner { format!("{} · 可原地旋转或搬迁", player.town_name) }
                else { player.town_name.clone() };
            (name, details, activity.to_owned(), icon, 3 * usize::from(prop.owner == owner))
        }
        SelectedTarget::Furniture(id) => {
            let Some(b) = world.furniture.iter().find(|b| b.id == id) else {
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
                let status = if available { "可开启" }
                    else if b.owner != owner { "属于其他城镇" } else { "清剿营地后可开启" };
                (entry.display_name.clone(), status.to_owned(), treasure.description.clone(),
                 tex.get_or_load_icon(ctx, assets, "stonehearth/data/commands/open_loot/open_loot.png"), usize::from(available))
            } else {
            let item = assets.catalog.get(&b.uri);
            let image = item
                .and_then(|e| e.icon_path.as_deref())
                .and_then(|p| tex.get_or_load_icon(ctx, assets, p));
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
            if b.built && (world.resources.activities.training.contains_key(&b.uri)
                || world.resources.activities.aquatic.iter().any(|species| species.captive == b.uri)
                || world.resources.activities.piles.contains_key(&b.uri)
                || world.resources.activities.research.contains_key(&b.uri)
                || world.resources.activities.refits.contains_key(&b.uri)
                || matches!(b.activity.as_deref(), Some(sh_sim::activities::Activity::Recover { .. }))) {
                activities::draw(ctx, tex, assets, world, b, !remote && b.owner == owner, actions);
            } else if b.built && let Some(rule) = b.extension_rule(&world.resources)
                && rule.kind != sh_assets::fixtures::ExtensionKind::Pipe {
                extensions::draw(ctx, tex, assets, world, b, owner, rule, actions);
            } else if b.built && let Some(defs) = &world.crops.planters && let Some(pot) = defs.pots.get(&b.uri) {
                planters::draw(ctx, tex, assets, world, b, !remote && b.owner == owner, defs, pot, actions);
            } else if !remote && b.built && let Some(st) = &b.storage && st.fuel.is_none() {
                stockpile::draw_window(ctx, tex, assets, state, world, owner, stockpile::Store::Box(b, st), actions);
            }
            let mut detail = item.map_or("家具", |e| e.category.label()).to_owned();
            if let Some(food) = b.servings() {
                let d = &world.resources.activities.service[&b.uri];
                let kind = if d.cup.is_some() { "饮料" } else { "餐食" };
                detail = format!("{kind} · 剩余 {}/{} 份", food.portions, d.count);
                if d.replace { detail.push_str(" · 用完自动补货"); }
            }
            if b.built && let Some(rule) = world.crops.pollinators.get(&b.uri) {
                let status = if !rule.active[world.season as usize] { "当季休眠" }
                    else if world.terrain.is_sheltered(b.cell.x, b.cell.y + 3, b.cell.z) { "顶部有遮挡" }
                    else { match b.pollination.and_then(|s| s.available) {
                        Some(0) => "缺少花源",
                        Some(n) if n > rule.targets.saturating_mul(4) => "花源充足",
                        Some(_) => "正常授粉",
                        None => "等待授粉",
                    } };
                let score = b.pollination.map_or(0, |s| s.score);
                detail = format!("{status} · 范围 {} 格 · 积分 {score}/{}", rule.range, rule.max_score);
            } else if b.built && let Some(ward) = b.titan_ward {
                let spec = world.resources.get(ward.kind).meta.titan_ward.as_ref().expect("已部署结界缺少光环定义");
                if b.owner == owner && !b.should_restock {
                    service = Some(engineer::Service::fixture(world, b));
                }
                detail = format!("结界范围 {:.0} 格 · 耐久 {:.0}/{:.0}", spec.radius, b.hp, b.max_hp);
            } else if b.built && b.door_work_units.is_some() {
                if b.owner == owner && !b.should_restock && b.hp < b.max_hp {
                    service = Some(engineer::Service::fixture(world, b));
                }
                let state = if b.locked { "已上锁" } else { "开放通行" };
                detail = format!("{state} · 耐久 {:.0}/{:.0}", b.hp, b.max_hp);
            } else if is_door {
                detail = format!("{detail} · {}", if b.locked { "已上锁" } else { "开放通行" });
            } else if is_bed {
                let owner_name = b
                    .owner_citizen
                    .and_then(|oid| world.citizens.iter().find(|c| c.id == oid))
                    .map(|c| c.name.as_str())
                    .or_else(|| world.travelers.iter().find(|t| t.bed_id == b.id).map(|t| t.name.as_str()))
                    .unwrap_or(if b.priority_care { "优先护理" } else if b.for_travelers { "旅人专用" } else { "公共床位" });
                detail = format!("{detail} · {owner_name}");
            } else if b.delivery == sh_sim::installation::Delivery::AwaitingReplacement {
                let kind = world.resources.find(&b.uri).expect("补建蓝图必须是已登记的实物");
                if b.owner == owner {
                    replacement_recipe = world.blueprint_recipe(owner, kind, None);
                }
                detail = "原址补建 · 等待同款成品".to_owned();
            } else if b.is_siege_gizmo() {
                if b.owner == owner && b.built && !b.should_restock {
                    service = Some(engineer::Service::fixture(world, b));
                }
                detail = format!(
                    "{} · 剩余次数 {}/{} · 耐久 {:.0}/{:.0}",
                    if b.siege_is_turret { "防御炮台" } else { "机械陷阱" },
                    b.ammo,
                    b.max_ammo,
                    b.hp.max(0.0),
                    b.max_hp
                );
            } else if let Some(text) = devices::status(world, b) {
                detail = text;
            } else if b.is_market_stall() {
                detail = if let Some(t) = world.traders.iter().find(|t| t.stall == Some(id)) {
                    format!("{} · {}", t.shop_name, if world.stall_ready(id) { "营业中" } else { "正在准备开摊" })
                } else if world.managed_stall(b) { "市场摊位 · 每日开市时安排商人".to_owned() }
                    else if world.weather == sh_sim::WeatherKind::Titanstorm { "市场摊位 · 风暴中暂停".to_owned() }
                    else if !world.trader_calls_open(b.owner) { "市场摊位 · 等待商路开通".to_owned() }
                    else if b.stall_cooldown_hours > 0.0 { format!("市场摊位 · 冷却 {:.1}h", b.stall_cooldown_hours) }
                    else { "市场摊位 · 可呼叫商队".to_owned() };
            } else if world.is_sale_shelf(id) {
                let units: u32 = world.shelf_offers(id).iter().map(|row| row.3).sum();
                detail = format!("售货架 · {units} 件在售 · 旅客和其他玩家可以购买");
            } else if let Some(bin) = b.storage.as_ref().and_then(|s| s.fuel.as_ref()) {
                let rule = &world.resources.fuels[&bin.station];
                let status = if b.has_fuel(&world.resources) { "燃料" } else { "缺燃料" };
                detail = format!("{status} {} · 预约 {} · 每批 {}", bin.units(rule), world.fuel_reserved(b), rule.per_use);
            } else if let Some(st) = &b.storage {
                let used = st.items.len() + st.installation_claims.len();
                let filter = if st.all_allowed { "全收" } else { "已过滤" };
                detail = format!("储物箱 · {used}/{} 格 · {filter}", st.capacity);
                if st.reserved_slots > 0 {
                    detail.push_str(&format!(" · 预留 {}", st.reserved_slots));
                }
            }
            (
                {
                    let name = item.map_or_else(|| b.uri.clone(), |e| e.display_name.clone());
                        if world.town(b.owner).story.amberstone == sh_sim::AmberstoneStage::Housing
                            && let Some(h) = world.amberstone_housing_at(b)
                        {
                            format!("[可达空床 {}/{}][魅力 {:.1}/{}] {name}", h.beds.len(), h.required, h.appeal, h.min_appeal)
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
                    b.reserved_by.and_then(|cid| world.citizens.iter().find(|c| c.id == cid))
                        .map_or_else(|| "等待搬运工和可用仓位 · 可取消收起".into(),
                            |c| format!("{} 正在取件 · 可取消收起", c.name))
                } else if b.is_patch_stone(&world.resources) { "地形生成中 · 暂时无法移动".into() }
                else if let Some(status) = world.nest_status(b) { status }
                else if world.ceremony_monument(id) { "晋升庆典中 · 纪念碑正在升级".into() }
                else if world.summoner_locked(id) { "召唤风暴中 · 暂时无法移动".into() } else { detail },
                if b.should_restock {
                    if b.reserved_by.is_some() { "正在收起" } else { "等待收起" }
                } else if b.built && is_bed && b.owner == owner {
                    world.bed_change_problem(owner, b).unwrap_or("空闲 · 可调整床位用途")
                } else if b.built { "已放置" } else { match b.delivery {
                    sh_sim::installation::Delivery::AwaitingReplacement if b.owner == owner && world.installation_stock(owner, &b.uri) > 0 =>
                        "已有同款成品，等待工人和送货通路",
                    sh_sim::installation::Delivery::AwaitingReplacement => "等待同款成品，到货后自动安装",
                    sh_sim::installation::Delivery::AwaitingPlant(_) => "等待工人收起原株并移栽",
                    sh_sim::installation::Delivery::Relocating(_) => "等待搬迁原件",
                    sh_sim::installation::Delivery::Waiting(_) if b.requires_geomancer(&world.resources) => "等待地术师放置",
                    sh_sim::installation::Delivery::Waiting(_) => "等待建造人员取件安装",
                    sh_sim::installation::Delivery::Carrying(id) if world.citizens.iter()
                        .any(|c| c.id == id && c.anim_state == sh_sim::AnimState::CastGeomancer
                            && c.anim_time >= c.geomancer_cast_seconds(&world.resources)) => "等待居民让出召唤位置",
                    sh_sim::installation::Delivery::Carrying(id) if world.citizens.iter()
                        .any(|c| c.id == id && c.anim_state == sh_sim::AnimState::CastGeomancer) => "地术师正在施法",
                    sh_sim::installation::Delivery::Carrying(id) if world.citizens.iter()
                        .any(|c| c.id == id && c.placing_fixture()) => "工人正在放下成品",
                    sh_sim::installation::Delivery::Carrying(id) if world.citizens.iter()
                        .any(|c| c.id == id && c.path.is_empty() && c.anim_state == sh_sim::AnimState::CarryIdle) => "等待居民让出安装位置",
                    sh_sim::installation::Delivery::Carrying(id) if world.citizens.iter()
                        .any(|c| c.id == id && c.anim_state == sh_sim::AnimState::Work) => "工人正在安装",
                    sh_sim::installation::Delivery::Carrying(_) => "工人正在运送成品",
                    sh_sim::installation::Delivery::OnSite if b.reserved_by.is_some_and(|id| world.citizens.iter()
                        .any(|c| c.id == id && c.anim_state == sh_sim::AnimState::Work)) => "工人正在安装",
                    sh_sim::installation::Delivery::OnSite => "成品已到达，等待安装",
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
                    ("牧场".to_owned(), format!("牲畜 {count} / {}", z.max_animals))
                }
                SelectedTarget::TrappingZone(_) => {
                    let Some(z) = world.trapping_zones.iter().find(|z| z.id == id) else { return };
                    ("猎场".to_owned(), format!("已布置 {} 个陷阱", z.traps.len()))
                }
                SelectedTarget::FarmZone(_) => {
                    let Some(z) = world.farm_zones.iter().find(|z| z.id == id) else { return };
                    (z.name.clone(), format!("农田 · {} × {} 格", z.size_xz.x, z.size_xz.y))
                }
                _ => {
                    let Some(z) = world.stockpile_zones.iter().find(|z| z.id == id) else { return };
                    let slots = world.stockpile_slots.iter().filter(|s| s.zone_id == id);
                    let used = slots.clone().filter(|s| s.occupied_by.is_some()).count();
                    (z.name.clone(), format!("堆场 · 已用 {used} / {} 格", slots.count()))
                }
            };
            (label, details, "队友的区域 · 点击玩家名查看详情".to_owned(), None, 0)
        }
        SelectedTarget::PastureZone(_) | SelectedTarget::TrappingZone(_) => {
            crate::ui_animal_zones::draw(ctx, tex, assets, state, tool, world, owner, target, actions);
            return;
        }
        SelectedTarget::MiningZone(id) => {
            let Some(mz) = world.mining_zones.iter().find(|z| z.id == id) else {
                return;
            };
            let rem = mz.remaining_count();
            (
                format!("{} #{}", if mz.is_tunnel { "矿道区" } else { "自定义矿区" }, mz.id),
                format!("剩余待挖掘方块：{rem} / {}", mz.cells.len()),
                if mz.paused { "已暂停，保留未挖的矿格".to_owned() }
                else if mz.exposed_indices.is_empty() { "没有外露的工作面，需要先挖通入口".to_owned() }
                else { format!("采掘人数 {}/{}", mz.miners(), world.resources.construction_rules().miners_per_zone) },
                None,
                2,
            )
        }
        SelectedTarget::FarmZone(id) => {
            draw_farm_window(ctx, tex, assets, state, tool, world, owner, id, actions);
            return;
        }
        SelectedTarget::StockpileZone(id) => {
            if let Some(zone) = world.stockpile_zones.iter().find(|z| z.id == id) {
                stockpile::draw_window(ctx, tex, assets, state, world, owner, stockpile::Store::Zone(zone), actions);
            }
            return;
        }
        SelectedTarget::Signal(id) => {
            let Some(ping) = world.signal_pings.iter().find(|p| p.id == id) else { return };
            ("地图信号".to_owned(), format!("{} 发出的信号", ping.sender_name),
                format!("约 {:.0} 秒后消失", ping.ttl.ceil()), None, 0)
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
                    format!("{} · {}/{} 人执行队令", party.order_label(), party.pending_count(), count)
                } else { format!("编制成员 {count} 人 · {}", party.order_label()) },
                if remote { "队友的战旗 · 点击玩家名查看详情" }
                else { "使用上方战旗快捷下达驻防、进攻、行军或撤旗指令，点击右侧管理小队成员" }.to_owned(),
                tex.get_or_load_icon(ctx, assets, &icon_path),
                1 + usize::from(party.order.target_pos().is_some()),
            )
        }
    };
    let alteration = match target {
        SelectedTarget::Furniture(id) | SelectedTarget::HarvestNode(id) if !remote => Some(id),
        _ => None,
    };
    let pending = alteration.and_then(|id| world.alteration_order(owner, id));
    let choices = alteration.filter(|_| pending.is_none()).map_or(&[][..], |id| world.alteration_choices(owner, id));
    let buttons = if remote { 0 } else { buttons + choices.len() + usize::from(pending.is_some()) };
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
    let (menu_left, _, dock_scale) = crate::ui_menu::dock_geometry(screen);
    let available = menu_left - screen.left() - 8.0 * dock_scale;
    let requested = (text_w + 126.0 + buttons as f32 * 51.0).max(500.0);
    //长描述可以稍微缩小，超长内容通过悬停阅读，避免选中单位时把底栏顶到第二行。
    let scale = (available / requested).clamp(dock_scale * 0.88, dock_scale);
    let width = requested.min(available / scale).max(500.0);
    let left = (screen.right() - screen.width() * 0.695 - width * scale).max(screen.left() + 4.0 * dock_scale);
    let bottom = screen.bottom() - 13.0;
    let pos = egui::pos2(left, (bottom - 116.0 * scale).max(screen.top()));
    let frame = Rect::from_min_size(pos, Vec2::new(width, 116.0) * scale);
    if let SelectedTarget::Citizen(id) = target && let Some(c) = world.citizens.iter().find(|c| c.id == id && c.golem.is_none()) {
        status_icons::draw(ctx, tex, assets, world, c, frame);
    } else if let SelectedTarget::Hostile(id) = target
        && let Some(unit) = world.hostiles.iter().find(|m| m.id == id && m.hp > 0.0)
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
        .default_size(Vec2::new(width, 116.0))
        .constrain_to(transform.inverse() * screen)
        .movable(false)
        .sense(Sense::click());
    ctx.set_transform_layer(area.layer(), transform);
    area.show(ctx, |ui| {
            let (outer, _) = ui.allocate_exact_size(Vec2::new(width, 116.0), Sense::hover());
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
            let x = portrait_rect.right() + 3.0;
            //红心血量气泡与可视血条（居民重伤时显示红色意志/救援条，怪物与正常居民显示红心+数值+血条）
            let health_info: Option<(f32, f32, bool, bool)> = match target {
                SelectedTarget::Citizen(id) => world
                    .citizens
                    .iter()
                    .find(|c| c.id == id)
                    .map(|c| {
                        if c.is_incapacitated() {
                            (c.guts.max(0.0), world.resources.max_guts(), true, false)
                        } else {
                            (c.hp.max(0.0), c.max_hp.max(1.0), false, false)
                        }
                    }),
                SelectedTarget::EnemyCampPiece(id, part) => world.camp_scenery().find(|c| c.id == id)
                    .and_then(|c| c.props.get(part)).map(|p| (p.hp, p.max_hp, false, true)),
                SelectedTarget::Hostile(id) => world
                    .hostiles
                    .iter()
                    .find(|h| h.id == id && h.hp > 0.0)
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
                    .on_hover_text(format!("{} · {}\n点击查看玩家", p.display_name, p.town_name));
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
            skin::fitted_caption(ui, name_space, Align2::LEFT_CENTER, &name, 22.0, 13.0, name_color);
            if measure(&name, 22.0) > name_space.width() {
                ui.interact(name_space, ui.id().with("entity_name"), Sense::hover()).on_hover_text(&name);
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
                    format!("意志 {:.0}/{:.0}", cur_v.floor(), max_v)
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
                ui.interact(r, ui.id().with(tip), Sense::click())
                    .on_hover_text(tip)
                    .on_hover_cursor(egui::CursorIcon::PointingHand)
                    .clicked()
            };
            if let Some(id) = alteration {
                let opts = &world.resources.encounters.alterations.options;
                if let Some(n) = pending {
                    let tip = format!("取消{}", sh_assets::i18n::resolve_text(&opts[n as usize].label));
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
                                tip = "请萨满改变天气".into();
                                icon = use_icon;
                                needs_item = false;
                            }
                            Device::Barrier { .. } if f.charge != 0 => tip = "开启屏障".into(),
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
                        tip.push_str(&format!("\n需要其中一件材料 · {}", items.join("、")));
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
                        && command(ui, tex, "stonehearth/ui/game/start_menu/images/harvest.png", if reveal { "揭开伪装" } else { "收集" }) {
                        actions.player_commands.push(sh_sim::PlayerCommand::SearchFind { id, reveal });
                        actions.clicked_ui = true;
                    }
                    if let Some(b) = world.visitor_info(id).and_then(|v| v.notice)
                        && command(ui, tex, "stonehearth/data/commands/trigger_trader_encounter/trigger_trader_encounter.png",
                            if b.kind == sh_sim::BulletinKind::Shop { "与商人交易" } else { "打开来客委托" }) {
                        state.open_bulletin(b, world, owner, actions);
                        actions.clicked_ui = true;
                    }
                }
                SelectedTarget::DroppedItem(id) => {
                    if let Some(d) = world.dropped_items.iter().find(|d| d.id == id && d.build_voxels == 0 && d.reserved_by.is_none())
                        && world.drop_owner(d) == owner
                    {
                        let source = StockSelection::Exact(ItemSource::Ground(id));
                        let def = world.resources.get(d.kind);
                        if world.can_use_seed(owner, d.kind) {
                            let tip = sh_assets::i18n::t("stonehearth.data.commands.use_seeds.description");
                            if command(ui, tex, "stonehearth/data/commands/use_seeds/use_seeds.png", &tip) {
                                actions.player_commands.push(sh_sim::PlayerCommand::UseCropSeed { item_key: def.key.clone(), source });
                                actions.clicked_ui = true;
                                actions.clear_selection = true;
                            }
                        } else if world.resources.encounters.scrolls.contains_key(&d.kind) {
                            if command(ui, tex, "stonehearth/data/commands/use_consumable/use_consumable.png", "研读卷轴") {
                                actions.player_commands.push(sh_sim::PlayerCommand::UseRecipeScroll { item_key: def.key.clone(), source });
                                actions.clicked_ui = true;
                            }
                        } else if let Some(t) = world.resources.tonics().find(d.kind) {
                            let mut tip = format!("使用一瓶{}\n{}", def.display_name, tonics::description(world.resources.tonics(), t));
                            if def.meta.furniture.is_some() { tip.push_str("\n按住 Shift 点击可放置这瓶补剂"); }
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
                        } else if def.meta.furniture.is_some() && ui.button("放置").clicked() {
                            actions.place_stored_item = Some((d.kind, source));
                        }
                    }
                }
                SelectedTarget::WildCritter(id) => {
                    if let Some(w) = world.wild_critters.iter().find(|w| w.id == id)
                        && let Some(person) = world.pet_owner(w) && let Some(name) = w.pet_name()
                    {
                        let profile = command(ui, tex, "stonehearth/ui/game/character_sheets/pet_character_sheet/images/edit.png",
                            if person.owner == owner { "查看宠物档案或改名" } else { "查看宠物档案" });
                        let release = person.owner == owner && command(ui, tex, "stonehearth/data/commands/release_pet/release_pet.png",
                            if w.pet.as_ref().is_some_and(sh_sim::PetState::is_companion) {
                                "放生伴宠，主人会失去「动物之友」特质"
                            } else { "放生宠物，解除与主人的关系" });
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
                            if a.slaughter_marked { "取消屠宰" } else { "指派牧羊人屠宰选中的成年牲畜" },
                        )
                    {
                        actions.player_commands.push(sh_sim::PlayerCommand::SetZoneConfig {
                            zone_kind: 2,
                            zone_id: a.pasture_id,
                            mask: u64::from(a.id),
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
                            "下达拆除该独立木梯指令",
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
                    let c = world
                        .citizens
                        .iter()
                        .find(|c| c.id == id)
                        .expect("选中居民应存在");
                    if c.golem.is_some() {
                        if c.owner != owner { return; }
                        let clicked = command(ui, tex, "stonehearth/data/commands/undeploy_golem/undeploy_golem.png",
                            "收起魔像（U），将魔像和携带的物品留在原地");
                        if clicked || (!ctx.wants_keyboard_input() && *tool == ToolMode::Select
                            && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::U))) {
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
                    if c.owner == owner && !world.is_child(c) && !c.is_incapacitated() && command(ui, tex, "stonehearth/ui/game/images/job.png", "变更职业") {
                        state.promotion_citizen_id = Some(id);
                        state.promotion_selected_job = c.pending_promotion().unwrap_or(c.job);
                        state.promotion_error = None;
                        state.promotion_stamp_anim = None;
                        actions.play_prom_scroll_open = true;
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
                            "打开工坊",
                        )
                    {
                        state.open_workshop(c.job, None);
                        actions.opened_menu = true;
                    }
                    if command(
                        ui,
                        tex,
                        "stonehearth/ui/game/start_menu/images/citizens.png",
                        "居民名册",
                    ) {
                        state.show_citizens_panel = true;
                        actions.play_jobs_open = true;
                    }
                    if let Some(tip) = care::rescue_command(c, owner)
                        && command(ui, tex, "stonehearth/data/commands/rescue/rescue.png", tip)
                    {
                        actions.player_commands.push(sh_sim::PlayerCommand::SetRescue {
                            citizen_id: id, requested: !c.rescue_requested,
                        });
                        actions.small_click = true;
                        actions.clicked_ui = true;
                    }
                }
                SelectedTarget::HarvestNode(id) => {
                    let node = world.harvest_node(id).expect("选中采集目标应存在");
                    if node.harvest_owner == Some(owner) {
                        let tip = if node.clear_permanently && world.buildings.iter().any(|site|
                            site.phase == sh_sim::ConstructionPhase::Clearing && site.clear_nodes.contains(&id)) {
                            "取消清障，依赖这里的工地将暂停。恢复施工可重新派工。"
                        } else if node.transplant_target().is_some() { "取消移栽及目标蓝图" }
                        else if node.uproot { "取消收起整株" }
                        else if node.clear_permanently { "取消清除" } else { "取消采集" };
                        if command(
                            ui,
                            tex,
                            "stonehearth/data/commands/cancel_marker/cancel_marker.png",
                            tip,
                        ) {
                            actions.cancel_harvest_node = Some(id);
                        }
                    } else if node.harvest_owner.is_none() {
                        if node.can_harvest(&world.resources)
                            && command(ui, tex, "stonehearth/ui/game/start_menu/images/harvest.png", "采集") {
                            actions.request_harvest_node = Some(id);
                        }
                        if let Some(item) = world.movable_plant(owner, id)
                            && command(ui, tex, "stonehearth/data/commands/move_item/move_item.png",
                                "移栽到指定空地。采空的植株会等再生后再移动。") {
                            state.activate_tool(tool, ToolMode::MovePlant(id));
                            state.selected_furniture_uri = Some(world.resources.get(item).uri.clone());
                            state.selected_furniture_source = None;
                            state.placement_rot_steps = ((node.yaw / std::f32::consts::FRAC_PI_2).round() as i32).rem_euclid(4);
                            actions.clear_selection = true;
                            actions.clicked_ui = true;
                        }
                        if node.transplant_item(&world.resources, world.biome, owner).is_some()
                            && command(ui, tex, "stonehearth/data/commands/undeploy_item/undeploy_item.png",
                                "收起整株，供工坊领用或重新栽种。采空时等待再生，不另收果实和种子。") {
                            actions.uproot_plant = Some(id);
                        }
                    }
                    if node.can_clear(owner) && !node.clear_permanently && !node.uproot
                        && (command(ui, tex, "stonehearth/data/commands/destroy_item/destroy_item.png",
                            "永久清除（Delete）。工人到场后清理，此处不再生。")
                            || (*tool == ToolMode::Select && !ctx.wants_keyboard_input()
                                && ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Delete)))) {
                        actions.player_commands.push(sh_sim::PlayerCommand::ClearHarvestNode { node_id: id });
                        actions.small_click = true;
                        actions.clicked_ui = true;
                    }
                }
                SelectedTarget::Building(id) => {
                    let Some(b) = world.buildings.iter().find(|b| b.id == id && b.owner == owner) else { return; };
                    let is_designing = b.phase == sh_sim::ConstructionPhase::Designing;
                    if !b.unreachable_cells.is_empty() && !state.revising_site(id)
                        && command(ui, tex, "stonehearth/ui/game/modes/build_mode/building_designer_3/fixture_list/images/search_icon.png",
                            &state.custom_build.issue_tip(world, b)) {
                        state.custom_build.focus_issue(b, actions);
                    }
                    if b.phase == sh_sim::ConstructionPhase::Demolishing { return; }
                    let is_done = b.phase == sh_sim::ConstructionPhase::Completed;
                    if is_designing && b.design.is_some() && (state.site_edit.is_none() || state.revising_site(id)) {
                        let resume = state.revising_site(id);
                        if command(ui, tex, "stonehearth/ui/game/modes/build_mode/building_designer_3/tool_palette/images/pointer.png",
                            if resume { "返回改图" } else { "编辑蓝图，调整房间、屋顶或配件" }) {
                            actions.site_edit = Some(crate::ui_build::SiteEditAction::Open(id));
                        }
                        if resume { return; }
                    }
                    if is_designing
                        && command(
                            ui,
                            tex,
                            "stonehearth/ui/game/start_menu/images/build.png",
                            "检查蓝图并开始建造。自动下单可在游戏设置中调整。",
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
                            if b.phase == sh_sim::ConstructionPhase::Paused { "恢复该建筑施工" } else { "暂停该建筑施工" },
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
                            "上帝模式：立即瞬间竣工此建筑",
                        )
                    {
                        actions.dev_actions.push(sh_sim::DevAction::FinishSingleBuilding(id));
                        actions.clicked_ui = true;
                    }
                    if command(
                        ui,
                        tex,
                        "stonehearth/data/commands/destroy_item/destroy_item.png",
                        if is_designing { "取消蓝图" } else { "拆除建筑" },
                    ) {
                        state.build_confirmation = Some(crate::ui_build_designer::BuildConfirmation::Remove(id));
                    }
                }
                SelectedTarget::CampProp(id) => {
                    if let Some(prop) = world.props.iter().find(|p| p.id == id && p.owner == owner) {
                        for (left, icon, tip) in [
                            (true, "stonehearth/ui/shell/mods/images/left_arrow.png", "原地向左旋转 90°"),
                            (false, "stonehearth/ui/shell/mods/images/right_arrow.png", "原地向右旋转 90°"),
                        ] {
                            if command(ui, tex, icon, tip) {
                                actions.player_commands.push(sh_sim::PlayerCommand::RotateCampProp { id, left });
                                actions.clicked_ui = true;
                            }
                        }
                        let tip = if prop.kind == sh_sim::PropKind::CampStandard && prop.pos == world.player_camp(owner) {
                            "搬迁营旗，城镇中心会随主旗移动"
                        } else { "搬迁这件营地设施，选好位置和朝向后左键确认" };
                        if command(ui, tex, "stonehearth/data/commands/move_item/move_item.png", tip) {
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
                                &format!("打开{}的「{}」配方，制作后自动送到这里", recipe.job.localized_label(), recipe.name))
                        {
                            state.activate_tool(tool, ToolMode::Select);
                            state.open_workshop(recipe.job, Some(recipe.id.clone()));
                            actions.opened_menu = true;
                            actions.clicked_ui = true;
                            actions.clear_selection = true;
                        }
                        if let Some(t) = world.placed_tonic(owner, f) {
                            let def = world.resources.get(t.item);
                            let tip = format!("使用一瓶{}\n{}", def.display_name, tonics::description(world.resources.tonics(), t));
                            if command(ui, tex, "stonehearth/data/commands/use_consumable/use_consumable.png", &tip) {
                                actions.player_commands.push(sh_sim::PlayerCommand::UseTownTonic {
                                    item_key: def.key.clone(), source: sh_sim::TonicSource::Placed(id),
                                });
                                actions.clicked_ui = true;
                            }
                        }
                        if f.treasure.is_some() {
                            if world.can_open_loot(owner, f)
                                && command(ui, tex, "stonehearth/data/commands/open_loot/open_loot.png", "打开并领取宝藏") {
                                actions.player_commands.push(sh_sim::PlayerCommand::OpenLoot { id });
                                actions.clicked_ui = true;
                                actions.clear_selection = true;
                            }
                            return;
                        }

                        if let Some(icon) = world.travel_stall_icon(owner, f)
                            && command(ui, tex, icon, "再出发 · 组建远征队") {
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
                            let (icon, tip) = if cancel { (&nursery.cancel_icon, "取消等待产蛋") }
                                else { (&nursery.start_icon, "安排一名氏族工来产蛋") };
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
                                    "召唤泰坦。风暴结束前无法搬动这件装置。")
                                {
                                    actions.player_commands.push(sh_sim::PlayerCommand::SummonTitan { furniture_id: id });
                                    actions.clicked_ui = true;
                                }
                            } else if f.uri == sh_sim::campaigns_titan::SLAYER
                                && world.campaigns.titan.owner == Some(owner) {
                                let ready = world.town(owner).story.titan.ready();
                                let tip = if ready { "发射巨弩" } else { "巨弩正在蓄能，充满后才能发射" };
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
                            let tip = if t.market { format!("{} · 约 {:.1} 小时后收摊", t.shop_name, t.remaining_hours) }
                                else { format!("与{}交易", t.shop_name) };
                            if command(ui, tex, "stonehearth/data/commands/trigger_trader_encounter/trigger_trader_encounter.png", &tip) {
                                state.active_shop_trader_id = Some(t.id);
                                actions.clicked_ui = true;
                            }
                        } else if f.built && f.owner == owner && f.is_market_stall() && !world.managed_stall(f) {
                            let open = world.trader_calls_open(owner);
                            let ready = open && f.stall_cooldown_hours <= 0.0 && world.weather != sh_sim::WeatherKind::Titanstorm;
                            let tip = if world.weather == sh_sim::WeatherKind::Titanstorm { "泰坦风暴期间暂停商旅".to_owned() }
                                else if !open { "商路开通后可呼叫商队".to_owned() }
                                else if ready { format!("呼叫商队，使用后冷却 {} 小时", world.resources.shop_rules().call_cooldown_hours) }
                                else { format!("还需等待 {:.1} 小时", f.stall_cooldown_hours) };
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
                                if f.locked { "解锁房门" } else { "锁上房门" },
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
                                "查看床位用途，按姓名或职业指派居民",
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
                                if f.for_travelers { "取消旅人床位（改回居民使用）" } else { "设为旅人专用床位，吸引旅人过夜" },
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
                                &format!("打开{}工坊制作面板", wjob.localized_label()),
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
                                    sh_sim::building::LampMode::WhenDark => "自动照明，入夜或天气昏暗时点亮（点击切常亮）",
                                    sh_sim::building::LampMode::AlwaysOn => "灯具模式：全天常亮（点击切关闭）",
                                    _ => "灯具模式：手动关闭（点击切自动）",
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
                            && command(ui, tex, "stonehearth/data/commands/move_item/move_item.png", "搬迁家具，工人会把原件送到新位置")
                        {
                            state.activate_tool(tool, ToolMode::MoveFurniture(id));
                            state.selected_furniture_uri = Some(f.uri.clone());
                            state.selected_furniture_source = None;
                            state.placement_rot_steps = ((f.yaw / std::f32::consts::FRAC_PI_2).round() as i32).rem_euclid(4);
                            actions.clear_selection = true;
                            actions.clicked_ui = true;
                        }
                        if world.can_undeploy(owner, f)
                            && command(
                                ui,
                                tex,
                                "stonehearth/data/commands/undeploy_item/undeploy_item.png",
                                if f.should_restock { "取消收起，保留家具和原位置" }
                                else if f.storage.is_some() { "收起箱柜，居民取走时会把内容物放在原地" }
                                else { "让居民收起家具并搬回仓库，保留品质和制作者" },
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
                    }
                    if command(
                        ui,
                        tex,
                        "stonehearth/data/commands/destroy_item/destroy_item.png",
                        if world.furniture.iter().any(|f| f.id == id && !f.built) { "取消安装或搬迁" } else { "移除家具" },
                    ) {
                        actions.remove_furniture = Some(id);
                    }
                }
                SelectedTarget::MiningZone(id) => {
                    if let Some(zone) = world.mining_zones.iter().find(|z| z.id == id) {
                        let (icon, hint) = if zone.paused {
                            ("stonehearth/ui/game/citizens/images/resume.png", "恢复采掘")
                        } else {
                            ("stonehearth/ui/game/show_workshop/images/pause_button.png", "暂停采掘并撤回工人")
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
                        "取消并移除该矿区",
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
                        "编辑小队成员（增删战斗小队编制）",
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
                            "定位视角到当前已插下的战术旗帜",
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
            .default_size(Vec2::new(236.0, 44.0))
            .constrain_to(bar_transform.inverse() * screen)
            .movable(false)
            .sense(Sense::click());
        ctx.set_transform_layer(bar.layer(), bar_transform);
        bar.show(ctx, |ui| {
                let (bar_r, _) = ui.allocate_exact_size(Vec2::new(236.0, 44.0), Sense::hover());
                let btns: [(&str, &str, u8); 4] = [
                    ("stonehearth/ui/game/unit_frame/images/cancel_order.png", "取消个人指令后重新领取有效队令。撤旗只取消小队指令", 0),
                    ("stonehearth/ui/game/unit_frame/images/defend_location.png", "驻守地点或护卫居民。选中个人时只向本人下令", 1),
                    ("stonehearth/ui/game/unit_frame/images/attack_entity_or_place.png", "右键锁定敌人或建筑，Shift + 右键建筑清剿整营。点此按钮后可左键指定目标或向地点进攻", 2),
                    ("stonehearth/ui/game/unit_frame/images/move_to_icon.png", "忽略沿途敌人，队员到达各自的集结位置后恢复自由行动", 3),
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
                            0 => {
                                actions.player_commands.push(sh_sim::PlayerCommand::SetPartyOrder {
                                    party_idx: pidx,
                                    citizen_id: state.ordering_citizen,
                                    target_id: None,
                                    order_kind: 0,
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
                //第 5 键：小队彩盾图标（选中居民时点选所属小队，已选小队时打开编组窗口）
                let shield_r = Rect::from_min_size(bar_r.min + egui::vec2(4.0 * 45.0 + 4.0, 0.0), Vec2::new(40.0, 44.0));
                let p_icon = format!("stonehearth/ui/game/start_menu/images/party_{}.png", pidx + 1);
                if let Some(t) = tex.get_or_load_icon(ctx, assets, &p_icon) {
                    skin::icon(ui, &t, shield_r, Color32::WHITE);
                }
                let p_tip = format!("{}（点击打开小队编组管理）", party.name);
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
