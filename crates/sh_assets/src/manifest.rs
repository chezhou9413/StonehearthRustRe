use crate::i18n::{self as lang, ExpectText as _};
use std::collections::{HashMap, HashSet};
use std::borrow::Cow;

use serde::Deserialize;
use serde_json::Value;

use crate::error::{AssetError, Result};
use crate::mod_manager::PackageVersion;
use crate::vfs::ModVfs;

mod effect;

//单个资源包或模组的清单信息。
#[derive(Debug, Clone)]
pub struct ModSummary {
    pub namespace: String,
    pub display_name: String,
    pub version: PackageVersion,
    pub is_core: bool,
    pub is_smod: bool,
    pub alias_count: usize,
    pub mixinto_count: usize,
    pub override_count: usize,
    pub native: Option<crate::native::NativeManifest>,
    pub event_rules: Option<String>,
    pub component_defs: Option<String>,
    pub need_defs: Option<String>,
    pub water_defs: Option<String>,
    pub fixture_defs: Option<String>,
    pub activity_defs: Option<String>,
    pub title_defs: Option<String>,
    pub animal_defs: Option<String>,
    pub fuel_defs: Option<String>,
    pub biome_defs: Option<String>,
    pub race_defs: Option<String>,
    pub kingdom_defs: Option<String>,
    pub map_options: Option<String>,
    pub combat_defs: Option<String>,
    pub mechanical_defs: Option<String>,
    pub encounter_defs: Option<String>,
    pub celebration_defs: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawManifest {
    native: Option<crate::native::NativeManifest>,
    info: Option<RawManifestInfo>,
    #[serde(default)]
    aliases: HashMap<String, String>,
    #[serde(default)]
    mixintos: HashMap<String, Value>,
    #[serde(default)]
    overrides: HashMap<String, String>,
    event_rules: Option<String>,
    component_defs: Option<String>,
    need_defs: Option<String>,
    water_defs: Option<String>,
    fixture_defs: Option<String>,
    activity_defs: Option<String>,
    title_defs: Option<String>,
    animal_defs: Option<String>,
    fuel_defs: Option<String>,
    biome_defs: Option<String>,
    race_defs: Option<String>,
    kingdom_defs: Option<String>,
    map_options: Option<String>,
    combat_defs: Option<String>,
    mechanical_defs: Option<String>,
    encounter_defs: Option<String>,
    celebration_defs: Option<String>,
}

#[derive(Debug, Deserialize)]
struct RawManifestInfo {
    name: Option<String>,
    namespace: Option<String>,
    version: Option<PackageVersion>,
}

// Mod 注册表：处理 URI 别名寻址、overrides 覆盖以及 mixins/mixintos 深度合并
pub struct ModRegistry {
    summaries: Vec<ModSummary>,
    namespaces: HashSet<String>,
    aliases: HashMap<String, String>,
    overrides: HashMap<String, String>,
    mixintos: HashMap<String, Vec<String>>,
    definition_patches: std::collections::BTreeMap<String, Vec<Value>>,
}

impl ModRegistry {
    // 遍历已挂载的 Mod 执行两阶段清单解析（先收齐别名与命名空间，再规范化 overrides 与 mixintos）
    pub(crate) fn build(vfs: &ModVfs, progress: &mut crate::loading::Progress) -> Result<Self> {
        let mut reg = Self {
            summaries: Vec::new(),
            namespaces: HashSet::new(),
            aliases: HashMap::new(),
            overrides: HashMap::new(),
            mixintos: HashMap::new(),
            definition_patches: std::collections::BTreeMap::new(),
        };
        for mounted in vfs.mounted_packs() {
            reg.namespaces.insert(mounted.namespace.to_ascii_lowercase());
        }

        let mut raw_overrides: Vec<(String, String, String)> = Vec::new();
        let mut raw_mixintos: Vec<(String, String, Vec<String>)> = Vec::new();

        for (i, mounted) in vfs.mounted_packs().iter().enumerate() {
            progress.stage(18 + (8 * i / vfs.mounted_packs().len()) as u8, lang::trf("assets.manifest.parsing_list", &[format_args!("{}", mounted.namespace)]));
            let manifest_path = format!("{}/manifest.json", mounted.namespace);
            let raw_text = mounted.read_rel_string("manifest.json")?;

            let manifest: RawManifest =
                serde_json::from_str(&raw_text).map_err(|source| AssetError::Json {
                    uri: manifest_path.clone(),
                    source,
                })?;

            let ns = manifest
                .info
                .as_ref()
                .and_then(|i| i.namespace.clone())
                .unwrap_or_else(|| mounted.namespace.clone())
                .to_ascii_lowercase();
            reg.namespaces.insert(ns.clone());
            let display_name = manifest
                .info
                .as_ref()
                .and_then(|i| i.name.clone())
                .unwrap_or_else(|| ns.clone());
            let version = manifest.info.and_then(|i| i.version).unwrap_or(PackageVersion::Number(1));

            for (alias_key, target) in &manifest.aliases {
                let full_alias = format!("{ns}:{alias_key}");
                let resolved = resolve_manifest_ref(&ns, target, &reg.namespaces);
                reg.aliases.insert(full_alias, resolved);
            }

            for (src, dst) in &manifest.overrides {
                raw_overrides.push((ns.clone(), src.clone(), dst.clone()));
            }

            for (target, patch_val) in &manifest.mixintos {
                let mut patches = Vec::new();
                collect_string_refs(patch_val, &mut patches);
                raw_mixintos.push((ns.clone(), target.clone(), patches));
            }

            if !reg.summaries.iter().any(|s| s.namespace == ns && s.is_core == mounted.is_core) {
                reg.summaries.push(ModSummary {
                    native: manifest.native,
                    combat_defs: manifest.combat_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    mechanical_defs: manifest.mechanical_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    encounter_defs: manifest.encounter_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    celebration_defs: manifest.celebration_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    component_defs: manifest.component_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    need_defs: manifest.need_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    water_defs: manifest.water_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    fixture_defs: manifest.fixture_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    activity_defs: manifest.activity_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    title_defs: manifest.title_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    animal_defs: manifest.animal_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    fuel_defs: manifest.fuel_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    race_defs: manifest.race_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    kingdom_defs: manifest.kingdom_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    biome_defs: manifest.biome_defs.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    map_options: manifest.map_options.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    event_rules: manifest.event_rules.map(|path| resolve_file_expr_ns(&ns, "", &path, &reg.namespaces)),
                    namespace: ns,
                    display_name,
                    version,
                    is_core: mounted.is_core,
                    is_smod: mounted.is_smod,
                    alias_count: manifest.aliases.len(),
                    mixinto_count: manifest.mixintos.len(),
                    override_count: manifest.overrides.len(),
                });
            }
        }

        //别名收齐后再展开覆盖和合并路径，同时保留原始别名键。
        for (ns, src, dst) in raw_overrides {
            let src_ref = resolve_manifest_ref(&ns, &src, &reg.namespaces);
            let dst_ref = resolve_manifest_ref(&ns, &dst, &reg.namespaces);
            let dst_norm = reg.expand_alias_to_path(&ns, &dst_ref);
            let src_norm = reg.expand_alias_to_path(&ns, &src_ref);
            reg.overrides.insert(src_norm.clone(), dst_norm.clone());
            if src_ref != src_norm {
                reg.overrides.insert(src_ref, dst_norm);
            }
        }

        for (ns, target, patches) in raw_mixintos {
            let tgt_ref = resolve_manifest_ref(&ns, &target, &reg.namespaces);
            let tgt_norm = reg.expand_alias_to_path(&ns, &tgt_ref);
            let mut resolved_patches = Vec::with_capacity(patches.len());
            for p in patches {
                let pr = resolve_manifest_ref(&ns, &p, &reg.namespaces);
                let pn = reg.expand_alias_to_path(&ns, &pr);
                if !resolved_patches.contains(&pn) {
                    resolved_patches.push(pn);
                }
            }
            let bucket = reg.mixintos.entry(tgt_norm.clone()).or_default();
            for rp in &resolved_patches {
                if !bucket.contains(rp) {
                    bucket.push(rp.clone());
                }
            }
            if tgt_ref != tgt_norm {
                let alias_bucket = reg.mixintos.entry(tgt_ref).or_default();
                for rp in resolved_patches {
                    if !alias_bucket.contains(&rp) {
                        alias_bucket.push(rp);
                    }
                }
            }
        }

        Ok(reg)
    }

