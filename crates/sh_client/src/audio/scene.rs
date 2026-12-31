use sh_assets::i18n::ExpectText as _;
use std::collections::HashMap;
use std::sync::{Arc, mpsc::Sender};

use glam::Vec3;
use sh_assets::AssetDatabase;
use sh_sim::{AnimState, Citizen, CitizenTask, GameWorld, MonsterKind, PropKind};

use crate::motion::RenderMotion;
use super::effects::{self, Cue, Layer};
use super::workshop::WorkshopAudio;
use super::oneshots::Origin;
use super::{AudioEngine, MAX_SFX_VOICES, MixerCmd, PcmVoice, Scope, SfxKind, Shot, cached_pcm, choose_index};

mod mixer;
pub(super) use mixer::Sources;

//不同类型的实体可使用相同编号，动作切换时需要撤销旧的声源。
#[derive(Clone, Copy, PartialEq, Eq, Hash)]
enum Entity {
    Citizen(u32),
    Hostile(u32),
    Animal(u32),
    Mount(u8),
    Traveler(u32),
    Guest(u32),
    Prop(u32),
    RottenFood,
    Portal(u32),
    Furniture(u32),
}

//同一轨道的循环声音延续采样位置，重复敲击按会话与动作周期重新选样。
#[derive(Clone, Copy, PartialEq, Eq)]
struct Key {
    entity: Entity,
    cue: Cue,
    session: u64,
    restart: u32,
    layer: usize,
    cycle: u32,
}

//主线程只传递活动声源与声像，clips 为空时仅维持已在播短音不重开。
pub(super) struct Source {
    key: Key,
    clips: Option<Arc<[Arc<[u8]>]>>,
    looped: bool,
    duration: Option<f32>,
    gain: [f32; 2],
    origin: Origin,
    limit: usize,
}

//记录单条场景动作的起点、上次采样时刻以及各非循环轨已触发的周期。
struct Track {
    session: u64,
    since: f32,
    last_time: f32,
    restart: u32,
    triggered: Vec<Option<u32>>,
}

//定位当前时刻已到达的最新非循环短音周期及其触发时刻。
fn latest_cycle(t: f32, start: f32, period: Option<f32>) -> Option<(u32, f64)> {
    if t < start { return None; }
    if let Some(period) = period {
        if start >= period { return None; }
        let mut k = ((t as f64 - start as f64) / period as f64).floor() as u32;
        let mut at = k as f64 * period as f64 + start as f64;
        if at > t as f64 {
            if k == 0 { return None; }
            k -= 1;
            at = k as f64 * period as f64 + start as f64;
        }
        Some((k, at))
    } else {
        Some((0, start as f64))
    }
}

//计算当前采样窗口内最新跨过的非循环短音周期，不补播积压也不重复触发。
fn crossed_cycle(
    t: f32, prev_t: Option<f32>, dt_sim: f32, wrapped: bool,
    start: f32, end: Option<f32>, period: Option<f32>,
) -> Option<u32> {
    let (cycle, trigger) = latest_cycle(t, start, period)?;
    let crossed = match prev_t {
        Some(prev) => (prev as f64) < trigger,
        None => {
            //动画回绕从零起播，新进轨道只处理本次模拟步跨过的声音。
            let win_start = if wrapped { 0.0 } else { (t - dt_sim).max(0.0) as f64 };
            let win_end = end.map(|e| trigger + (e - start) as f64);
            win_start <= trigger && win_end.is_none_or(|limit| (t as f64) < limit)
        }
    };
    crossed.then_some(cycle)
}

//石虫在空身移动和高处装卸时没有脚步或拾放音轨。
fn golem_cue(c: &Citizen) -> Option<Cue> {
    let beetle = c.appearance_id == sh_assets::vanilla::items::GolemJob::Restock as usize;
    let action = match c.anim_state {
        AnimState::CarryWalk => "carry_walk",
        AnimState::CarryPickup if beetle => "carry_pickup",
        AnimState::CarryPutdown => "carry_putdown",
        AnimState::PutdownOnTable => "carry_putdown_on_table",
        AnimState::Walk | AnimState::Run if !beetle => "run",
        AnimState::Chop => "chop",
        AnimState::Hoe => "hoe",
        AnimState::Work if c.held_tool == Some(sh_sim::HeldTool::Pickaxe) => "mine",
        AnimState::Work => "work",
        _ => return None,
    };
    Some(Cue::Animal(if beetle { "golems/golem_beetle" } else { "golems/golem_ogre" }, action))
}

