use super::Inspector;
use sh_assets::vanilla::treasure::LootQuality;
use sh_sim::dev_ops::*;

//目录条目不保存临时生成的模型或兵种实例。
#[derive(Clone, Copy)]
pub(super) enum Entry<'a> {
    Monster(&'a MonsterEntry),
    Creature(usize, &'a DevCreatureInfo),
    Plant(usize, &'a DevPlantInfo),
    Prop(usize, &'a DevCampPropInfo),
    Landmark(usize, &'a DevLandmarkInfo),
}

impl<'a> Inspector<'a> {
    //空键按目录顺序枚举，保存到模组中的引用使用 URI。
    pub(super) fn catalog(&self, kind: &str, key: &str, nth: bool, n: i64) -> Option<Entry<'a>> {
        let w = self.world;
        let i = usize::try_from(n).ok()?;
        Some(match kind {
            "monster" => {
                let list = w.catalog_monsters();
                Entry::Monster(if nth { list.get(i)? } else { list.iter().find(|e| e.info.key == key)? })
            }
            "creature" | "fish" => {
                let list = w.catalog_creatures();
                let (index, e) = if nth && kind == "creature" { (i, list.get(i)?) } else {
                    let mut it = list.iter().enumerate().filter(|(_, d)| kind == "creature" || d.aquatic);
                    if nth { it.nth(i)? } else { it.find(|(_, d)| d.uri == key || d.key == key)? }
                };
                Entry::Creature(index, e)
            }
            "plant" => {
                let list = w.catalog_plants();
                let index = if nth { i } else { list.iter().position(|d| d.uri == key || d.key == key)? };
                Entry::Plant(index, list.get(index)?)
            }
            "camp_prop" => {
                let list = w.catalog_props();
                let index = if nth { i } else { list.iter().position(|d| d.key == key)? };
                Entry::Prop(index, list.get(index)?)
            }
            "landmark" => {
                let list = w.catalog_landmarks();
                let index = if nth { i } else { list.iter().position(|d| d.key == key)? };
                Entry::Landmark(index, list.get(index)?)
            }
            _ => return None,
        })
    }

    //动态战力按当前难度和财富求值，一个选中项只算一次。
    pub(super) fn catalog_field(&self, entry: Entry<'a>, key: &str, n: i64) -> Option<i64> {
        let w = self.world;
        let x10 = |v: f32| (v * 10.0).round() as i64;
        let ppm = |v: f64| (v * 1_000_000.0).round() as i64;
        let scale = |v: f32| (v * 10_000.0).round() as i64;
        Some(match entry {
            Entry::Monster(e) => match key {
                "index" => e.index as i64, "scale_x10000" => scale(e.info.scale),
                "drops" => e.drops.len() as i64,
                k if k.starts_with("drop_") => {
                    let drop = e.drops.get(usize::try_from(n).ok()?)?;
                    match k {
                        "drop_item" => drop.item.0.into(),
                        "drop_min" => drop.count[0].into(), "drop_max" => drop.count[1].into(),
                        "drop_chance_ppm" => ppm(drop.probability),
                        "drop_quality" => match drop.quality { LootQuality::Fixed(q) => q.into(), _ => 0 },
                        _ => {
                            let rank = k.strip_prefix("drop_quality_ppm/")?.parse::<u8>().ok()?;
                            if !(1..=4).contains(&rank) { return None; }
                            let p = match drop.quality {
                                LootQuality::Fixed(q) => if q == rank { 1.0 } else { 0.0 },
                                LootQuality::Chances(c) => {
                                    let i = usize::from(4 - rank);
                                    let left = (1.0 - c[..i].iter().sum::<f32>()).max(0.0);
                                    c.get(i).copied().unwrap_or(left).min(left)
                                }
                            };
                            ppm(p.into())
                        }
                    }
                }
                _ => {
                    let d = self.monster_stats.get_or_init(|| w.dev_monster_defaults_for(self.owner, e.index));
                    match key {
                        "max_hp" => d.hp.round() as i64, "attack_x10" => x10(d.power),
                        "armor_x10" => x10(d.armor), "menace_x10" => x10(d.menace),
                        "reward_x10" => x10(d.reward), "courage_x10" => x10(d.courage),
                        "armor_pierce_pct" => (d.pierce * 100.0).round() as i64,
                        _ => return None,
                    }
                }
            },
            Entry::Creature(i, d) => match key {
                "index" => i as i64, "group" => d.group.into(), "rank" => d.rank.into(),
                "scale_x10000" => scale(d.scale), "aquatic" => d.aquatic.into(), "can_attack" => d.attack.into(),
                _ if d.attack => {
                    let cfg = dev_creature_defaults(&w.resources, &d.key);
                    match key {
                        "max_hp" => cfg.hp.round() as i64, "attack_x10" => x10(cfg.power),
                        "armor_x10" => x10(cfg.armor), _ => return None,
                    }
                }
                _ => return None,
            },
            Entry::Plant(i, d) => match key {
                "index" => i as i64, "tree" => d.tree.into(), "group" => d.group.into(),
                "scale_x10000" => scale(d.scale), _ => return None,
            },
            Entry::Prop(i, d) => match key {
                "index" => i as i64, "max_hp" => d.hp.round() as i64, "scale_x10000" => scale(d.scale),
                _ => return None,
            },
            Entry::Landmark(i, d) => match key {
                "index" => i as i64, "width" => d.width.into(), "length" => d.length.into(),
                "offset_x" => d.translation.x.into(), "offset_y" => d.translation.y.into(),
                "offset_z" => d.translation.z.into(), _ => return None,
            }
        })
    }

    //在一行中同时返回显示资源和可直接提交给放置工具的引用。
    pub(super) fn catalog_text(&self, entry: Entry<'a>, key: &str) -> Option<&'a str> {
        let (id, uri, name, model, category) = match entry {
            Entry::Monster(e) => {
                if let Some(i) = key.strip_prefix("drop/") {
                    return Some(&self.world.resources.get(e.drops.get(i.parse::<usize>().ok()?)?.item).uri);
                }
                (&e.info.key, &e.info.key, &e.info.name, &e.info.qb, "monster")
            }
            Entry::Creature(_, d) => (&d.key, &d.uri, &d.name, &d.qb, if d.aquatic { "fish" } else { "creature" }),
            Entry::Plant(_, d) => (&d.key, &d.uri, &d.name, &d.qb, "plant"),
            Entry::Prop(_, d) => (&d.key, &d.key, &d.name, &d.qb, "camp_prop"),
            Entry::Landmark(_, d) => {
                if key == "mask" { return d.mask.as_deref(); }
                (&d.key, &d.key, &d.name, &d.brush, "landmark")
            }
        };
        Some(match key { "key" => id, "uri" => uri, "name" => name, "model" => model,
            "category" => category, _ => return None })
    }
}
