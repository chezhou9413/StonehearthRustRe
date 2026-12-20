use glam::Vec3;
use sh_assets::i18n as lang;
use sh_sim::{AnimState, Citizen, CitizenTask, GameWorld, MoodBand, VoxelWorld};

use super::{Walk, movement::Space};
use crate::app::picking::ray_box_hit;
use crate::audio::{AudioEngine, SfxKind};
use crate::camera::OrbitCamera;
use crate::motion::{Pose, Reaction, RenderMotion};
use crate::renderer::doors::Doors;

const REACH: f32 = 4.5;
const TOUCH: f32 = 2.8;

//同一个使用键在门前开关门，在居民面前打招呼。
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action { Use, Ask, Pat }

//门洞是否可操作与提示文案共用同一项判定。
#[derive(Clone, Copy)]
pub(super) enum DoorAction { Open, Close, Locked, Occupied, Inside }

//只保留稳定编号，画面与输入之间可能有联机快照或居民离队。
#[derive(Clone, Copy)]
pub(super) enum Target {
    Door { id: u32, action: DoorAction },
    Citizen { id: u32, close: bool },
}

//休养、睡眠和战斗中的小人不响应互动。
pub(super) fn unavailable(c: &Citizen) -> bool {
    c.hp <= 0.0 || c.is_incapacitated() || c.recuperating_on_ground || c.task.resting_from_injury()
        || matches!(c.task, CitizenTask::Fight { .. } | CitizenTask::Panic { .. })
        || matches!(c.anim_state, AnimState::Sleep | AnimState::SleepFlat | AnimState::GoToSleep
            | AnimState::LieDown | AnimState::Carried | AnimState::CarriedPanic | AnimState::KnockoutFall)
}

//问候随昼夜和心情变化。近况沿用人物面板显示的当前工作和心情。
fn answer(world: &GameWorld, c: &Citizen, action: Action) -> (AnimState, String) {
    let mood = c.mood_band(&world.resources);
    let low = matches!(mood, MoodBand::Gloomy | MoodBand::Depressed);
    match action {
        Action::Use => {
            let key = if low { "client.walk.greet_low" }
                else if world.calendar.is_night { "client.walk.greet_night" }
                else if world.calendar.hour < 12.0 { "client.walk.greet_morning" }
                else { "client.walk.greet_day" };
            (AnimState::Wave, lang::tr(key).to_owned())
        }
        Action::Ask => {
            let status = c.status_text(&world.resources);
            (AnimState::Talk, lang::trf("client.walk.report", &[format_args!("{status}"), format_args!("{}", mood.label())]))
        }
        Action::Pat => {
            let key = if low { "client.walk.pat_low" } else { "client.walk.pat_happy" };
            (AnimState::TalkDelighted, lang::tr(key).to_owned())
        }
    }
}

impl Walk {
    //准星先找到最近的墙面或门洞，再用同帧的插值位置检查前方居民。
    fn aim(&self, world: &GameWorld, camera: &OrbitCamera, motion: &RenderMotion, doors: &Doors) -> Option<Target> {
        let eye = self.walker.eye();
        let dir = camera.target - eye;
        let t = &world.terrain;
        let space = Space { terrain: t, doors };
        let hit = VoxelWorld::trace_cells(eye, dir, REACH, |p| t.door_cells.contains_key(&p) || space.blocked(p));
        let mut limit = hit.map_or(REACH, |h| h.distance);
        let mut target = hit.and_then(|h| t.door_cells.get(&h.cell)).map(|&(id, _, locked)| {
            let action = if locked { DoorAction::Locked }
                else if !doors.open(id) { DoorAction::Open }
                else if self.walker.inside(t, id) { DoorAction::Inside }
                else if doors.in_use(id) { DoorAction::Occupied }
                else { DoorAction::Close };
            Target::Door { id, action }
        });
        for c in &world.citizens {
            if c.pos.distance_squared(eye) > 100.0 || world.campaigns.titan.snared(c.id) { continue; }
            let pos = motion.sample(c.id, Pose::citizen(c)).pos;
            let delta = pos + Vec3::Y * 1.55 - eye;
            let dist = delta.length();
            if dist > REACH || delta.dot(dir) <= 0.0 { continue; }
            let height = if unavailable(c) && !matches!(c.task, CitizenTask::Fight { .. }) { 1.3 } else { 2.9 };
            let Some(d) = ray_box_hit(eye, dir, pos - Vec3::new(0.62, 0.0, 0.62), pos + Vec3::new(0.62, height, 0.62))
                else { continue };
            if d >= limit || VoxelWorld::trace_cells(eye, delta, dist, |p| space.blocked(p)).is_some() { continue; }
            target = Some(Target::Citizen { id: c.id, close: dist <= TOUCH });
            limit = d;
        }
        target
    }

    //只对仍在面前、可接触的目标执行一次操作，居民原有任务照常推进。
    pub(super) fn interact(&mut self, world: &GameWorld, camera: &OrbitCamera, motion: &mut RenderMotion,
                           doors: &mut Doors, audio: &mut AudioEngine, dt: f32) {
        if let Some(mut r) = motion.reaction {
            r.age += dt;
            r.viewer = self.walker.eye();
            let active = world.citizens.iter().find(|c| c.id == r.citizen).is_some_and(|c| {
                let to = motion.sample(c.id, Pose::citizen(c)).pos + Vec3::Y * 1.55 - r.viewer;
                let pat = r.action == AnimState::TalkDelighted;
                let reach = if pat { TOUCH + 0.45 } else { REACH + 0.5 };
                let space = Space { terrain: &world.terrain, doors };
                !unavailable(c) && !world.campaigns.titan.snared(c.id) && to.length_squared() <= reach * reach
                    && (!pat || to.dot(camera.target - r.viewer) > 0.0)
                    && VoxelWorld::trace_cells(r.viewer, to, to.length(), |p| space.blocked(p)).is_none()
            });
            motion.reaction = (active && r.age < 3.0).then_some(r);
        }
        self.target = self.aim(world, camera, motion, doors);
        let Some(action) = self.action.take() else { return };
        match self.target {
            Some(Target::Door { id, action: DoorAction::Open | DoorAction::Close }) if action == Action::Use => {
                doors.toggle(id, world, audio);
                self.target = self.aim(world, camera, motion, doors);
            }
            Some(Target::Citizen { id, close }) if action != Action::Pat || close => {
                let Some(c) = world.citizens.iter().find(|c| c.id == id && !unavailable(c)) else { return };
                let (clip, text) = answer(world, c, action);
                self.reply = text;
                motion.reaction = Some(Reaction { citizen: id, action: clip, viewer: self.walker.eye(), age: 0.0 });
                audio.play_ui(SfxKind::UiConfirm);
            }
            _ => audio.play_ui(SfxKind::UiCancel),
        }
    }
}