//交谈、采收、制作和放料从居民当前的动作、种族和手持工具选取声轨。
fn citizen_cue(world: &GameWorld, c: &Citizen, workshop: &WorkshopAudio) -> Option<Cue> {
    if c.golem.is_some() { return golem_cue(c); }
    match c.anim_state {
        //兔人的舞蹈、鼓掌和观察宠物，以及哥布林的鼓掌没有人类音轨。
        AnimState::DanceHandsUp | AnimState::DanceShuffle | AnimState::DanceMonkey | AnimState::Applaud | AnimState::WatchPet
            if matches!(c.race, sh_sim::CitizenRace::Rabbit | sh_sim::CitizenRace::Goblin) => None,
        AnimState::Walk => Some(Cue::Walk),
        AnimState::Chop if matches!(c.task, CitizenTask::Harvest { .. }) => Some(Cue::Chop),
        AnimState::Run => Some(Cue::Run),
        //高兴和难过时，搬运及巡逻都改播同一条跑步声，普通巡逻没有脚步轨道。
        AnimState::CarryWalk | AnimState::PatrolWalk if crate::motion::citizen_mood(world, c).is_some() => Some(Cue::Run),
        AnimState::CarryWalk => Some(Cue::Carry),
        AnimState::PutdownOnTable => Some(Cue::TablePutdown),
        AnimState::LowerPatient => Some(Cue::LowerPatient(false)),
        AnimState::LowerPatientOnBed => Some(Cue::LowerPatient(true)),
        //三个交接高度沿用放货声轨，营地领出的配件与实物共用动作，救援放人不触发。
        AnimState::CarryPutdown | AnimState::CarryPutdownMid | AnimState::CarryPutdownHigh
            if c.carrying.is_some() || c.carrying_reserve.is_some()
            || matches!(c.task, CitizenTask::CraftHandling(_) | CitizenTask::CraftDelivery(_)
                | CitizenTask::DropHarvest { .. } | CitizenTask::PuttingDown { .. } | CitizenTask::SeekFood { .. }
                | CitizenTask::LightFire(_)) =>
            Some(Cue::CraftPutdown),
        AnimState::CarryPickup | AnimState::CarryPickupMid | AnimState::CarryPickupHigh
            if matches!(c.task, CitizenTask::SeekFood { .. }) => Some(Cue::MealPickup),
        AnimState::Fiddle if matches!(c.task, CitizenTask::SeekFood { .. }) => Some(Cue::MealServe),
        AnimState::EatChair | AnimState::EatGround if matches!(c.task, CitizenTask::Eat { .. }) =>
            Some(Cue::Eat { seated: c.anim_state == AnimState::EatChair, gender: c.gender }),
        AnimState::Sleep | AnimState::SleepFlat if !c.is_incapacitated() && !c.task.resting_from_injury() => Some(Cue::Sleep),
        AnimState::Promote => Some(Cue::Promote),
        //弓手三种射箭动作直接映射到同名音轨。
        AnimState::BowShot => Some(Cue::BowShot),
        AnimState::BowFast => Some(Cue::BowFast),
        AnimState::BowDouble => Some(Cue::BowDouble),
        //战斗中的居民近战动作按对应效果音轨播放。
        AnimState::MeleeSwing if matches!(c.task, CitizenTask::Fight { .. }) => Some(Cue::MeleeSwing),
        AnimState::MeleeTwoHanded if matches!(c.task, CitizenTask::Fight { .. }) => Some(Cue::MeleeTwoHanded),
        AnimState::Thrust if matches!(c.task, CitizenTask::Fight { .. }) => Some(Cue::Thrust),
        AnimState::MeleeBackhand if matches!(c.task, CitizenTask::Fight { .. }) => Some(Cue::MeleeBackhand),
        AnimState::MeleeSpin if matches!(c.task, CitizenTask::Fight { .. }) => Some(Cue::MeleeSpin),
        AnimState::PowerSpike if matches!(c.task, CitizenTask::Fight { .. }) => Some(Cue::PowerSpike),
        //居民防御动作不限当前任务，按各自效果音轨播放。
        AnimState::ShieldBlock => Some(Cue::Block),
        AnimState::Parry => Some(Cue::Parry),
        AnimState::Dodge => Some(Cue::Dodge),
        AnimState::Confetti => Some(Cue::Confetti),
        AnimState::WatchPet => Some(Cue::WatchPet),
        AnimState::WatchUp if matches!(c.task, CitizenTask::Teleport { .. }) => Some(Cue::WatchUp),
        AnimState::CastGeomancer => Some(Cue::CastGeomancer),
        AnimState::ClericCast if matches!(c.task, CitizenTask::ClericCare { casting: true, .. }) => Some(Cue::ClericCast),
        AnimState::LightFire => Some(Cue::LightFire),
        AnimState::Whistle => Some(Cue::Whistle),
        AnimState::DanceHandsUp => Some(Cue::DanceHandsUp),
        AnimState::DanceShuffle => Some(Cue::DanceShuffle),
        AnimState::DanceMonkey => Some(Cue::DanceMonkey),
        AnimState::Applaud => Some(Cue::Applaud),
        AnimState::ApplaudUp => Some(Cue::ApplaudUp),
        AnimState::Work | AnimState::Wrench | AnimState::Fiddle | AnimState::Saw | AnimState::Chisel
        | AnimState::HerbalistGrind | AnimState::GeomancerWork => match c.task {
            CitizenTask::Harvest { .. } | CitizenTask::MineWork { .. }
            | CitizenTask::BuildWork { kind: sh_sim::BuildWorkKind::DigFoundation { .. }, .. }
                if c.held_tool == Some(sh_sim::HeldTool::Pickaxe) => Some(Cue::Mine),
            CitizenTask::RepairSiege { .. } => Some(Cue::Wrench(c.wrench_rig())),
            CitizenTask::CraftWork { order_id, .. } => workshop.cue(c.id, order_id),
            _ => None,
        },
        _ => None,
    }
}

