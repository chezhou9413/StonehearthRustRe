use sh_assets::i18n::{self as lang, ExpectText as _};
use glam::{IVec3, Vec3};
use serde::{Deserialize, Serialize};
use sh_assets::defs::ResourceId;
use sh_assets::vanilla::treasure::{LootTable, Reward};

use crate::campaigns::CampKind;
use crate::ecology::BulletinKind;
use crate::storage::ItemQuality;
use crate::{GameWorld, PlacedFurniture, SimEvent};

//无主的场景宝藏归开启者，营地宝箱随所属事件保留原先的财富档位。
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub enum TreasureSource {
    World,
    Camp { id: u32, kind: CampKind, threshold: u32 },
}

impl CampKind {
    //只连接有宝箱部件或战后开箱事件的营地。
    fn treasure_key(self) -> Option<&'static str> {
        use sh_assets::vanilla::orc_war::Tier;
        match self {
            Self::GoblinRaidCamp => Some("goblin_raid"),
            Self::GoblinWolfOutpost => Some("goblin_scouts"),
            Self::KoboldOutpost | Self::Khan(Tier::Green) => Some("kobold_outpost"),
            Self::Khan(Tier::Blue) => Some("orc_blue"),
            Self::Khan(Tier::Red) => Some("orc_red"),
            Self::Khan(Tier::Purple) => Some("orc_purple"),
            Self::OrcWarchiefFortress | Self::Khan(Tier::Warchief) => Some("orc_warchief"),
            Self::UndeadCrypt => Some("undead_crypt"),
            Self::Wild(sh_assets::vanilla::raids::wild::Kind::Chest) => Some("zombie_chest"),
            _ => None,
        }
    }
}

//同一物品的不同品质分行显示，等待玩家领取期间不再抽取。
pub type Gift = (String, usize, ItemQuality);

//货币直接记账，实物保留重复条目以便分别搬运。
#[derive(Default)]
struct Loot {
    gold: u32,
    items: Vec<(ResourceId, ItemQuality)>,
}

impl GameWorld {
    //自然生成也要给整个模型留出空间，避免把箱子埋在斜坡或储物区内。
    pub(crate) fn treasure_fits(&self, rid: ResourceId, cell: IVec3, yaw: f32) -> bool {
        let Some(spec) = &self.resources.get(rid).meta.furniture else { return false };
        let angle = yaw.to_degrees().round() as i32;
        self.terrain.is_dry_ground(cell.x, cell.z)
            && self.installation_cell_allowed(rid, cell, yaw, None, None)
            && spec.fixture_support(angle, IVec3::Y).all(|d| {
                let p = cell + d;
                !self.stockpile_lookup.contains_key(&p) && !self.is_plot_blocked_by_obstacle(p)
            })
    }

    //优先使用原部件偏移，地形不允许时按距离向外找落点。
    pub(crate) fn spawn_camp_treasure(&mut self, owner: u8, kind: CampKind, id: u32, center: [f32; 3], worth: u32, cleared: bool) {
        let Some(key) = kind.treasure_key() else { return };
        let Some(data) = self.resources.vanilla.clone() else { return };
        let Some(camp) = data.treasure.camps.get(key) else { return };
        let kingdom = &data.ecology.kingdoms[self.player_kingdom(owner) as usize].kingdom_uri;
        if camp.on_clear != cleared || camp.kingdom.as_ref().is_some_and(|k| k != kingdom) { return; }
        let Some((&threshold, tier)) = camp.tiers.range(..=worth).next_back() else { return };
        let rid = self.resources.find(&tier.uri).expect_text("sim.treasure.checked_camp_treasure_box_when");
        let [dx, dz] = camp.offset;
        let anchor = Vec3::from_array(center).floor().as_ivec3() + IVec3::new(dx, 0, dz);
        let yaw = (camp.rotation as f32).to_radians();
        for radius in 0..=camp.radius {
            for offset in self.placement_cells(anchor, radius, radius) {
                let Some(y) = self.terrain.surface_y(offset.x, offset.z) else { continue };
                let cell = offset.with_y(y + 1);
                if !self.treasure_fits(rid, cell, yaw) { continue; }
                let blocks = self.resources.get(rid).meta.furniture.as_ref().is_some_and(|s| s.blocks_walk);
                self.dev_instant_place_furniture(owner, tier.uri.clone(), cell, yaw, blocks);
                let chest = self.furniture.last_mut().unwrap();
                chest.treasure = Some(TreasureSource::Camp { id, kind, threshold });
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                return;
            }
        }
        log::warn!("{}", lang::trf("sim.treasure.s_empty_area_nearby_treasure", &[format_args!("{}", kind.label()), format_args!("{id}")]));
    }