    fn expand_alias_to_path(&self, ns: &str, raw: &str) -> String {
        let mut cur = raw.to_string();
        for _ in 0..8 {
            if let Some(target) = self.aliases.get(&cur) {
                cur = target.clone();
            } else {
                break;
            }
        }
        if cur.starts_with("file(") || cur.starts_with('/') {
            resolve_file_expr_ns(ns, "", &cur, &self.namespaces)
        } else if cur.contains(':') {
            cur
        } else {
            normalize_vfs_path(&cur)
        }
    }

    //只在加载时汇总核心定义和原生扩展补丁，避免在联机握手和模拟期间重新读盘。
    pub(crate) fn definition_stamp(&self, vfs: &ModVfs, resources: &crate::defs::ResourceCatalog,
        building: &crate::gameplay::BuildingRules, brushes: &crate::building_template::BrushCatalog,
        crops: &crate::defs::CropCatalog) -> Result<u64> {
        let items = self.load_merged_json(vfs, "sh_core:resources")?;
        let vanilla = resources.vanilla.as_ref().expect_text("assets.manifest.line_definition_digest_generated_after");
        let materials = &vanilla.construction.rules;
        //只比较会影响选货、报价和成交的定义，不把商店的本地化文字计入摘要。
        let mut shops: Vec<_> = vanilla.monsters_gm.shops.iter().map(|s|
            (s.campaign.as_str(), s.key.as_str(), s.shopkeeper_level, s.shopkeeper_gold, &s.entries)).collect();
        shops.sort_unstable_by_key(|s| (s.0, s.1));
        let trade_items: Vec<_> = resources.items.iter().map(|def| {
            let m = &def.meta;
            (&def.uri, m.net_worth_gold, m.has_gold_value, m.counts_toward_net_worth, m.appeal, &m.raw_category,
                m.variable_quality, m.shop_buyable, m.shop_sellable,
                m.player_market_stall, m.stockpile_mask, &m.input_filters, m.storage.as_ref().map(|s|
                    (s.public, s.sale_storage, s.capacity, s.is_input_bin, s.is_output_box, s.single_filter)))
        }).collect();
        let fixtures: Vec<_> = resources.items.iter().filter_map(|def| {
            let f = def.meta.furniture.as_ref()?;
            (f.is_bed || f.is_chair || f.safety_point || f.is_window || f.placeable_on_windows || f.build_on_site).then_some((
                &def.uri, f.build_on_site, f.is_bed, f.is_chair, f.safety_point, f.mount_offset.to_array(), &f.mounted_qb,
                f.bed_score, f.sleeping_cover, f.shelter_threshold, f.footprint.to_array(), f.is_window, f.placeable_on_windows,
                f.portal_cut.map(|(lo, hi)| (lo.to_array(), hi.to_array()))))
        }).collect();
        let lamps: Vec<_> = resources.items.iter().filter_map(|def| {
            let lamp = def.meta.lamp.as_ref()?;
            Some((&def.uri, lamp.is_firepit, &lamp.light_policy, lamp.light_origin.to_array(), lamp.light_radius))
        }).collect();
        let pets: Vec<_> = resources.items.iter().filter_map(|def| {
            let pet = def.meta.pet.as_ref()?;
            Some((&def.uri, &pet.profile))
        }).collect();
        let equipment: Vec<_> = resources.items.iter().filter_map(|def| {
            let e = def.meta.equipment.as_ref()?;
            Some((&def.uri, &e.slot, (&e.roles, &e.equipment_types), e.ilevel, e.required_job_level, (e.no_drop, e.destroy_on_drop),
                (e.bonuses, e.recovery, e.blocks_offhand, e.blocks_helmet, e.seasonal_values, &e.melee, &e.defenses, &e.rebuke), &e.equip_effect,
                e.military_score, e.healing, e.projectile, e.base_damage, e.base_armor, e.range))
        }).collect();
        let medicines: Vec<_> = resources.items.iter().filter_map(|def| {
            Some((&def.uri, def.meta.consumable_heal.as_ref()?))
        }).collect();
        let servings: Vec<_> = resources.items.iter().filter_map(|def| {
            let f = def.meta.food.as_ref()?;
            Some((&def.uri, def.meta.material_mask.0, f.diet.0, f.servings, f.stacks_per_serving, f.quality_tier, &f.serving_qb,
                f.satisfaction, f.chair_satisfaction, f.effect_loops, &f.serving_effect))
        }).collect();
        let decay: Vec<_> = resources.items.iter().filter_map(|def| Some((&def.uri, def.meta.decay.as_deref()?))).collect();
        let biomes: Vec<_> = vanilla.ecology.biomes.iter().map(|b| (
            &resources.biomes[b.biome.slot as usize].id, &resources.biomes[b.biome.slot as usize].cavern,
            &resources.biomes[b.biome.slot as usize].archipelago, &resources.biomes[b.biome.slot as usize].mount,
            b.biome, b.default_starting_season as u8,
            b.decay_multiplier, b.growth_duration_multiplier, &b.weather, &b.mining_loot_by_kind,
            b.seasons.each_ref().map(|s| (s.start_day, &s.forecast)),
        )).collect();
        //按固定群系和季节顺序写入生长倍率，避免散列表顺序产生无关差异。
        let harvests: Vec<_> = crops.items.iter().map(|crop| {
            let speeds: Vec<_> = resources.biomes.iter().map(|b|
                crate::palette::Season::ALL.map(|season| crop.growth_rate_in_biome(b.kind, season))).collect();
            (&crop.uri, crop.drop_resource, crop.level_requirement, crop.stage_duration, crop.mature_stage(),
                crop.rot_stage, crop.field_worth, crop.field_appeal, speeds, &crop.harvest_loot, &crop.renewal,
                (crop.pollinatable, &crop.giant, crop.mature_models.len(), crop.stacks_per_harvest, crop.post_harvest_stage))
        }).collect();
        let initial = vanilla.ecology.kingdoms.each_ref().map(|kingdom| &kingdom.initial_crops);
        let doors: Vec<_> = resources.items.iter().filter_map(|def| {
            let door = def.meta.furniture.as_ref()?.door.as_ref()?;
            Some((&def.uri, door.lockable, door.durability))
        }).collect();
        let gizmos: Vec<_> = resources.items.iter()
            .filter_map(|def| Some((&def.uri, def.meta.siege_gizmo.as_ref()?))).collect();
        let wards: Vec<_> = resources.items.iter()
            .filter_map(|def| Some((&def.uri, def.meta.titan_ward.as_ref()?))).collect();
        let golems: Vec<_> = resources.ids().filter_map(|id| {
            let def = resources.get(id);
            Some((&def.uri, def.meta.golem?))
        }).collect();
        let stones: Vec<_> = resources.items.iter().filter_map(|def| {
            let meta = &def.meta;
            Some((&def.uri, meta.summon_stone, meta.geomancy.as_ref()?, meta.terrain_shape.as_deref()))
        }).collect();
        //职业树和各动作的经验奖励独立排序，避免两端散列表顺序影响校验。
        let promotions = vanilla.jobs.by_kingdom.each_ref().map(|jobs| {
            let mut rows: Vec<_> = jobs.iter().map(|(alias, job)| (alias, job.display_order,
                &job.parent_job, job.parent_level_requirement, &job.talisman_uri, job.talisman_resource,
                job.max_level, job.no_levels, job.recipe_list_path.is_some(), job.task_groups.0, job.benefits.as_ref(),
                (&job.roles, &job.equipment_roles, job.default_stance, &job.military_gear, job.military_abilities, &job.melee, job.panic),
                job.xp_rewards.iter().collect::<std::collections::BTreeMap<_, _>>())).collect();
            rows.sort_unstable_by(|a, b| a.0.cmp(b.0));
            rows
        });
        let world = &vanilla.landmarks;
        let markers: Vec<_> = world.entities.iter().collect();
        let mut terrain_tags: Vec<_> = world.terrain_tags.iter().collect();
        terrain_tags.sort_unstable_by_key(|(rgb, _)| *rgb);
        let scenery = (&world.categories, &world.entries, world.ore_density, &world.ores,
            &world.minerals, terrain_tags, &resources.mechanical);
        //物资包的名称和插图允许随客户端语言变化，只校验键、实物和金额。
        let starts: Vec<_> = vanilla.ecology.kingdoms.iter().zip(&vanilla.ecology.loadouts_by_kingdom)
            .map(|(k, packs)| (&k.kingdom_uri, k, packs))
            .chain(vanilla.kingdoms.iter().filter_map(|k| {
                Some((&k.id, &vanilla.ecology.kingdoms[k.base as usize], k.loadouts.as_ref()?))
            }))
            .map(|(id, kingdom, packs)| {
                let content: Vec<_> = packs.iter().map(|pack| (&pack.key, pack.items.iter()
                    .map(|item| (item.resource, item.amount, item.gold)).collect::<Vec<_>>())).collect();
                //按固定猎物编号校验顺序和等级，名称与图标由各端的本地资源决定。
                let trapping = kingdom.trapping_options.each_ref().map(|option| (option.ordinal, option.level));
                (id, kingdom.starting_talisman, kingdom.starting_resource, content, &kingdom.pet_names,
                    trapping, kingdom.hostile_to_animals)
            }).collect();
        //怪物表使用散列索引，按模板标识排序后再纳入联机校验。
        let mut enemy_moves: Vec<_> = vanilla.monsters_gm.monsters.values().map(|d| (&d.key, (
            &d.moves, &d.muscle, &d.max_health, &d.exp_reward, d.armor, d.armor_multiplier, d.target_armor,
            d.scale, d.menace, &d.military, &d.courage, d.speed, &d.loot_drops, &d.difficulty,
        ))).collect();
        enemy_moves.sort_unstable_by_key(|(key, _)| *key);
        let c = &vanilla.constants;
        let hauling = (&resources.hauling, c.restock_novel_max, c.restock_plentiful_min, c.restock_path_length,
            c.restock_max_extra, c.restock_failed_delay_mins, c.backpack_capacity);
        let bytes = serde_json::to_vec(&(&items, (hauling, &resources.harvesting, &resources.farming,
            (&resources.herding, &resources.animal_work, &vanilla.constants.animal_care, &vanilla.animal_products,
                &vanilla.ecology.pasture_animals, pets),
            (&resources.careers, &vanilla.promotion, &vanilla.geomancer_cast, &c.hydrology, &resources.water, &resources.fixtures, &resources.habitats, &resources.activities, &resources.titles),
            (&c.healing, &c.battle, &c.melee, (enemy_moves, &vanilla.monsters_gm.raids, &vanilla.raid_parties, &vanilla.tentacles,
                &resources.creatures.spawns, resources.creatures.spawn_chance), &c.cleric_spell, equipment, medicines, &c.archery, &c.engineer, gizmos, doors, wards),
            &vanilla.constants.experience,
            (&vanilla.constants.shop, &vanilla.caravans, shops, trade_items, &resources.encounters),
            &vanilla.labor, &vanilla.tonics, (&crops.scoring, &crops.underfarm, &crops.layouts, &crops.pollinators, &crops.fertilizers, &crops.planters), harvests, initial),
            building, (materials, &resources.fuels), brushes.simulation_data(),
            &vanilla.constants.construction, (&vanilla.constants.workshop, &vanilla.constants.mood, &vanilla.constants.social,
                vanilla.traits_thoughts.simulation_data()), vanilla.recipes.simulation_data(),
            (&resources.settlement_events, &resources.components, &resources.needs, &resources.abilities.skills, &resources.abilities.statuses,
                &resources.abilities.training, &resources.abilities.tastes, &resources.abilities.by_food, resources.native.stamp, crate::native::source::BUILD), &self.definition_patches, golems, stones, markers,
            (scenery, &world.flora, &world.saplings, &vanilla.landscape_entities, &vanilla.vegetation, &vanilla.terrain, &resources.map_options, &vanilla.kingdoms, &vanilla.races),
            (&vanilla.treasure, (&vanilla.town_trials, &vanilla.town_bonuses, &vanilla.celebrations), &vanilla.embark, starts, (promotions, &vanilla.jobs.weaknesses),
                (&vanilla.constants.meals, &vanilla.meal_thoughts), servings, decay, biomes, &vanilla.constants.sleep, fixtures, &vanilla.firepit, lamps,
                (&vanilla.tribute, &vanilla.crypt, &vanilla.hestia, &vanilla.visits), &vanilla.orc_war, &vanilla.amberstone)))
            .map_err(|err| AssetError::Definition(lang::trf("assets.manifest.unable_generate_online_definition_summary", &[format_args!("{err}")])))?;
        //使用固定的 FNV-1a 算法，只用于发现两端数据差异。
        Ok(bytes.into_iter().fold(0xcbf29ce484222325_u64, |hash, byte|
            (hash ^ u64::from(byte)).wrapping_mul(0x100000001b3)))
    }