//近战音轨随实际起手动作同步，职业防御和延迟施法使用各自的调度方式。
fn hostile_cue(kind: MonsterKind, state: AnimState) -> Option<Cue> {
    match state {
        AnimState::ClericCast => Some(Cue::ClericCast),
        AnimState::ShieldBlock => Some(Cue::Block),
        AnimState::Parry => Some(Cue::Parry),
        AnimState::Dodge => Some(Cue::Dodge),
        AnimState::BowShot if matches!(kind, MonsterKind::KoboldArcher | MonsterKind::KoboldThief) => {
            Some(Cue::BowShot)
        }
        AnimState::MeleeSwing => match kind {
            MonsterKind::CorruptHearthling => Some(Cue::CorruptForehand),
            MonsterKind::EntlingMage => Some(Cue::EntlingMageForehand),
            MonsterKind::Necromancer => Some(Cue::GoblinForehand),
            _ => None,
        },
        AnimState::MeleeBackhand => match kind {
            MonsterKind::CorruptHearthling => Some(Cue::CorruptBackhand),
            MonsterKind::EntlingMage => Some(Cue::EntlingMageBackhand),
            MonsterKind::Necromancer => Some(Cue::GoblinBackhand),
            _ => None,
        },
        _ => None,
    }
}

//镜头坐标和所有正在运行的动作计时。
pub(super) struct Scene {
    effects: HashMap<Cue, Vec<Layer>>,
    pub(super) equip_cues: HashMap<sh_sim::ResourceId, Cue>,
    workshop: WorkshopAudio,
    pub(super) paused: bool,
    listener: Vec3,
    right: Vec3,
    player: u8,
    started: HashMap<(Entity, Cue), Track>,
    world_seed: Option<u32>,
    last_tick: Option<u64>,
    last_sim_time: Option<f32>,
    death_cues: Vec<(Vec3, Cue)>,
}

impl AudioEngine {
    //先推进已有声轨的等待时间，再提交这一帧刚触发的声音。
    pub fn advance_scene(&self, dt: f32) {
        if dt > 0.0 && let Some(tx) = &self.tx {
            let _ = tx.send(MixerCmd::AdvanceScene(dt));
        }
    }

    //本地菜单拦住模拟时也要冻结声音，恢复运行由下一次场景同步处理。
    pub fn suspend_world(&mut self) {
        if let Some(tx) = &self.tx {
            let _ = tx.send(MixerCmd::SetMountSources(Vec::new()));
        }
        self.scene.pause(self.tx.as_ref());
    }

    //只有本城工地进入警示状态时触发一次，暂停期间不按现实计时补播。
    pub fn building_notice(&self, kind: crate::activity_overlays::Notice, pos: Vec3) {
        if self.scene.paused { return; }
        self.scene.trigger(Cue::BuildingNotice(kind), pos, 0.0, self.tx.as_ref());
    }

    //重建场景时清空旧门声轨，包括尚未到播放时间的延迟音。
    pub fn stop_all_doors(&self) {
        if let Some(tx) = &self.tx { let _ = tx.send(MixerCmd::StopDoor(None)); }
    }

    //门拆除、搬动或反向开合时，只撤销这扇门上一动作的声轨。
    pub fn stop_door(&self, id: u32) {
        if let Some(tx) = &self.tx { let _ = tx.send(MixerCmd::StopDoor(Some(id))); }
    }

    //只在门扇开始动作时播放一次效果轨，声源固定在门框处。
    pub fn door_action(&self, id: u32, kind: sh_assets::defs::ResourceId, open: bool, pos: Vec3) {
        self.stop_door(id);
        self.scene.trigger_from(Cue::Door(kind, open), pos, 0.0, Some(id), self.tx.as_ref());
    }

    //与泰坦演出共用动作起点，音层延迟由资源轨道决定。
    pub fn titan_action(&self, name: &'static str, pos: Vec3) {
        let cue = if name == "cast" { Cue::TitanCast } else { Cue::TitanAction(name) };
        self.scene.trigger(cue, pos, 0.0, self.tx.as_ref());
    }

