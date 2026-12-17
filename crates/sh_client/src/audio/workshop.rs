use std::collections::HashMap;
use std::sync::Arc;

use sh_assets::AssetDatabase;
use sh_sim::{GameWorld, HeldTool, JobId};
use crate::motion::{craft_action, craft_age};

use super::effects::{self, Cue, Layer};
use super::{SfxKind, read_clip};

//只在工匠站定制作时跟踪当前批次，换单、换人或换台时重新分配会话。
#[derive(Clone, Copy)]
struct Playing {
    order: u32,
    slot: usize,
    completed: u32,
    cue: Option<Cue>,
    bench: Option<u32>,
    token: u64,
}

//工位跟随当前工匠的动作时钟、动作音轨和制作会话。
#[derive(Clone, Copy)]
pub(super) struct BenchPlay {
    pub age: f32,
    pub cue: Option<Cue>,
    pub token: u64,
}

//配方和职业的效果在载入时去重，活动工单只保存声音编号。
pub(super) struct WorkshopAudio {
    recipes: Vec<Option<Cue>>,
    defaults: [Vec<Option<Cue>>; 3],
    rabbit_geomancer: Option<(Cue, Cue)>,
    workers: HashMap<u32, Playing>,
    benches: HashMap<u32, BenchPlay>,
    next_token: u64,
}

impl WorkshopAudio {
    //配方目录已合并所属阵营的职业动作和配方覆盖，内置简表沿用职业默认值。
    pub(super) fn load(
        assets: &AssetDatabase,
        media: &mut HashMap<String, Arc<[u8]>>,
        ui: &mut HashMap<SfxKind, Vec<Arc<[u8]>>>,
        layers: &mut HashMap<Cue, Vec<Layer>>,
    ) -> Self {
        let mut definitions = effects::building_tracks(assets).to_vec();
        for (cue, _) in &definitions { layers.remove(cue); }
        let mut actions = HashMap::new();
        let mut register = |name: &str| {
            if name.is_empty() { return None; }
            if name == "work" { return Some(Cue::WorkerHammer); }
            if let Some(&cue) = actions.get(name) { return Some(cue); }
            let cue = Cue::Craft(actions.len());
            let path = if name.contains(':') || name.ends_with(".json") {
                name.trim_start_matches('/').to_owned()
            } else {
                format!("stonehearth/data/rigs/entities/humans/effects/{name}.json")
            };
            definitions.push((cue, path));
            actions.insert(name.to_owned(), cue);
            Some(cue)
        };
        let recipes = assets.vanilla.recipes.recipes.iter().map(|r| register(&r.work_effect)).collect();
        let defaults = std::array::from_fn(|kingdom| JobId::all(&assets.resources).map(|job| {
            if !job.is_crafter() { return None; }
            let desc = assets.vanilla.jobs.get(kingdom as u8, job.catalog_alias(&assets.vanilla.jobs))?;
            register(desc.work_effect.as_deref()?)
        }).collect());
        //兔人的地术制作按动作周期重播，其他自定义配方仍然使用各自的声轨。
        let rabbit_geomancer = actions.get("work_geomancer").map(|&human| {
            let rabbit = Cue::Craft(actions.len());
            definitions.push((rabbit, "stonehearth/data/rigs/entities/rabbit_biped/effects/work_geomancer.json".into()));
            (human, rabbit)
        });
        for item in &assets.resources.items {
            if let Some(bench) = item.meta.furniture.as_ref().and_then(|f| f.workshop.as_ref())
                && let Some(effect) = &bench.work_effect
            {
                definitions.push((Cue::Bench(item.id), effect.clone()));
            }
        }
        for job in JobId::crafters(&assets.resources) {
            ui.remove(&SfxKind::WorkshopOpen(job));
            ui.remove(&SfxKind::WorkshopClose(job));
            let desc = match assets.registry.load_merged_json(&assets.vfs, job.catalog_alias(&assets.vanilla.jobs)) {
                Ok(desc) => desc,
                Err(err) => {
                    log::warn!("无法读取职业 {job:?} 的声音定义，原因是 {err}");
                    continue;
                }
            };
            for (field, kind) in [
                ("open_sound", SfxKind::WorkshopOpen(job)),
                ("close_sound", SfxKind::WorkshopClose(job)),
            ] {
                if let Some(uri) = desc["workshop"][field].as_str()
                    && let Some(bytes) = read_clip(assets, media, uri)
                {
                    ui.insert(kind, vec![bytes]);
                }
            }
        }
        layers.extend(effects::load_tracks(assets, media, definitions));
        Self { recipes, defaults, rabbit_geomancer, workers: HashMap::new(), benches: HashMap::new(), next_token: 0 }
    }

    //离开世界时解除工单编号和工作台的关联。
    pub(super) fn clear(&mut self) {
        self.workers.clear();
        self.benches.clear();
    }

    //只跟踪已经站定开工的工匠，备料、换单、换人和送货时重新匹配。
    pub(super) fn sync(&mut self, world: &GameWorld) {
        let mut current = HashMap::with_capacity(self.workers.len());
        self.benches.clear();
        for c in &world.citizens {
            let prev = self.workers.get(&c.id);
            let Some((job, slot, order)) = craft_action(world, c, prev.map(|p| p.slot)) else { continue };
            let order_id = order.id;
            let prev = prev.filter(|p| p.order == order_id);
            let playing = if let Some(&old) = prev.filter(|p| p.completed == order.completed && p.bench == order.bench_id) {
                Playing { slot, ..old }
            } else {
                let Some(recipe) = world.workshop_recipe(c.owner, job, &order.recipe_id) else { continue };
                let mut cue = match recipe.source_id {
                    Some(id) => self.recipes[id.0 as usize],
                    None if c.held_tool == Some(HeldTool::Hammer) => Some(Cue::WorkerHammer),
                    None => self.defaults[world.player_kingdom(c.owner) as usize][job.index()],
                };
                if c.race == sh_sim::CitizenRace::Rabbit && let Some((human, rabbit)) = self.rabbit_geomancer
                    && cue == Some(human) {
                    cue = Some(rabbit);
                }
                self.next_token += 1;
                Playing { order: order_id, slot, completed: order.completed, cue, bench: order.bench_id, token: self.next_token }
            };
            if let Some(bench) = playing.bench.filter(|_| order.on_bench()) {
                let age = craft_age(c, c.anim_time);
                self.benches.insert(bench, BenchPlay { age, cue: playing.cue, token: playing.token });
            }
            current.insert(c.id, playing);
        }
        self.workers = current;
    }

    //手持工具相同的配方可以指定不同声音，同时核对工匠与当前批次。
    pub(super) fn cue(&self, worker: u32, order: u32) -> Option<Cue> {
        self.workers.get(&worker).filter(|p| p.order == order)?.cue
    }

    //按工匠编号查询当前制作批次会话，供场景轨道区分换单与换人。
    pub(super) fn worker_token(&self, worker: u32) -> u64 {
        self.workers.get(&worker).map_or(0, |p| p.token)
    }

    //设备动作跟随工匠动画时钟，织机等共用的循环声只播一份。
    pub(super) fn bench(&self, id: u32) -> Option<BenchPlay> {
        self.benches.get(&id).copied()
    }
}