    //按加载顺序列出已启用的内容包。
    pub fn summaries(&self) -> &[ModSummary] {
        &self.summaries
    }

    pub fn aliases_iter(&self) -> impl Iterator<Item = (&str, &str)> {
        self.aliases.iter().map(|(k, v)| (k.as_str(), v.as_str()))
    }

    //将别名或相对、绝对文件引用解析为挂载资源路径。
    pub fn resolve_uri(&self, uri: &str, base_vfs_path: &str) -> Result<String> {
        let mut cur = uri.to_string();
        for _ in 0..8 {
            if let Some(target) = self.aliases.get(&cur) {
                cur = target.clone();
            } else {
                break;
            }
        }
        let resolved = if cur.starts_with("file(") || cur.starts_with('/') {
            let ns = base_vfs_path.split('/').next().filter(|s| !s.is_empty()).unwrap_or("stonehearth");
            resolve_file_expr_ns(ns, base_vfs_path, &cur, &self.namespaces)
        } else if cur.contains(':') {
            //内容包可以直接为未登记的别名指定文件，未解析的引用仍按缺失处理。
            let target = self.override_path(&cur);
            if !target.contains(':') {
                return Ok(target.to_owned());
            }
            return Err(AssetError::NotFound(lang::trf("assets.manifest.unknown_alias_uri", &[format_args!("{uri}")])));
        } else {
            normalize_vfs_path(&cur)
        };

        Ok(self.apply_overrides(resolved))
    }