    //同步监听位置。切换联机视角时从当前时刻重新跟踪昼夜。
    pub fn set_listener(&mut self, pos: Vec3, right: Vec3, local_player: u8) {
        if self.scene.player != local_player {
            self.last_hour = None;
            self.scene.player = local_player;
        }
        if self.scene.listener != pos || self.scene.right != right {
            self.scene.listener = pos;
            self.scene.right = right;
            if let Some(tx) = &self.tx { let _ = tx.send(MixerCmd::Listener(pos, right)); }
        }
    }
}

impl Scene {
    //解析当前已挂载资源包的效果轨道。
    pub(super) fn new(
        assets: &AssetDatabase,
        media: &mut HashMap<String, Arc<[u8]>>,
        ui: &mut HashMap<SfxKind, Vec<Arc<[u8]>>>,
    ) -> Self {
        let mut effects = effects::load(assets, media);
        let equip_cues = effects::item_tracks(assets, media, &mut effects);
        let workshop = WorkshopAudio::load(assets, media, ui, &mut effects);
        Self {
            effects,
            equip_cues,
            workshop,
            paused: false,
            listener: Vec3::ZERO,
            right: Vec3::X,
            player: 0,
            started: HashMap::new(),
            world_seed: None,
            last_tick: None,
            last_sim_time: None,
            death_cues: Vec::new(),
        }
    }

    //重新建立配方、工作台、用餐、装备和家具索引，保留其他场景声源及播放进度。
    pub(super) fn reload_work_tracks(
        &mut self, assets: &AssetDatabase, media: &mut HashMap<String, Arc<[u8]>>,
        ui: &mut HashMap<SfxKind, Vec<Arc<[u8]>>>,
    ) {
        //效果重载后音轨数量可能变化，同时丢弃旧轨道的播放标记。
        let keep = |cue: Cue| !cue.is_work() && !cue.is_meal()
            && !matches!(cue, Cue::Door(..) | Cue::Equip(_) | Cue::Gizmo(_)
                | Cue::BowShot | Cue::BowFast | Cue::BowDouble | Cue::Ranged(_)
                | Cue::MeleeSwing | Cue::MeleeTwoHanded | Cue::MeleeBackhand | Cue::MeleeSpin | Cue::PowerSpike | Cue::Thrust
                | Cue::MonsterMelee(_) | Cue::CorruptForehand | Cue::CorruptBackhand
                | Cue::EntlingMageForehand | Cue::EntlingMageBackhand
                | Cue::GoblinForehand | Cue::GoblinBackhand
                | Cue::Block | Cue::Parry | Cue::Dodge);
        self.started.retain(|(_, cue), _| keep(*cue));
        self.effects.retain(|cue, _| keep(*cue));
        self.equip_cues = effects::item_tracks(assets, media, &mut self.effects);
        self.workshop = WorkshopAudio::load(assets, media, ui, &mut self.effects);
        self.effects.extend(effects::load_tracks(assets, media, effects::meal_tracks()));
        self.effects.extend(effects::load_tracks(assets, media, effects::door_tracks(assets)));
    }

    //位置音效与持续的动作声部共用同一套距离和声像参数。
    fn origin(layer: &Layer, pos: Vec3) -> Origin {
        Origin::Effect { pos, volume: layer.volume, radius: layer.min_distance.max(0.01), falloff: layer.falloff }
    }

    //固定坐标的短音和逐帧移动的声源共用当前听点。
    pub(super) fn gain(&self, source: Origin) -> [f32; 2] {
        source.gain(self.listener, self.right)
    }

    //按事件起点叠加轨道自身延时，死亡等多条声音按原定顺序交给混音线程。
    pub(super) fn trigger(&self, cue: Cue, pos: Vec3, offset: f32, tx: Option<&Sender<MixerCmd>>) {
        self.trigger_from(cue, pos, offset, None, tx);
    }

    //同一扇门各条音轨共用实体编号，其他一次性声音独立播放。
    fn trigger_from(&self, cue: Cue, pos: Vec3, offset: f32, door: Option<u32>, tx: Option<&Sender<MixerCmd>>) {
        let (Some(layers), Some(tx)) = (self.effects.get(&cue), tx) else { return };
        for layer in layers {
            self.play_layer(cue, layer, pos, offset + layer.start, door, tx);
        }
    }

    //施工时点已由模拟层推进，只播放该时点的音轨，不再按现实时间延迟一次。
    pub(super) fn hammer_hit(&self, pos: Vec3, at: f32, tx: Option<&Sender<MixerCmd>>) {
        let (Some(layers), Some(tx)) = (self.effects.get(&Cue::WorkerHammer), tx) else { return };
        for layer in layers.iter().filter(|layer| (layer.start - at).abs() <= 1e-4) {
            self.play_layer(Cue::WorkerHammer, layer, pos, 0.0, None, tx);
        }
    }

