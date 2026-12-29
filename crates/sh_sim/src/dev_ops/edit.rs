use super::*;

impl GameWorld {
    //编辑属性、会话规则和采矿任务。
    pub(super) fn dev_edit(&mut self, action: DevAction) -> Result<String, String> {
        Ok(match action {
            DevAction::SetCitizenAttr(cid, mind, body, spirit) => {
                let Some(i) = self.citizens.iter().position(|c| c.id == cid) else {
                    return Err(lang::trf("sim.dev_ops.resident_id_found", &[format_args!("{cid}")]));
                };
                {
                    let c = &mut self.citizens[i];
                    c.mind = mind.max(1);
                    c.body = body.max(1);
                    c.spirit = spirit.max(1);
                }
                self.refresh_citizen_health(i);
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                self.ledger.mark_dirty();
                let c = &self.citizens[i];
                format!("{} 的心智 / 身体 / 精神已改为 {mind} / {body} / {spirit}", c.name)
            }
            DevAction::SetCitizenStat(cid, field, value) => {
                let Some(i) = self.citizens.iter().position(|c| c.id == cid) else {
                    return Err(lang::trf("sim.dev_ops.resident_id_found", &[format_args!("{cid}")]));
                };
                let label;
                match field {
                    "hp" => {
                        let c = &mut self.citizens[i];
                        c.hp = value.clamp(0.0, c.max_hp);
                        if c.hp == 0.0 { crate::survival_tasks::collapse(self, i); }
                        label = "生命";
                    }
                    "max_hp" => {
                        let c = &mut self.citizens[i];
                        c.max_hp = value.max(1.0);
                        c.hp = c.hp.clamp(0.0, c.max_hp);
                        label = "生命上限";
                    }
                    "job_xp" => {
                        self.citizens[i].job_xp = value.max(0.0);
                        label = "升级经验";
                    }
                    "job_level" => {
                        let c = &self.citizens[i];
                        let Some(job) = self.job_definition(c.owner, c.job).filter(|job| !job.no_levels) else {
                            return Err("此职业没有等级".into());
                        };
                        let lv = value.clamp(0.0, f32::from(job.max_level)) as u8;
                        let c = &mut self.citizens[i];
                        c.job_level = lv;
                        let slot = c.job.index();
                        if slot < c.job_levels_history.len() { c.job_levels_history[slot] = lv; }
                        self.update_level_stat(i);
                        self.refresh_citizen_health(i);
                        label = "职业等级";
                    }
                    "happiness" => {
                        self.citizens[i].happiness = value.clamp(0.0, 100.0);
                        label = "心情";
                    }
                    "morale_target" => {
                        self.citizens[i].morale_target = value.clamp(0.0, 100.0);
                        label = "士气目标";
                    }
                    "guts" => {
                        let max = self.resources.max_guts();
                        self.citizens[i].guts = value.clamp(0.0, max);
                        label = "勇气";
                    }
                    "food_energy" => {
                        let max = self.citizens[i].max_food_energy(self.resources.meal_rules());
                        self.citizens[i].food_energy = value.clamp(0.0, max);
                        label = "饱食度";
                    }
                    "sleepiness" => {
                        self.citizens[i].sleepiness = value.max(0.0);
                        label = "困倦";
                    }
                    "move_speed" => {
                        self.citizens[i].move_speed = value.clamp(0.0, 100.0);
                        label = "移动速度";
                    }
                    _ => return Err(format!("未知字段：{field}")),
                }
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                self.ledger.mark_dirty();
                let name = self.citizens[i].name.clone();
                format!("{name} 的{label}已改为 {value:.1}")
            }
            DevAction::SetGearStat(cid, field, value) => {
                let Some(i) = self.citizens.iter().position(|c| c.id == cid) else {
                    return Err(lang::trf("sim.dev_ops.resident_id_found", &[format_args!("{cid}")]));
                };
                use crate::combat::GearSlot;
                let v = value.max(0.0);
                let label = match field {
                    "weapon_atk" => {
                        if let Some(w) = self.citizens[i].gear.slots[GearSlot::MainHand as usize].as_mut() {
                            w.atk = v;
                        } else {
                            return Err("该居民主手没有装备武器".to_owned());
                        }
                        "武器伤害"
                    }
                    "weapon_range" => {
                        if let Some(w) = self.citizens[i].gear.slots[GearSlot::MainHand as usize].as_mut() {
                            w.range = v;
                        } else {
                            return Err("该居民主手没有装备武器".to_owned());
                        }
                        "武器射程"
                    }
                    "armor_def" => {
                        let slot = [GearSlot::Torso, GearSlot::Helmet, GearSlot::Cape, GearSlot::Accessory, GearSlot::LeftArm]
                            .into_iter().find(|&s| self.citizens[i].gear.slots[s as usize].is_some());
                        let Some(slot) = slot else { return Err("该居民没有穿戴护甲".to_owned()); };
                        if let Some(item) = self.citizens[i].gear.slots[slot as usize].as_mut() {
                            item.def = v;
                        }
                        "护甲防御"
                    }
                    _ => return Err(format!("未知装备字段：{field}")),
                };
                self.citizens[i].gear.sync_summary();
                self.equipment_dirty = true;
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                self.ledger.mark_dirty();
                let name = self.citizens[i].name.clone();
                format!("{name} 的{label}已改为 {v:.1}")
            }
            DevAction::SetDamageMult(v) => {
                self.dev_damage_mult = v.clamp(0.0, 100.0);
                format!("全局伤害倍率已设为 {:.2} 倍", self.dev_damage_mult)
            }
            DevAction::SetPierceBonus(v) => {
                self.dev_pierce_bonus = v.clamp(0.0, 1.0);
                format!("全局穿甲加成已设为 {:.0}%", self.dev_pierce_bonus * 100.0)
            }
            DevAction::ToggleDamageNumbers => {
                self.dev_damage_numbers = !self.dev_damage_numbers;
                format!("伤害飘字已{}", if self.dev_damage_numbers { "开启" } else { "关闭" })
            }
            DevAction::SetFreeCraft(on) => {
                self.dev_free_craft = on;
                self.reconsider_workshops(0);
                format!("制作免材料已{}", if on { "开启" } else { "关闭" })
            }
            DevAction::FinishAllMining => {
                let jobs: Vec<(u8, glam::IVec3)> = self.mining_zones.iter()
                    .flat_map(|z| z.cells.iter().filter(|mc| !mc.done).map(move |mc| (z.owner, mc.cell)))
                    .collect();
                let mut dug = 0usize;
                for (owner, cell) in jobs {
                    let mat = self.terrain.get(cell.x, cell.y, cell.z);
                    if mat.is_solid() && mat != VoxelMaterial::Bedrock && self.set_terrain_voxel(cell, VoxelMaterial::Air) {
                        self.mine_voxel_drops(cell, mat, owner, cell, None);
                        dug += 1;
                    }
                }
                for zone in &mut self.mining_zones {
                    for mc in &mut zone.cells {
                        mc.done = true;
                        mc.reserved_by = None;
                    }
                    zone.refresh_frontier(&self.terrain);
                }
                self.mining_zones.retain(|z| z.remaining_count() > 0);
                self.rev_world_state = self.rev_world_state.wrapping_add(1);
                self.ledger.mark_dirty();
                format!("已一键挖完 {dug} 格矿物，掉落已计入本存档")
            }
            _ => unreachable!("调试操作分组错误"),
        })
    }
}