    //直接查找媒体文件时也应用启用模组的覆盖链，不复制路径。
    pub(crate) fn override_path<'a>(&'a self, mut path: &'a str) -> &'a str {
        for _ in 0..8 {
            let Some(next) = self.overrides.get(path) else { break };
            path = next;
        }
        path
    }

    //目录别名和显式文件共用一套路径映射，只有发生替换才创建新字符串。
    fn apply_overrides(&self, resolved: String) -> String {
        let path = self.override_path(&resolved);
        if path == resolved { resolved } else { path.to_owned() }
    }

    //加载完成后转为强类型定义，错误中保留作者使用的标识。
    pub fn definition<T: serde::de::DeserializeOwned>(&self, vfs: &ModVfs, uri: &str) -> Result<T> {
        serde_json::from_value(self.load_merged_json(vfs, uri)?)
            .map_err(|source| AssetError::Json { uri: uri.to_owned(), source })
    }

    //定义原生扩展按实际文件登记修改。后续无论从别名还是路径访问都能看到已合并的结果。
    pub fn patch_definition(&mut self, vfs: &ModVfs, script: &str, target: &str, mut patch: Value) -> Result<()> {
        let path = self.resolve_uri(target, "")?;
        let file = self.entity_json_path_in(vfs, &path).into_owned();
        if !patch.is_object() || !self.load_merged_json(vfs, target)?.is_object() {
            return Err(AssetError::Definition(lang::trf("assets.manifest.edit_time_requires_json_objects", &[format_args!("{script}"), format_args!("{target}")])));
        }
        let ns = script.split('/').next().unwrap();
        expand_relative_file_refs(&mut patch, ns, script, &self.namespaces);
        self.definition_patches.entry(file).or_default().push(patch);
        Ok(())
    }