    //每条轨道沿用资源定义的采样组、衰减、播放长度和并发限制，过滤不可听的远处事件。
    fn play_layer(&self, cue: Cue, layer: &Layer, pos: Vec3, delay: f32, door: Option<u32>, tx: &Sender<MixerCmd>) {
        if layer.end.is_some_and(|end| end <= layer.start) { return; }
        let origin = Self::origin(layer, pos);
        let gain = self.gain(origin);
        if gain[0].max(gain[1]) < 0.01 { return; }
        let chosen = layer.clips[choose_index(layer.clips.len())].clone();
        let duration = layer.end.map(|end| end - layer.start);
        let limit = (layer.limit < super::MAX_SFX_VOICES).then_some((cue, layer.limit));
        let scope = if cue.is_work() || matches!(cue, Cue::Door(..) | Cue::PlaceItem | Cue::BuildingNotice(_)
            | Cue::EntlingMageForehand | Cue::EntlingMageBackhand) {
            Scope::Work
        } else {
            Scope::World
        };
        let _ = tx.send(MixerCmd::PlaySfx(Shot {
            bytes: chosen, gain, origin: Some(origin), delay: delay.max(0.0), duration, limit, door, scope,
        }));
    }

    //击败事件只有脚底坐标，使用上一帧固定不动的触手和泰坦位置区分死亡效果。
    pub(super) fn death_cue(&self, pos: Vec3) -> Option<Cue> {
        self.death_cues.iter().find(|(origin, _)| origin.distance_squared(pos) < 0.01).map(|(_, cue)| *cue)
    }

    //保留当前采样和待播延迟，暂停中拆除或落锁的门另按编号撤销。
    fn pause(&mut self, tx: Option<&Sender<MixerCmd>>) {
        if self.paused { return; }
        self.paused = true;
        if let Some(tx) = tx {
            let _ = tx.send(MixerCmd::PauseSources);
        }
    }

    //退出世界时销毁动作起点并停止场景声。
    pub(super) fn clear(&mut self, tx: Option<&Sender<MixerCmd>>) {
        self.started.clear();
        self.workshop.clear();
        self.world_seed = None;
        self.last_tick = None;
        self.last_sim_time = None;
        self.paused = false;
        self.death_cues.clear();
        if let Some(tx) = tx {
            let _ = tx.send(MixerCmd::ClearSources);
        }
    }

    //龙息只保留每个骑手当前的循环声，暂停时仍跟随龙嘴，松开立即淡出。
    fn sync_mounts(&self, world: &GameWorld, motion: &RenderMotion, tx: &Sender<MixerCmd>) {
        let Some(layers) = self.effects.get(&Cue::Burning) else { return };
        let mut sources = Vec::new();
        for &id in world.walkers.keys() {
            let Some(fire) = motion.walker_mount(world, id).and_then(|m| m.flame(world)) else { continue };
            for (index, layer) in layers.iter().enumerate() {
                let origin = Self::origin(layer, fire.origin);
                let gain = self.gain(origin);
                if gain[0].max(gain[1]) < 0.01 { continue; }
                sources.push(Source {
                    key: Key { entity: Entity::Mount(id), cue: Cue::Burning, session: 0, restart: 0, layer: index, cycle: 0 },
                    clips: Some(layer.clips.clone()), looped: true, duration: None, gain, origin, limit: layer.limit,
                });
            }
        }
        let _ = tx.send(MixerCmd::SetMountSources(sources));
    }