    //战斗结算后给所属城镇一个可定位的开箱提示，已有宝箱不重复生成。
    pub(crate) fn reveal_camp_treasure(&mut self, camp: u32) {
        let Some(chest) = self.furniture.iter().find(|f|
            matches!(f.treasure, Some(TreasureSource::Camp { id, .. }) if id == camp)) else { return };
        let (owner, pos) = (chest.owner, chest.pos);
        let message = if matches!(chest.treasure, Some(TreasureSource::Camp { kind: CampKind::Khan(_), .. })) {
            lang::tr("sim.treasure.challenge_completed_treasure_box_now")
        } else { lang::tr("sim.treasure.camp_cleared_go_marked_location") };
        self.loot_notice(owner, pos, lang::tr("sim.treasure.found_treasure_box").into(), message.into());
    }

    //客户端和房主共用同一套开箱条件，重复命令找不到已取走的箱子。
    pub fn can_open_loot(&self, owner: u8, f: &PlacedFurniture) -> bool {
        f.built && match f.treasure {
            Some(TreasureSource::World) => self.terrain_explored_for(owner, f.pos),
            Some(TreasureSource::Camp { id, kind: CampKind::Khan(_), .. }) => {
                let story = &self.town(owner).story;
                f.owner == owner && story.khan.camp != Some(id) && !story.gm.guarding_camp(id)
            }
            Some(TreasureSource::Camp { id, .. }) => f.owner == owner && !self.enemy_camps.iter().any(|c| c.id == id),
            None => false,
        }
    }

    //物品和箱子的所有权确定后再取走实体，避免两名玩家各领一份。
    pub(crate) fn open_loot(&mut self, owner: u8, id: u32) {
        let Some(index) = self.furniture.iter().position(|f| f.id == id && self.can_open_loot(owner, f)) else { return };
        let chest = &self.furniture[index];
        let Some(data) = self.resources.vanilla.clone() else { return };
        let Some(object) = data.treasure.objects.get(&chest.uri) else { return };
        let table = match chest.treasure {
            Some(TreasureSource::Camp { kind, threshold, .. }) => {
                let Some(tier) = kind.treasure_key().and_then(|k| data.treasure.camps.get(k))
                    .and_then(|c| c.tiers.get(&threshold)).filter(|t| t.uri == chest.uri) else {
                    log::error!("{}", lang::trf("sim.treasure.treasure_box_we_t_find", &[format_args!("{id}"), format_args!("{threshold}")]));
                    return;
                };
                tier.drops.as_ref().unwrap_or(&object.drops)
            }
            _ => &object.drops,
        };
        let chest = self.remove_furniture_raw(index);
        let (count, gold) = self.scatter_loot(owner, chest.cell, table, true);
        if object.destruction_effect {
            self.events.push(SimEvent::ObjectDestroyed { pos: chest.pos });
        } else {
            self.events.push(SimEvent::ItemPickedUp { pos: chest.pos });
        }
        self.ledger.mark_dirty();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
        let message = match (count, gold) {
            (0, 0) => lang::tr("sim.treasure.s_empty").to_owned(),
            (0, gold) => lang::trf("sim.treasure.gold_recorded", &[format_args!("{gold}")]),
            (_, 0) => lang::trf("sim.treasure.found_items_marked_removal", &[format_args!("{count}")]),
            (_, gold) => lang::trf("sim.treasure.gold_recorded_others_items_removed", &[format_args!("{gold}"), format_args!("{count}")]),
        };
        let rid = self.resources.find(&chest.uri).expect_text("sim.treasure.treasure_items_were_checked_loading");
        let title = lang::trf("sim.treasure.opened", &[format_args!("{}", self.resources.get(rid).display_name)]);
        self.loot_notice(owner, chest.pos, title, message);
    }