    //加载 JSON 并自动合并静态补丁与加载期原生扩展补丁。
    pub fn load_merged_json(&self, vfs: &ModVfs, uri: &str) -> Result<Value> {
        self.load_merged_json_inner(vfs, uri, "", 0, None)
    }

    //需要声明顺序的色板同时取回参与合并的源文档，普通定义不保留源文本。
    pub(crate) fn load_json_sources(&self, vfs: &ModVfs, uri: &str, sources: &mut Vec<(String, String)>) -> Result<Value> {
        self.load_merged_json_inner(vfs, uri, "", 0, Some(sources))
    }

    //依次合并父定义、当前文件、外部补丁和原生扩展补丁。
    fn load_merged_json_inner(
        &self,
        vfs: &ModVfs,
        uri: &str,
        base_vfs_path: &str,
        depth: usize,
        mut sources: Option<&mut Vec<(String, String)>>,
    ) -> Result<Value> {
        if depth > 16 {
            return Err(AssetError::NotFound(lang::trf("assets.manifest.mixin_recursively_too_deep", &[format_args!("{uri}")])));
        }

        let resolved = self.resolve_uri(uri, base_vfs_path)?;
        let vfs_path = self.entity_json_path_in(vfs, &resolved);
        let mut raw_text = vfs.read_string(&vfs_path)?;
        let doc_ns = vfs_path.split('/').next().unwrap_or("stonehearth");
        if matches!(doc_ns, "stonehearth" | "rayyas_children" | "northern_alliance") {
            normalize_game_commas(&mut raw_text);
        }
        let mut doc: Value = if doc_ns == "stonehearth" && vfs_path.contains("/effects/")
            && raw_text.matches("\"sound\"").nth(1).is_some() {
            effect::parse(&raw_text)
        } else {
            serde_json::from_str(&raw_text)
        }.map_err(|source| AssetError::Json { uri: vfs_path.to_string(), source })?;
        //合并前先展开本文件的相对引用，防止跨包继承时丢失命名空间。
        expand_relative_file_refs(&mut doc, doc_ns, &vfs_path, &self.namespaces);

        // 先应用 mixins（基类），再用当前文档覆盖
        if let Some(mixins_val) = doc.as_object_mut().and_then(|o| o.remove("mixins")) {
            let mut mixin_refs = Vec::new();
            collect_string_refs(&mixins_val, &mut mixin_refs);
            let mut merged_base = Value::Object(serde_json::Map::new());
            for mixin_uri in mixin_refs {
                let parent = self.load_merged_json_inner(vfs, &mixin_uri, &vfs_path, depth + 1, sources.as_deref_mut())?;
                merge_json(&mut merged_base, parent);
            }
            merge_json(&mut merged_base, doc);
            doc = merged_base;
        }

        if let Some(files) = sources.as_deref_mut() { files.push((vfs_path.to_string(), raw_text)); }
        //按原标识与解析路径应用外部模组补丁，避免同一补丁重复合并。
        let mut applied_patches: Vec<&str> = Vec::new();
        let target_keys = [
            Some(uri),
            (resolved != uri).then_some(resolved.as_str()),
            (vfs_path.as_ref() != resolved && vfs_path.as_ref() != uri).then_some(vfs_path.as_ref()),
        ];
        for key in target_keys.into_iter().flatten() {
            if let Some(patches) = self.mixintos.get(key) {
                for patch_path in patches {
                    if applied_patches.contains(&patch_path.as_str()) {
                        continue;
                    }
                    applied_patches.push(patch_path);
                    let patch_doc =
                        self.load_merged_json_inner(vfs, patch_path, &vfs_path, depth + 1, sources.as_deref_mut())?;
                    merge_json(&mut doc, patch_doc);
                }
            }
        }

        if let Some(patches) = self.definition_patches.get(vfs_path.as_ref()) {
            for patch in patches { merge_json(&mut doc, patch.clone()); }
        }
        Ok(doc)
    }

