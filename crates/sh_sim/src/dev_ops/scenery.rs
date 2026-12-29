use super::*;

//创造物品栏「植物」分类：引擎全部可生长的地表植株（树、灌木、花草、作物、菌菇等）。
//key 供客户端选中后回传给刷植株指令，qb/scale 供 3D 预览按真实比例显示。
#[derive(Debug, Clone)]
pub struct DevPlantInfo {
    pub uri: String,
    pub key: String,
    pub name: String,
    pub qb: String,
    pub scale: f32,
    pub tree: bool,
    //创造栏植物二级分类：1 树木 / 2 花草灌木 / 3 瓜果作物 / 4 菌菇海藻 / 5 藤蔓牧草 / 6 蜂巢鸟窝。
    pub group: u8,
}

//汇总当前存档引擎能种出的全部地表植株，排除矿石石堆、水下鱼卵和纯任务图标的觅食点。
//按地址整段与真实产物出身分组，同一物种的种子、幼苗、成熟阶段归进同一小类，不被拆散。
pub fn dev_plant_catalog(resources: &sh_assets::defs::ResourceCatalog) -> Vec<DevPlantInfo> {
    struct Row {
        idx: usize,
        name: String,
        qb: String,
        scale: f32,
        tree: bool,
        uri: String,
        species: String,
        food: bool,
    }
    let mut rows: Vec<Row> = Vec::new();
    let Some(vanilla) = resources.vanilla.as_deref() else { return Vec::new() };
    let landmarks = &vanilla.landmarks;
    use sh_assets::palette::BiomeKind;
    for (idx, f) in landmarks.flora.iter().enumerate() {
        if idx > u16::MAX as usize { break; }
        if f.pickaxe { continue; }
        if landmarks.aquatic_roe.contains(&(idx as u16)) { continue; }
        if landmarks.foraging_spots.contains(&(idx as u16)) { continue; }
        let qb = [BiomeKind::TEMPERATE, BiomeKind::DESERT, BiomeKind::ARCTIC].into_iter()
            .flat_map(|b| Season::ALL.into_iter().map(move |s| (b, s)))
            .find_map(|(b, s)| f.node.appearance(b, s, false));
        let Some(qb) = qb else { continue };
        let uri = f.node.uri.to_ascii_lowercase();
        let species = f.node.uri.split(':').take(3).collect::<Vec<_>>().join(":").to_ascii_lowercase();
        let food = f.node.harvest.map(|id| {
            let d = resources.get(id);
            let raw = d.meta.raw_category.to_ascii_lowercase();
            matches!(raw.as_str(), "food" | "drink" | "cooking_ingredient" | "brewing_ingredient" | "food_prepared")
                || d.category == sh_assets::defs::ResourceCategory::Food
        }).unwrap_or(false);
        rows.push(Row {
            idx, name: f.node.name.clone(), qb: qb.to_string(), scale: f.scale,
            tree: f.tree, uri, species, food,
        });
    }
    // 结出食物/食材的物种（整株含种子、嫩芽各阶段）归入瓜果作物。
    let mut food_species = std::collections::BTreeSet::new();
    for r in &rows { if r.food { food_species.insert(r.species.clone()); } }
    let mut out = Vec::with_capacity(rows.len());
    for r in rows {
        let segs: Vec<&str> = r.uri.split(':').collect();
        let seg1 = segs.get(1).copied().unwrap_or("");
        let contains = |needle: &str| segs.iter().any(|s| s.contains(needle));
        let group = if matches!(seg1, "algae" | "fungi" | "beach")
            || contains("mushroom") || contains("cap_cluster")
        {
            4 // 菌菇海藻
        } else if matches!(seg1, "beehive" | "big_bird" | "duck" | "poyo") || contains("nest") {
            6 // 蜂巢鸟窝
        } else if matches!(seg1, "vines" | "terrain") {
            5 // 藤蔓牧草
        } else if seg1 == "trees" {
            1 // 树木
        } else if seg1 == "plants" && food_species.contains(&r.species) {
            3 // 瓜果作物
        } else {
            2 // 花草灌木
        };
        out.push(DevPlantInfo {
            uri: landmarks.flora[r.idx].node.uri.clone(),
            key: format!("plant:{}", r.idx),
            name: r.name,
            qb: r.qb,
            scale: r.scale,
            tree: r.tree,
            group,
        });
    }
    out
}

//创造物品栏「营地建筑」分类：可直接摆到地上的敌对营地建筑模型，尺寸和耐久沿用真实营地构件。
#[derive(Debug, Clone)]
pub struct DevCampPropInfo {
    pub key: String,
    pub name: String,
    pub qb: String,
    pub scale: f32,
    pub hp: f32,
}