    //剧情物资和远征队战利品按各自归属落在战斗现场。
    pub(crate) fn drop_campaign_loot(&mut self, owner: u8, table: &LootTable, pos: Vec3) {
        self.drop_loot_table(owner, pos.floor().as_ivec3(), table);
        self.ledger.mark_dirty();
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }

    //采集、宝箱和任务按同一规则抽取，金币直接归城镇，实物由各自的场景安排落点。
    pub(crate) fn draw_owned_loot(&mut self, owner: u8, origin: IVec3, table: &LootTable) -> (Vec<(ResourceId, ItemQuality)>, u32) {
        let mut loot = Loot::default();
        self.roll_loot(table, &mut loot, Some((owner, origin)));
        if loot.gold > 0 { self.set_player_gold(owner, self.shop_gold(owner).saturating_add(loot.gold)); }
        (loot.items, loot.gold)
    }

    //地标和开箱战利品沿用拾取流程。实体编号从一开始，零表示没有所属营地。
    pub(crate) fn place_unclaimed_loot(&mut self, kind: ResourceId, cell: IVec3, quality: ItemQuality) -> usize {
        let item = crate::storage::CarriedItem::fresh(self, kind, quality);
        let index = crate::scheduler::place_ground_item(self, item, cell, None, None);
        self.dropped_items[index].camp_loot = Some(crate::resources::CampLoot {
            camp: 0, lootable: true, stolen_from: None,
        });
        index
    }

    //剧情和作物附产物在掉落时已有归属。
    pub(crate) fn drop_loot_table(&mut self, owner: u8, origin: IVec3, table: &LootTable) -> (usize, u32) {
        self.scatter_loot(owner, origin, table, false)
    }

    //开箱时只标记拾取，工人拿到实物前不能从远处领料。
    fn scatter_loot(&mut self, owner: u8, origin: IVec3, table: &LootTable, unclaimed: bool) -> (usize, u32) {
        let (items, gold) = self.draw_owned_loot(owner, origin, table);
        let count = items.len();
        let [min, max] = self.resources.vanilla.as_ref().unwrap().treasure.scatter;
        for (item, quality) in items {
            let cell = self.placement_cells(origin, min, max).find(|p| {
                self.terrain.is_walkable(p.x, p.y, p.z) && self.terrain.get(p.x, p.y, p.z).is_air()
                    && !self.stockpile_lookup.contains_key(p) && !self.is_plot_blocked_by_obstacle(*p)
                    && !self.dropped_items.iter().any(|d| d.cell == *p)
            }).unwrap_or(origin);
            let index = if unclaimed { self.place_unclaimed_loot(item, cell, quality) }
                else { crate::scheduler::place_owned_resource(self, item, cell, quality, Some(owner)) };
            self.dropped_items[index].loot_requested_by = Some(owner);
            if self.resources.get(item).meta.equipment.is_some() { self.equipment_dirty = true; }
        }
        if unclaimed && count != 0 { self.request_hauling(owner); }
        (count, gold)
    }