    // 优先查 VFS 实际文件是否存在，不存在时才按目录别名展开同名 JSON
    pub fn entity_json_path_in<'a>(&self, vfs: &ModVfs, resolved: &'a str) -> Cow<'a, str> {
        if vfs.contains_file(resolved) {
            return Cow::Borrowed(resolved);
        }
        let leaf = resolved.rsplit('/').next().unwrap_or(resolved);
        let candidate = self.apply_overrides(format!("{resolved}/{leaf}.json"));
        if vfs.contains_file(&candidate) {
            return Cow::Owned(candidate);
        }
        self.entity_json_path(resolved)
    }

    //把目录别名展开到同名 JSON，并继续应用指向该文件的 Mod 覆盖。
    pub fn entity_json_path<'a>(&self, resolved: &'a str) -> Cow<'a,str> {
        let leaf = resolved.rsplit('/').next().unwrap_or(resolved);
        if leaf.contains('.') { return Cow::Borrowed(resolved); }
        Cow::Owned(self.apply_overrides(format!("{resolved}/{leaf}.json")))
    }
}

//部分职业定义允许尾逗号。仅替换字符串外、值与闭合括号之间的逗号，保留报错行列。
fn normalize_game_commas(text: &mut String) {
    let mut quoted = false;
    let mut previous = None;
    let mut comma = None;
    let mut i = 0;
    while let Some(&ch) = text.as_bytes().get(i) {
        if quoted {
            match ch {
                b'\\' => i += 1,
                b'"' => quoted = false,
                _ => {}
            }
        } else if !ch.is_ascii_whitespace() {
            if matches!(ch, b']' | b'}') && let Some(pos) = comma {
                text.replace_range(pos..=pos, " ");
            }
            quoted = ch == b'"';
            comma = (ch == b',' && !matches!(previous, None | Some(b'[' | b'{' | b',' | b':'))).then_some(i);
            previous = Some(ch);
        }
        i += 1;
    }
}