//按模型文件名给营地建筑配中文名，真实营地里同名模型沿用相同称呼。
fn catalog_name(model: &str) -> String {
    let name = model.rsplit('/').next().unwrap_or(model).trim_end_matches(".qb");
    let key = format!("creative.{name}");
    lang::t_or(&key, &name.replace('_', " "))
}

//汇总可直接放置的敌对营地建筑：固定营地布局、前锋营地、墓穴、兽人各阶营地与野外火塘的模型去重。
pub fn dev_camp_prop_catalog(resources: &sh_assets::defs::ResourceCatalog) -> Vec<DevCampPropInfo> {
    let mut out: Vec<DevCampPropInfo> = Vec::new();
    let mut push = |qb: &str, name: &str, scale: f32, hp: f32| {
        if qb.is_empty() || out.iter().any(|i| i.qb == qb) { return; }
        out.push(DevCampPropInfo { key: format!("camp:{qb}"), name: name.to_owned(), qb: qb.to_owned(), scale, hp });
    };
    for kind in [CampKind::GoblinRaidCamp, CampKind::OgoInvasionCamp, CampKind::KoboldOutpost,
        CampKind::OrcWarchiefFortress, CampKind::ForestWildsLair, CampKind::TitanRift] {
        for p in kind.build_props() {
            let name = catalog_name(&p.qb_path);
            push(&p.qb_path, &name, p.scale, p.hp);
        }
    }
    if let Some(data) = resources.vanilla.as_deref() {
        let outpost = &data.tribute.aftermath.outpost;
        for piece in outpost.pieces() {
            let name = catalog_name(&piece.model);
            push(&piece.model, &name, piece.scale, piece.health);
        }
        for part in &data.crypt.parts {
            let name = catalog_name(&part.piece.model);
            push(&part.piece.model, &name, part.piece.scale, part.piece.health);
        }
        for camp in data.orc_war.camps.values() {
            for piece in &camp.props {
                let name = catalog_name(&piece.model);
                push(&piece.model, &name, piece.scale, piece.health);
            }
        }
        for site in data.raid_parties.wild.sites.values() {
            if let Some(piece) = &site.fire {
                let name = catalog_name(&piece.model);
                push(&piece.model, &name, piece.scale, piece.health);
            }
        }
    }
    out
}

//创造物品栏「彩蛋建筑」分类：地标画刷会把整座建筑/奇观直接刻进地形，占地尺寸沿用场景定义。
#[derive(Debug, Clone)]
pub struct DevLandmarkInfo {
    pub key: String,
    pub name: String,
    pub brush: String,
    pub mask: Option<String>,
    pub translation: glam::IVec3,
    pub width: i32,
    pub length: i32,
}




//纯空气/纯标记的空画刷摆下去什么都不会生成（例如丑小鸭地画这种洞穴图案），既没有缩略图也不该占列表。
fn landmark_brush_usable(resources: &sh_assets::defs::ResourceCatalog, brush: &str, mask: Option<&String>, translation: glam::IVec3) -> bool {
    let Some(data) = resources.vanilla.as_deref() else { return false };
    let effect = sh_assets::vanilla::geomancy::Geomancy::Landmark {
        brush: brush.to_owned(), mask: mask.cloned(), translation, scale: 1.0, rotation: 0,
    };
    match sh_assets::vanilla::geomancy::TerrainShape::compile(&effect, &data.landmarks) {
        Ok(shape) => shape.layers.iter().any(|l| l.tag != "null" && !l.cells.is_empty()) || !shape.markers.is_empty(),
        Err(e) => {
            log::debug!("[dev_landmark] 跳过无法解析的画刷 {brush}：{e}");
            false
        }
    }
}

pub fn dev_landmark_catalog(resources: &sh_assets::defs::ResourceCatalog) -> Vec<DevLandmarkInfo> {
    let mut out: Vec<DevLandmarkInfo> = Vec::new();
    let Some(data) = resources.vanilla.as_deref() else { return out };
    for spec in &data.landmarks.entries {
        let sh_assets::vanilla::landmarks::ScenarioKind::Brush { brush, mask, translation, .. } = &spec.kind else { continue };
        if brush.is_empty() || out.iter().any(|i| i.brush == *brush) { continue; }
        if !landmark_brush_usable(resources, brush, mask.as_ref(), *translation) { continue; }
        let mut name = catalog_name(brush);
        if out.iter().any(|i| i.name == name) {
            name = format!("{name}（{}×{}）", spec.size.x, spec.size.y);
        }
        out.push(DevLandmarkInfo {
            key: format!("landmark:{brush}"), name, brush: brush.clone(), mask: mask.clone(),
            translation: *translation, width: spec.size.x, length: spec.size.y,
        });
    }
    //龙族国王城堡由龙族访客自己画进地形，不在地标场景表里，这里单独补一条。
    out.sort_by(|a, b| a.key.cmp(&b.key));
    out
}

//开发者面板提交给模拟层的调试指令。
