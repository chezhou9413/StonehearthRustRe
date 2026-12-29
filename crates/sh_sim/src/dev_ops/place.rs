use super::*;

impl GameWorld {
    //校验落点后放置植物、构件、地标和实物。
    pub(super) fn dev_place(&mut self, action: DevAction) -> Applied {
        let mut first = 0;
        match action {
            DevAction::SpawnPlant(ref key, count, cell, yaw) => {
                let n = (count as usize).clamp(1, 30);
                let Some(idx) = key.strip_prefix("plant:").and_then(|s| s.parse::<usize>().ok())
                    else { return Err(format!("植株代码无效：{key}")); };
                let Some(vanilla) = self.resources.vanilla.clone() else { return Err("缺少地表植被定义".into()) };
                let Some(flora) = vanilla.landmarks.flora.get(idx) else { return Err("植株编号越界".into()) };
                if idx > u16::MAX as usize { return Err("植株编号越界".into()) }
                let name = flora.node.name.clone();
                let scale = flora.scale;
                let kind = crate::HarvestKind::flora(idx as u16, flora, yaw);
                drop(vanilla);
                let base = cell.unwrap_or_else(|| {
                    let cx = self.camp_center.x.floor() as i32;
                    let cz = self.camp_center.z.floor() as i32;
                    let y = self.terrain.surface_y(cx, cz).unwrap_or(13) + 1;
                    glam::IVec3::new(cx, y, cz)
                });
                let mut planted = 0usize;
                'search: for r in 0..=4i32 {
                    for dz in -r..=r {
                        for dx in -r..=r {
                            if dx.abs().max(dz.abs()) != r { continue; }
                            for dy in [0, -1, 1] {
                                let p = base + glam::IVec3::new(dx, dy, dz);
                                if self.terrain.in_bounds(p.x, p.y, p.z)
                                    && self.terrain.is_walkable(p.x, p.y, p.z)
                                    && self.terrain.get(p.x, p.y, p.z).is_air()
                                    && self.harvest_footprint_free(kind, p)
                                {
                                    let id = self.insert_harvest_node(kind, p, yaw, scale);
                                    if planted == 0 { first = id; }
                                    planted += 1;
                                    if planted >= n { break 'search; }
                                    break;
                                }
                            }
                        }
                    }
                }
                if planted == 0 { return Err("附近找不到可以种植的空地".into()) }
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                self.ledger.mark_dirty();
                Ok((first, planted, format!("已种下 {planted} 株{name}")))
            }
            DevAction::SpawnCampProp(ref key, cell, yaw) => {
                let Some(info) = self.catalog_props().iter().find(|i| i.key == *key).cloned() else {
                    return Err(format!("找不到营地建筑：{key}"));
                };
                let base = cell.unwrap_or_else(|| {
                    let cx = self.camp_center.x.floor() as i32;
                    let cz = self.camp_center.z.floor() as i32;
                    let y = self.terrain.surface_y(cx, cz).unwrap_or(13) + 1;
                    glam::IVec3::new(cx, y, cz)
                });
                // 在指针所指格附近找一块地面上方的空气格，避免点到坡面/树冠时直接失败。
                let mut spot = None;
                'find: for r in 0..=4i32 {
                    for dz in -r..=r {
                        for dx in -r..=r {
                            if dx.abs().max(dz.abs()) != r { continue; }
                            for dy in [0, -1, 1] {
                                let p = base + glam::IVec3::new(dx, dy, dz);
                                if self.terrain.in_bounds(p.x, p.y, p.z)
                                    && self.terrain.is_walkable(p.x, p.y, p.z)
                                    && self.terrain.get(p.x, p.y, p.z).is_air()
                                    && self.terrain.surface_y(p.x, p.z).is_some_and(|sy| sy + 1 == p.y)
                                {
                                    spot = Some(p);
                                    break 'find;
                                }
                            }
                        }
                    }
                }
                let Some(cell) = spot else { return Err("附近找不到可以摆放营地建筑的空地".into()) };
                let id = self.alloc_entity_id();
                let center = [cell.x as f32 + 0.5, cell.y as f32, cell.z as f32 + 0.5];
                let name = info.name.clone();
                let hp = info.hp;
                self.campaigns.crypt_ruins.push(crate::campaigns::EnemyCamp {
                    id, owner: 0, kind: CampKind::PlacedScenery, name: name.clone(), center,
                    props: vec![crate::campaigns::CampProp {
                        qb_path: info.qb.clone(), offset: [0.0, 0.0, 0.0], yaw, scale: info.scale,
                        hp: info.hp, max_hp: info.hp,
                    }],
                    raid_timer: 0.0, raid_interval: 0.0, crypt: None, peaceful_truce: false,
                    reward_gold: 0, store_slots: Vec::new(), stolen_loot: Vec::new(),
                });
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                self.ledger.mark_dirty();
                Ok((id, 1, format!("已放置营地建筑：{name}（耐久 {hp:.0}，可选中查看，可派兵拆除）")))
            }
            DevAction::SpawnLandmark(ref key, cell, yaw) => {
                let Some(info) = self.catalog_landmarks().iter().find(|i| i.key == *key).cloned() else {
                    return Err(format!("找不到彩蛋地标：{key}"));
                };
                let Some(data) = self.resources.vanilla.as_deref() else {
                    return Err("缺少原版资源数据，放不了彩蛋地标".into());
                };
                let effect = sh_assets::vanilla::geomancy::Geomancy::Landmark {
                    brush: info.brush.clone(), mask: info.mask.clone(), translation: info.translation,
                    scale: 1.0, rotation: 0,
                };
                let shape = match sh_assets::vanilla::geomancy::TerrainShape::compile(&effect, &data.landmarks) {
                    Ok(shape) => shape,
                    Err(e) => return Err(format!("地标模型读取失败：{e}")),
                };
                let base = cell.unwrap_or_else(|| {
                    let cx = self.camp_center.x.floor() as i32;
                    let cz = self.camp_center.z.floor() as i32;
                    let y = self.terrain.surface_y(cx, cz).unwrap_or(13) + 1;
                    glam::IVec3::new(cx, y, cz)
                });
                //落点取指针所在竖列的地表上方第一格，地标以这一格为中心向四周铺开。
                let (bx, bz) = (base.x, base.z);
                let top = self.terrain.surface_y(bx, bz).map(|y| y + 1).unwrap_or(base.y);
                let origin = glam::IVec3::new(bx, top.max(1), bz);
                let angle = ((yaw / std::f32::consts::FRAC_PI_2).round() as i32 * 90).rem_euclid(360);
                let below = self.terrain.get(origin.x, origin.y - 1, origin.z);
                let total: usize = shape.layers.iter().map(|l| l.cells.len()).sum();
                let changed = self.cast_landmark(0, &shape, origin, angle, below);
                if !changed {
                    return Err(format!("这里放不下「{}」（落点被建筑、基岩或水面占住，换个空地点）", info.name));
                }
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                self.ledger.mark_dirty();
                Ok((0, 1, format!("已盖下彩蛋地标：{}（占地 {}×{}，写入 {total} 格地形）", info.name, info.width, info.length)))
            }
            DevAction::SpawnCatalogItem(ref key, count, cell, quality_u8, yaw, as_item) => {
                let n = (count as usize).clamp(1, 99);
                let quality = crate::storage::ItemQuality::from_u8(quality_u8);
                let qlabel = quality.label();
                let Some(rid) = self.resources.find(key) else {
                    return Err(format!("找不到物品：{key}"));
                };
                let def = self.resources.get(rid).clone();
                let uri = def.uri.clone();
                let name = def.display_name.clone();
                let furniture_blocks = def.meta.furniture.as_ref().map(|f| f.blocks_walk);
                let base = cell.unwrap_or_else(|| {
                    let cx = self.camp_center.x.floor() as i32;
                    let cz = self.camp_center.z.floor() as i32;
                    let y = self.terrain.surface_y(cx, cz).unwrap_or(13) + 1;
                    glam::IVec3::new(cx, y, cz)
                });
                if !as_item && furniture_blocks.is_some() {
                    let mut placed = 0usize;
                    'search: for r in 0..=10i32 {
                        for dz in -r..=r {
                            for dx in -r..=r {
                                if dx.abs().max(dz.abs()) != r { continue; }
                                for dy in [0, -1, 1, -2] {
                                    let p = base + glam::IVec3::new(dx, dy, dz);
                                    if self.terrain.in_bounds(p.x, p.y, p.z)
                                        && self.terrain.is_walkable(p.x, p.y, p.z)
                                        && self.terrain.get(p.x, p.y, p.z).is_air()
                                    {
                                        if !self.installation_cell_allowed(rid, p, yaw, None, None) { continue; }
                                        let Ok(receipt) = self.submit_placement(0, uri.clone(), p, yaw, true, None) else { continue };
                                        if let Some(id) = receipt.furniture_id
                                            && let Some(f) = self.furniture.iter_mut().find(|f| f.id == id) {
                                            if placed == 0 { first = id; }
                                            f.quality = quality;
                                            f.refresh_quality(&self.resources);
                                        }
                                        placed += 1;
                                        if placed >= n { break 'search; }
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    if placed == 0 { return Err("附近找不到可放置的空地".into()); }
                    self.rev_world_state = self.rev_world_state.wrapping_add(1);
                    self.ledger.mark_dirty();
                    Ok((first, placed, format!("已放置 {placed} 件 {name}（{qlabel}）")))
                } else if !as_item && def.meta.pet.is_some() {
                    // 动物生成真正的活体（有骨架会走动），不能当成掉落物，否则只显示木头占位模型。
                    let mut placed = 0usize;
                    'search: for r in 0..=6i32 {
                        for dz in -r..=r {
                            for dx in -r..=r {
                                if dx.abs().max(dz.abs()) != r { continue; }
                                for dy in [0, -1, 1] {
                                    let p = base + glam::IVec3::new(dx, dy, dz);
                                    if self.terrain.in_bounds(p.x, p.y, p.z)
                                        && self.terrain.is_walkable(p.x, p.y, p.z)
                                        && self.terrain.get(p.x, p.y, p.z).is_air()
                                    {
                                        let kind = self.pet_appearance(rid);
                                        let id = self.alloc_entity_id();
                                        self.place_pet(id, kind, p, None, false);
                                    if placed == 0 { first = id; }
                                        placed += 1;
                                        if placed >= n { break 'search; }
                                        break;
                                    }
                                }
                            }
                        }
                    }
                    if placed == 0 { return Err("附近找不到可放置的空地".into()); }
                    self.rev_world_state = self.rev_world_state.wrapping_add(1);
                    self.ledger.mark_dirty();
                    Ok((first, placed, format!("已放出 {placed} 只 {name}")))
                } else {
                    let cells = crate::scheduler::drop_cells(self, base, n, Some(0));
                    let count = cells.len();
                    for p in cells {
                        let index = crate::scheduler::place_owned_resource(self, rid, p, quality, Some(0));
                        if first == 0 { first = self.dropped_items[index].id; }
                    }
                    if count == 0 { return Err("没有可放置物品的地面".into()); }
                    self.rev_world_state = self.rev_world_state.wrapping_add(1);
                    self.request_hauling(0);
                    Ok((first, count, format!("已在地上生成 {count} 个 {name}（{qlabel}）")))
                }
            }
            _ => unreachable!("调试操作分组错误"),
        }
    }
}