    //创造物品栏自定义怪物掉落：按 (物品编号, 品级, 数量) 逐件散落到击杀点附近。
    pub(crate) fn drop_dev_drops(&mut self, owner: u8, origin: IVec3, drops: &[(u16, u8, u16)]) {
        let Some(vanilla) = self.resources.vanilla.as_ref() else { return };
        let [min, max] = vanilla.treasure.scatter;
        let mut any = false;
        for &(kind_idx, quality_u8, count) in drops {
            if kind_idx as usize >= self.resources.items.len() { continue; }
            let item = ResourceId(kind_idx);
            let quality = ItemQuality::from_u8(quality_u8);
            for _ in 0..count.clamp(1, 99) {
                let cell = self.placement_cells(origin, min, max).find(|p| {
                    self.terrain.is_walkable(p.x, p.y, p.z) && self.terrain.get(p.x, p.y, p.z).is_air()
                        && !self.stockpile_lookup.contains_key(p) && !self.is_plot_blocked_by_obstacle(*p)
                        && !self.dropped_items.iter().any(|d| d.cell == *p)
                }).unwrap_or(origin);
                let index = crate::scheduler::place_owned_resource(self, item, cell, quality, Some(owner));
                self.dropped_items[index].loot_requested_by = Some(owner);
                if self.resources.get(item).meta.equipment.is_some() { self.equipment_dirty = true; }
                any = true;
            }
        }
        if any {
            self.ledger.mark_dirty();
            self.rev_world_state = self.rev_world_state.wrapping_add(1);
        }
    }

    //只有领取奖励的城镇收到提示。
    fn loot_notice(&mut self, owner: u8, pos: Vec3, title: String, message: String) {
        self.push_bulletin(BulletinKind::Info, title, message, None, Vec::new());
        self.bulletins[0].recipient = Some(owner);
        self.bulletins[0].focus_pos = Some(pos.to_array());
    }

    //先独立抽取各组和嵌套包，再以稳定物品标识合并来信中的同类奖励。
    pub(crate) fn draw_town_gift(&mut self, table: &LootTable, gold: u32) -> (Vec<Gift>, u32) {
        let mut loot = Loot { gold, items: Vec::new() };
        self.roll_loot(table, &mut loot, None);
        let mut gifts = std::collections::BTreeMap::new();
        for (item, quality) in loot.items {
            *gifts.entry((self.resources.get(item).uri.clone(), quality)).or_default() += 1usize;
        }
        let mut gifts: Vec<_> = gifts.into_iter().map(|((key, quality), count)| (key, count, quality)).collect();
        if loot.gold > 0 {
            let currency = &self.resources.vanilla.as_ref().unwrap().treasure.currency;
            gifts.push((currency.clone(), loot.gold as usize, ItemQuality::Normal));
        }
        (gifts, loot.gold)
    }

    //按包含上限的区间抽取，常数不消耗随机数。
    pub(crate) fn loot_count(&mut self, [min, max]: [u32; 2]) -> u32 {
        if min == max { return min; }
        min + ((u64::from(self.next_rand_u32()) * (u64::from(max - min) + 1)) >> 32) as u32
    }

    //先确定每项的数量，再按整组或有放回的加权抽样执行。嵌套奖励包独立抽取。
    fn roll_loot(&mut self, table: &LootTable, loot: &mut Loot, site: Option<(u8, IVec3)>) {
        for group in &table.0 {
            let draws = self.loot_count(group.rolls);
            //常规采矿的数量都是常数。只有区间数量需要提前抽取，以保持多次抽奖共享数量的顺序。
            let counts = (!group.fixed_counts).then(|| group.items.iter()
                .map(|item| self.loot_count(item.rolls)).collect::<Vec<_>>());
            for _ in 0..draws {
                let mut roll = if group.each { 0.0 } else { f64::from(self.next_rand_f32()) * group.total_weight };
                for (i, item) in group.items.iter().enumerate() {
                    if !group.each {
                        roll -= item.weight;
                        if roll >= 0.0 { continue; }
                    }
                    let count = counts.as_ref().map_or(item.rolls[0], |values| values[i]);
                    match &item.reward {
                        Reward::Empty => {}
                        Reward::Gold => loot.gold = loot.gold.saturating_add(count),
                        Reward::Item(rid) => for _ in 0..count {
                            let quality = item.quality.choose(|| self.next_rand_f32());
                            loot.items.push((*rid, ItemQuality::from_u8(quality)));
                        },
                        Reward::Bag(bag) => for _ in 0..count { self.roll_loot(bag, loot, site); },
                        Reward::Gathering(uri) => if let Some((owner, origin)) = site {
                            for _ in 0..count { self.drop_gathering_node(owner, origin, uri); }
                        },
                        Reward::Spawn(event) => if let Some((owner, origin)) = site {
                            for _ in 0..count { self.roll_encounter(owner, origin, event); }
                        },
                    }
                    if !group.each { break; }
                }
            }
        }
    }