    //以游戏时间选择有效的声音轨道，读档或联机快照重置旧声源，暂停时保留动作起点。
    pub(super) fn sync(&mut self, world: &GameWorld, motion: &RenderMotion, tx: Option<&Sender<MixerCmd>>) {
        let Some(tx) = tx else { return };
        let time = motion.display_time(world.sim_time);
        let discontinuous = !time.is_finite()
            || self.world_seed.is_some_and(|seed| seed != world.world_seed)
            || self.last_tick.is_some_and(|tick| world.tick_count < tick)
            || self.last_sim_time.is_some_and(|prev| time < prev);
        if discontinuous {
            self.clear(Some(tx));
        }
        if !time.is_finite() { return; }
        self.world_seed = Some(world.world_seed);
        self.last_tick = Some(world.tick_count);
        self.death_cues.clear();
        let models = world.hostiles.iter().chain(world.flight_removals.hostiles.iter().map(|(m, _)| m));
        self.death_cues.extend(models.filter_map(|m| {
            let cue = match m.kind {
                MonsterKind::BuildingTentacle | MonsterKind::SnaringTentacle => Cue::TentacleDeath,
                MonsterKind::TitanGary => Cue::TitanDeath,
                _ => return None,
            };
            Some((Vec3::from_array(m.pos), cue))
        }));
        self.sync_mounts(world, motion, tx);
        if world.paused {
            self.pause(Some(tx));
            return;
        }
        self.paused = false;
        let prev_sim = self.last_sim_time;
        let dt_sim = prev_sim.map_or(0.0, |prev| (time - prev).max(0.0));
        self.workshop.sync(world);
        let mut sources = Vec::new();
        let mut keep = Vec::new();
        let mut previous = std::mem::take(&mut self.started);
        let mut started = HashMap::with_capacity(previous.len());
        let mut add = |entity: Entity, cue: Cue, pos: Vec3, anim_time: Option<f32>| {
            let Some(layers) = self.effects.get(&cue) else { return };
            //树精法师正手音轨起始晚于短动作结束，起手或重播时按延迟排程一次，避免被收招截断。
            if matches!(cue, Cue::EntlingMageForehand | Cue::EntlingMageBackhand) {
                let at = anim_time.unwrap_or(0.0).max(0.0);
                let prev = previous.remove(&(entity, cue));
                let restart = prev.as_ref().map_or(0, |p| p.restart);
                let fresh = prev.as_ref().is_none_or(|p| at + 1e-4 < p.last_time);
                if fresh && prev_sim.is_some() {
                    self.trigger(cue, pos, -at, Some(tx));
                }
                started.insert((entity, cue), Track {
                    session: 0,
                    since: if fresh { time } else { prev.as_ref().map_or(time, |p| p.since) },
                    last_time: at,
                    restart: if fresh && prev.is_some() { restart.wrapping_add(1) } else { restart },
                    triggered: Vec::new(),
                });
                return;
            }
            let (worker, session) = match (entity, cue) {
                (Entity::Furniture(id), Cue::Bench(_)) => {
                    let Some(play) = motion.bench(id) else { return };
                    let (worker, order, _) = play.batch;
                    let tracks = self.workshop.cue(worker, order).and_then(|action| self.effects.get(&action));
                    (tracks, self.workshop.worker_token(worker))
                }
                (Entity::Citizen(id), cue) if cue.is_work() => (None, self.workshop.worker_token(id)),
                _ => (None, 0),
            };
            let anim_cue = cue.is_work() || cue.is_meal()
                || matches!((entity, cue), (Entity::Hostile(_), Cue::Animal(..)))
                || matches!(cue, Cue::Promote | Cue::Furious | Cue::BowShot | Cue::BowFast | Cue::BowDouble | Cue::Ranged(_)
                    | Cue::MeleeSwing | Cue::MeleeTwoHanded | Cue::MeleeBackhand | Cue::MeleeSpin | Cue::PowerSpike | Cue::Thrust
                    | Cue::MonsterMelee(_) | Cue::CorruptForehand | Cue::CorruptBackhand
                    | Cue::GoblinForehand | Cue::GoblinBackhand
                    | Cue::Block | Cue::Parry | Cue::Dodge
                    | Cue::CraftPutdown | Cue::TablePutdown | Cue::LowerPatient(_)
                    | Cue::LightFire | Cue::CastGeomancer | Cue::ClericCast | Cue::Whistle | Cue::Applaud | Cue::WatchPet
                    | Cue::DanceHandsUp | Cue::DanceShuffle | Cue::DanceMonkey);
            let tracks_anim = anim_cue || layers.iter().any(|layer| layer.period.is_some());
            let (since, restart, prev_anim, prev_age, wrapped, mut triggered) = match previous.remove(&(entity, cue)) {
                Some(prev) if prev.session == session => {
                    if tracks_anim && anim_time.is_some_and(|at| at.max(0.0) + 1e-4 < prev.last_time) {
                        (time, prev.restart.wrapping_add(1), None, None, true, vec![None; layers.len()])
                    } else {
                        let prev_age = prev_sim.map(|ps| (ps - prev.since).max(0.0));
                        (prev.since, prev.restart, Some(prev.last_time), prev_age, false, prev.triggered)
                    }
                }
                Some(prev) => (time, prev.restart.wrapping_add(1), None, None, false, vec![None; layers.len()]),
                None => (time, 0, None, None, false, vec![None; layers.len()]),
            };
            let age = (time - since).max(0.0);
            for (index, layer) in layers.iter().enumerate() {
                //织机和纺车可以与工匠共用循环音轨，独立的设备音仍按工位定位。
                if layer.looped && worker.is_some_and(|tracks| tracks.iter().any(|t| t.same_loop(layer))) {
                    continue;
                }
                let uses_anim = anim_cue || layer.period.is_some();
                let (t, prev_t) = if uses_anim && let Some(at) = anim_time {
                    (at.max(0.0), prev_anim)
                } else {
                    (age, prev_age)
                };
                if layer.looped {
                    if t < layer.start || layer.end.is_some_and(|end| t >= end) { continue; }
                    let origin = Self::origin(layer, pos);
                    let gain = self.gain(origin);
                    if gain[0].max(gain[1]) < 0.01 { continue; }
                    //同一动作持续期间，动画回到第一帧时让循环声接着播放。
                    sources.push(Source {
                        key: Key { entity, cue, session, restart: 0, layer: index, cycle: 0 },
                        clips: Some(layer.clips.clone()),
                        looped: true,
                        duration: None,
                        gain, origin,
                        limit: layer.limit,
                    });
                    continue;
                }
                let start = layer.start.max(0.0);
                if layer.end.is_some_and(|end| end <= start) { continue; }
                //读档或联机快照首帧只记录现状，不补播已过时的非循环短音。
                if prev_sim.is_none() {
                    if let Some((cycle, _)) = latest_cycle(t, start, layer.period) {
                        triggered[index] = Some(cycle);
                    }
                    continue;
                }
                let fresh = crossed_cycle(t, prev_t, dt_sim, wrapped, start, layer.end, layer.period)
                    .filter(|&cycle| triggered[index] != Some(cycle));
                let (cycle, clips, duration) = if let Some(cycle) = fresh {
                    triggered[index] = Some(cycle);
                    (cycle, Some(layer.clips.clone()), layer.end.map(|end| end - start))
                } else if let Some(cycle) = triggered[index] {
                    (cycle, None, None)
                } else {
                    continue;
                };
                let origin = Self::origin(layer, pos);
                let gain = self.gain(origin);
                if gain[0].max(gain[1]) < 0.01 { continue; }
                let source = Source {
                    key: Key { entity, cue, session, restart, layer: index, cycle },
                    clips,
                    looped: false,
                    duration,
                    gain, origin,
                    limit: layer.limit,
                };
                if source.clips.is_some() { sources.push(source); } else { keep.push(source); }
            }
            started.insert((entity, cue), Track {
                session,
                since,
                last_time: anim_time.unwrap_or(age).max(0.0),
                restart,
                triggered,
            });
        };
        //持续燃烧声随显示位置移动，在火光出现之前保持静音。
        for &(id, pos, _) in &motion.burning_hostiles {
            add(Entity::Hostile(id), Cue::Burning, pos, None);
        }
        for &(id, pos, _) in &motion.burning_wildlife {
            add(Entity::Animal(id), Cue::Burning, pos, None);
        }
        for m in &world.hostiles {
            let entling_mage = m.kind == MonsterKind::EntlingMage;
            if m.hp <= 0.0 || (!entling_mage && m.melee_pose.is_none()) || !world.hostile_in_view(m) { continue; }
            let truce = world.hostile_at_truce(m);
            let pose = if entling_mage || (!truce && m.melee_pose.is_some()) {
                Some(motion.sample(m.id, crate::motion::Pose::hostile(m)))
            } else { None };
            //树精法师实体自带常驻炉火轨道，存活期间在脚底循环播放火焰声，死亡或消失后停止。
            if entling_mage && let Some(pose) = pose {
                add(Entity::Hostile(m.id), Cue::Fire, pose.pos, None);
            }
            if truce { continue; }
            let Some((state, _)) = m.melee_pose else { continue };
            let Some(cue) = hostile_cue(m.kind, state).or_else(|| m.melee_sound.map(Cue::MonsterMelee)) else { continue };
            if let Some(pose) = pose && pose.anim_state == state {
                add(Entity::Hostile(m.id), cue, pose.pos, Some(pose.align_bow(m, world).anim_time));
            }
        }
        for citizen in &world.citizens {
            if let Some(elapsed) = citizen.buffs.furious_elapsed(&world.resources) {
                add(Entity::Citizen(citizen.id), Cue::Furious, citizen.pos, Some(elapsed));
            }
            if let Some(cue) = citizen_cue(world, citizen, &self.workshop) && world.walk_response(citizen).is_none() {
                //主手音轨与攻击动作一起采样，装填和连续出手共用同一个起点。
                let cue = if cue == Cue::BowShot {
                    world.ranged_weapon(citizen).map_or(cue, |weapon| Cue::Ranged(weapon.item))
                } else { cue };
                let pose = motion.sample(citizen.id, crate::motion::Pose::citizen(citizen));
                if pose.anim_state != citizen.anim_state { continue; }
                let age = if cue == Cue::Mine {
                    pose.anim_time / world.resources.construction_rules().mine_speed
                } else if cue == Cue::Animal("golems/golem_ogre", "mine") {
                    pose.anim_time * 0.5
                } else if let Cue::Wrench(index) = cue {
                    let rules = &world.resources.vanilla.as_ref().expect_text("client.audio.mechanical_action_requires_professional_catalogu").constants.engineer;
                    pose.anim_time / rules.actions[index].speed
                } else if cue.is_work() {
                    crate::motion::craft_age(citizen, pose.anim_time)
                } else { pose.anim_time };
                add(Entity::Citizen(citizen.id), cue, pose.pos, Some(age));
            }
        }
        for (id, action, guest) in world.celebration_actors() {
            let pose = motion.sample(id, crate::motion::Pose::guest(&guest));
            add(Entity::Guest(id), Cue::Guest(action), pose.pos, Some(pose.anim_time));
        }
        for t in &world.travelers {
            let cue = match t.anim_state {
                AnimState::Walk => Cue::Walk,
                AnimState::Sleep => Cue::Sleep,
                AnimState::Applaud => Cue::Applaud,
                AnimState::ApplaudUp => Cue::ApplaudUp,
                _ => continue,
            };
            let pose = motion.sample(t.id, crate::motion::Pose::traveler(t));
            add(Entity::Traveler(t.id), cue, pose.pos, Some(pose.anim_time));
        }
        for w in &world.wild_critters {
            if !world.wildlife_in_view(w) { continue; }
            let action = if w.moving { "run" }
                else if let Some(name) = w.lure_animation().or_else(|| w.pet.and_then(|p| p.animation())) { name }
                else { continue };
            let qb = w.qb_path(world);
            let Some((rig, _, _, _)) = crate::creature_models::creature_rig_spec(qb) else { continue };
            if let Some((dir, _)) = rig.strip_prefix("stonehearth/data/rigs/entities/").and_then(|p| p.rsplit_once('/')) {
                let pose = motion.sample(w.id, crate::motion::Pose::moving(w.pos, w.yaw, w.anim_time, w.moving));
                add(Entity::Animal(w.id), Cue::Animal(dir, action), pose.pos, Some(pose.anim_time));
            }
        }
        //家畜只有兔子的奔跑效果带声音，认领后仍由同一实体播放。
        for a in world.livestock.iter().filter(|a| a.moving && a.kind == sh_sim::LivestockKind::Rabbit) {
            let pose = motion.sample(a.id, crate::motion::Pose::moving(a.pos, a.yaw, a.anim_time, true));
            add(Entity::Animal(a.id), Cue::Animal("critters/rabbit", "run"), pose.pos, Some(pose.anim_time));
        }
        for camp in world.known_enemy_camps().filter(|c| c.kind == sh_sim::CampKind::TitanRift && c.alive_props() > 0) {
            add(Entity::Portal(camp.id), Cue::Portal, camp.center.into(), None);
        }
        //腐坏物共用一条环境音，跟随最近一堆的位置，换堆时延续采样进度。
        if let Some(item) = world.rotten_items().min_by_key(|item| item.pos.distance_squared(self.listener).to_bits()) {
            add(Entity::RottenFood, Cue::Flies, item.pos, None);
        }
        for prop in &world.props {
            if prop.kind == PropKind::Firepit && prop.fire.is_lit() {
                add(Entity::Prop(prop.id), Cue::Fire, prop.pos, None);
            }
        }
        let chime = world.resources.vanilla.as_ref().map(|v| v.tribute.aftermath.invasion.chime.as_str());
        for f in &world.furniture {
            if f.built && chime == Some(f.uri.as_str()) {
                add(Entity::Furniture(f.id), Cue::Windchime, f.pos, None);
            }
            if !f.has_fuel(&world.resources) { continue; }
            if f.built && let Some(play) = motion.bench(f.id)
                && let Some(id) = world.resources.find(&f.uri)
            {
                add(Entity::Furniture(f.id), Cue::Bench(id), f.pos, Some(play.age));
            }
            if f.is_fire_source() && f.is_lamp_lit(world.is_dark_for_lamps(), &world.terrain) {
                add(Entity::Furniture(f.id), Cue::Fire, f.pos, None);
            }
            if f.built && f.uri == sh_sim::campaigns_titan::SLAYER
                && world.campaigns.titan.owner == Some(f.owner) {
                let titan = &world.town(f.owner).story.titan;
                let mode = if titan.firing > 0.0 { "fire" } else if titan.ready() { "charged" } else { "charging" };
                add(Entity::Furniture(f.id), Cue::Slayer(mode), f.pos, None);
            }
            if f.built && let Some(sh_assets::vanilla::geomancy::Geomancy::Water { rate }) = world.resources.find(&f.uri)
                .and_then(|id| world.resources.get(id).meta.geomancy.as_ref()) {
                add(Entity::Furniture(f.id), if *rate < 0.0 { Cue::DryStone } else { Cue::WetStone }, f.pos, None);
            }
            if f.is_patch_stone(&world.resources) {
                add(Entity::Furniture(f.id), Cue::PatchStone, f.pos, None);
            }
            if f.built && f.uri.contains("fountain") {
                add(Entity::Furniture(f.id), Cue::Fountain, f.pos, None);
            }
        }
        self.started = started;
        self.last_sim_time = Some(time);
        //保留最响的声源，并尊重喷泉等效果自身的同时播放数量。
        let loudness = |s: &Source| s.gain[0] + s.gain[1];
        sources.sort_by(|a, b| loudness(b).total_cmp(&loudness(a)));
        let mut counts = HashMap::new();
        let mut active = Vec::with_capacity(sources.len().min(MAX_SFX_VOICES) + keep.len());
        for source in sources {
            let count = counts.entry((source.key.cue, source.key.layer)).or_insert(0usize);
            if *count < source.limit {
                *count += 1;
                active.push(source);
                if active.len() == MAX_SFX_VOICES { break; }
            }
        }
        active.extend(keep);
        let _ = tx.send(MixerCmd::SetSources(active));
    }
}