//将清单里的文件引用解析到所属命名空间。
fn resolve_manifest_ref(ns: &str, raw: &str, namespaces: &HashSet<String>) -> String {
    let trimmed = raw.trim();
    if trimmed.contains(':') && !trimmed.starts_with('/') && !trimmed.starts_with("file(") {
        return trimmed.to_string();
    }
    // 支持跨包无前导斜杠路径（如 "stonehearth/data/defs/resources.json"）
    if !trimmed.starts_with('/') && !trimmed.starts_with("file(")
        && let Some((first, _)) = trimmed.split_once('/')
        && is_known_namespace(first, namespaces)
    {
        return normalize_vfs_path(trimmed);
    }
    resolve_file_expr_ns(ns, "", trimmed, namespaces)
}

fn is_known_namespace(first: &str, namespaces: &HashSet<String>) -> bool {
    matches!(first, "stonehearth" | "radiant" | "rayyas_children" | "northern_alliance")
        || namespaces.contains(first)
        || namespaces.contains(&first.to_ascii_lowercase())
}

// 递归将 JSON 值中全部相对 file(...) 引用规范化为带前导 / 的绝对 VFS 路径
fn expand_relative_file_refs(val: &mut Value, ns: &str, base_vfs_path: &str, namespaces: &HashSet<String>) {
    match val {
        Value::String(s) => {
            if s.starts_with("file(") && s.ends_with(')') {
                let abs = resolve_file_expr_ns(ns, base_vfs_path, s, namespaces);
                *s = format!("/{abs}");
            }
        }
        Value::Array(arr) => {
            for item in arr {
                expand_relative_file_refs(item, ns, base_vfs_path, namespaces);
            }
        }
        Value::Object(map) => {
            for v in map.values_mut() {
                expand_relative_file_refs(v, ns, base_vfs_path, namespaces);
            }
        }
        _ => {}
    }
}

