pub mod common;

use sh_assets::vanilla::{geomancy::{Geomancy, TerrainShape}, landmarks::ScenarioKind, treasure::Reward};
use sh_sim::{EmbarkConfig, GameWorld, VoxelMaterial};

//核对实际加载的地层、矿脉群系、画刷颜色和独立掉落组。
#[test]
#[ignore = "需要本机资源及 ACE 原生扩展"]
fn ace_minerals() {
    let db = common::ace_assets().unwrap();
    let world = GameWorld::menu_world(&EmbarkConfig::new(17, 2, &db.vanilla), db.resources.clone(), db.crops.clone());
    let vanilla = db.resources.vanilla.as_ref().unwrap();
    let catalog = &vanilla.landmarks;
    for (tag, biome, weight) in [("marble", "stonehearth:biome:arctic", 70.0),
        ("feldspar", "stonehearth:biome:desert", 90.0)] {
        let ore = catalog.ores.iter().find(|s| s.kind == tag).unwrap();
        assert_eq!(ore.biomes, [biome]);
        assert_eq!(ore.weight, weight);
        assert_eq!(ore.length, [12, 36]);
        assert_eq!(ore.count, [2, 3]);
    }
    for (tag, color, product, weight) in [
        ("marble", [219, 219, 219], "stonehearth_ace:resources:stone:marble_stone", 1.0),
        ("feldspar", [234, 172, 134], "stonehearth_ace:resources:stone:feldspar_stone", 5.0),
        ("meteor", [44, 45, 64], "stonehearth_ace:resources:starsteel:ore", 20.0),
    ] {
        let material = world.terrain_material(tag).unwrap();
        assert!(material.is_solid());
        assert_eq!(VoxelMaterial::from_u8(material as u8), material);
        assert_eq!(material.color_srgb(db.palette(world.biome, world.season)), color);
        assert!(world.ore_name(material).is_some());
        let id = db.resources.find(product).unwrap();
        for biome in &vanilla.ecology.biomes {
            let group = &biome.mining_loot_by_kind[tag].0[0];
            let item = group.items.iter().find(|item| matches!(&item.reward, Reward::Item(i) if *i == id)).unwrap();
            assert_eq!(item.weight, weight);
            if tag == "meteor" {
                for (roll, rank) in [(0.01, 4), (0.2, 3), (0.6, 2), (0.9, 1)] {
                    assert_eq!(item.quality.choose(|| roll), rank);
                }
            }
        }
    }
    //查到地层名称还不够，实际的泥土和岩层必须带有群系特产。
    for (biome, block, item, weight) in [
        ("stonehearth:biome:arctic", "dirt", "stone:slate_stone", 0.75),
        ("stonehearth:biome:arctic", "rock", "clay:shale_clay_mound", 3.0),
        ("stonehearth:biome:desert", "dirt", "bone:bone_skeleton", 0.1),
        ("stonehearth:biome:desert", "rock", "bone:bone_material", 1.0),
    ] {
        let data = vanilla.ecology.biomes.iter().find(|b| b.id == biome).unwrap();
        let id = db.resources.find(&format!("stonehearth_ace:resources:{item}")).unwrap();
        assert!(data.mining_loot_by_kind[block].0.iter().flat_map(|g| &g.items)
            .any(|i| matches!(&i.reward, Reward::Item(k) if *k == id) && i.weight == weight), "{biome} {block} {item}");
    }
    let mut sizes = Vec::new();
    for entry in &catalog.entries {
        let ScenarioKind::Brush { brush, mask, translation, .. } = &entry.kind else { continue };
        if !brush.ends_with("_meteor_iron.qb") { continue; }
        let shape = TerrainShape::compile(&Geomancy::Landmark {
            brush: brush.clone(), mask: mask.clone(), translation: *translation, scale: 1.0, rotation: 0,
        }, catalog).unwrap();
        assert!(shape.layers.iter().any(|layer| layer.tag == "meteor" && !layer.cells.is_empty()), "{brush}");
        sizes.push(entry.size.x);
    }
    sizes.sort_unstable();
    assert_eq!(sizes, [16, 32, 64, 128]);
}