    //战场、头像和特效使用相同的模型索引。
    pub fn hostile_model(&self, enemy: &crate::HostileUnit) -> &str {
        if let Some(model) = enemy.target_story(&self.towns).and_then(|t| t.gm.leader_model(enemy.id)) { return model; }
        if let Some(key) = enemy.template.as_deref()
            && let Some(models) = self.resources.vanilla.as_ref().and_then(|v| v.monsters_gm.spawn_models.get(key)) {
            return &models[enemy.id as usize % models.len()];
        }
        enemy.kind.qb_path_for_biome(self.biome)
    }

    //深层矿坑的遭遇概率更高，产量奖励不会复制遭遇。
    fn roll_encounter(&mut self, owner: u8, origin: IVec3, event: &sh_assets::vanilla::treasure::Encounter) {
        if self.game_mode == crate::GameModeKind::Peaceful { return; }
        let factors = self.resources.creatures.spawn_chance.unwrap_or([0.0, 1.0, 1.0]);
        let mut chance = event.multiplier.unwrap_or(factors[self.game_mode as usize]);
        if event.depth_bias {
            chance /= 1.0 + (origin.y.max(0) as f32 / 40.0).powi(3);
        }
        if self.next_rand_f32() < chance && let Some(cell) = self.encounter_site(owner, origin, &event.entity) {
            self.spawn_encounter(owner, cell, &event.entity, event.title.as_deref());
        }
    }

    //在现场附近寻找可站立的空格。矿工有时在开采头顶的岩层，需要同时检查下方。
    pub fn encounter_site(&self, owner: u8, origin: IVec3, entity: &str) -> Option<IVec3> {
        if self.game_mode == crate::GameModeKind::Peaceful || owner as usize >= self.towns.len() { return None; }
        self.resources.creatures.spawns.get(entity)?;
        (0..=2).flat_map(|r: i32| (-r..=r).flat_map(move |x| (-r..=r)
            .filter(move |z| x.abs().max(z.abs()) == r).map(move |z| origin + IVec3::new(x, 0, z))))
            .flat_map(|p| [0, -1, 1, -2, -3].map(|dy| p + IVec3::Y * dy))
            .find(|p| self.terrain.is_walkable(p.x, p.y, p.z) && !self.is_plot_blocked_by_obstacle(*p)
                && !self.citizens.iter().any(|c| c.cell_pos() == *p)
                && !self.hostiles.iter().any(|m| Vec3::from_array(m.pos).floor().as_ivec3() == *p))
    }

    //现场已由采集结算或原生回调选定，不消耗第二次随机数。
    pub fn spawn_encounter(&mut self, owner: u8, cell: IVec3, entity: &str, title: Option<&str>) {
        let kind = crate::campaigns_raids::formation::kind(self.resources.creatures.spawns[entity].role);
        let pos = cell.as_vec3() + Vec3::new(0.5, 0.0, 0.5);
        let score = if self.resources.vanilla.as_ref().unwrap().monsters_gm.monsters[entity].military.is_some() {
            self.town_military_strength(owner)
        } else {
            self.town(owner).scores.net_worth()
        };
        let mut enemy = self.make_hostile(kind, pos.to_array(), score, Some(entity.to_owned()));
        let name = self.resources.vanilla.as_ref().unwrap().monsters_gm.monsters[entity].display_name.clone();
        if let Some(title) = title { self.loot_notice(owner, pos, title.to_owned(), name.clone()); }
        enemy.custom_name = Some(name);
        enemy.target_town = Some(owner);
        self.hostiles.push(enemy);
        self.rev_world_state = self.rev_world_state.wrapping_add(1);
    }
}