fn collect_string_refs(val: &Value, out: &mut Vec<String>) {
    match val {
        Value::String(s) => out.push(s.clone()),
        Value::Array(arr) => {
            for item in arr {
                if let Value::String(s) = item {
                    out.push(s.clone());
                }
            }
        }
        _ => {}
    }
}

pub fn resolve_file_expr_ns(
    namespace: &str,
    base_vfs_path: &str,
    expr: &str,
    namespaces: &HashSet<String>,
) -> String {
    let inner = expr
        .strip_prefix("file(")
        .and_then(|s| s.strip_suffix(')'))
        .unwrap_or(expr)
        .trim();

    if let Some(abs) = inner.strip_prefix('/') {
        // 如果以已挂载命名空间开头直接规范化，否则视为当前 namespace 根路径
        if abs.starts_with(&format!("{namespace}/")) {
            return normalize_vfs_path(abs);
        }
        if abs.contains('/') {
            let first = abs.split('/').next().unwrap_or("");
            if is_known_namespace(first, namespaces) {
                return normalize_vfs_path(abs);
            }
        }
        return normalize_vfs_path(&format!("{namespace}/{abs}"));
    }

    let base_dir = if let Some((dir, _)) = base_vfs_path.rsplit_once('/') {
        dir.to_string()
    } else {
        namespace.to_string()
    };
    normalize_vfs_path(&format!("{base_dir}/{inner}"))
}

//解析虚拟路径中的 `.` 和 `..`。
pub fn normalize_vfs_path(path: &str) -> String {
    let replaced = path.replace('\\', "/");
    let mut parts: Vec<&str> = Vec::new();
    for seg in replaced.split('/') {
        match seg {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            s => parts.push(s),
        }
    }
    parts.join("/")
}

//递归合并对象并追加数组，按 mixintypes 处理删除和覆盖。
pub fn merge_json(base: &mut Value, overlay: Value) {
    match (base, overlay) {
        (Value::Object(base_map), Value::Object(mut overlay_map)) => {
            let mixintypes = overlay_map
                .remove("mixintypes")
                .and_then(|v| if let Value::Object(m) = v { Some(m) } else { None });

            if let Some(ref mt) = mixintypes {
                for (k, mode_val) in mt {
                    if mode_val.as_str() == Some("remove") {
                        base_map.remove(k);
                        overlay_map.remove(k);
                    }
                }
            }

            for (k, v) in overlay_map {
                let mode = mixintypes
                    .as_ref()
                    .and_then(|mt| mt.get(&k))
                    .and_then(|m| m.as_str());
                if mode == Some("override") {
                    base_map.insert(k, v);
                    continue;
                }
                match base_map.get_mut(&k) {
                    Some(existing) => merge_json(existing, v),
                    None => {
                        base_map.insert(k, v);
                    }
                }
            }
        }
        (Value::Array(base_arr), Value::Array(overlay_arr)) => {
            base_arr.extend(overlay_arr);
        }
        (base_slot, overlay_val) => {
            *base_slot = overlay_val;
        }
    }
}
