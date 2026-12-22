use glam::Vec3;
use sh_assets::i18n as lang;
use sh_sim::{AnimState, Citizen, GameWorld, MoodBand, VoxelWorld};
use sh_sim::walk::{FACE, REACH, RESPONSE_SECS, TOUCH, Reaction};

use super::{Walk, movement::{Ladder, Space}};
use crate::app::picking::{mount_hit, ray_box_hit};
use crate::audio::{AudioEngine, SfxKind};
use crate::camera::OrbitCamera;
use crate::motion::{Pose, RenderMotion};
use crate::renderer::doors::Doors;

//同一个使用键在门前开关门，在居民面前打招呼。
#[derive(Clone, Copy, PartialEq)]
pub(super) enum Action { Use, Ask, Pat }

//门洞是否可操作与提示文案共用同一项判定。
#[derive(Clone, Copy)]
pub(super) enum DoorAction { Open, Close, Locked, Occupied, Inside }

//只保留稳定编号，画面与输入之间可能有联机快照或居民离队。
#[derive(Clone, Copy)]
pub(super) enum Target {
    Ladder(Ladder),
    Release,
    Door { id: u32, action: DoorAction },
    Citizen { id: u32, close: bool },
    Mount { close: bool },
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
    //绘制时保留一份目标供提示和描边共用。
    pub(in crate::app) fn refresh_target(&mut self, world: &GameWorld, camera: &OrbitCamera, motion: &RenderMotion,
                                         doors: &Doors, models: &crate::model_cache::ModelCache, time: f32) {
        if self.riding.mounted() { self.target = None; return; }
        let mount = self.riding.pose.filter(|m| m.pos.distance_squared(self.walker.feet) < 24.0 * 24.0)
            .and_then(|m| mount_hit(models, world, m, Some(self.walker.feet), time, self.walker.eye(),
                camera.target - self.walker.eye()));
        self.target = self.aim(world, camera, motion, doors, mount);
    }

    //准星先找到最近的墙面或门洞，再按距离比较居民和伙伴。
    fn aim(&self, world: &GameWorld, camera: &OrbitCamera, motion: &RenderMotion, doors: &Doors, mount: Option<f32>) -> Option<Target> {
        if self.walker.ladder.is_some() { return Some(Target::Release); }
        let eye = self.walker.eye();
        let dir = camera.target - eye;
        let t = &world.terrain;
        let space = Space { terrain: t, doors, plants: &self.plants.cells };
        let range = mount.map_or(REACH, |d| d.max(REACH));
        let hit = VoxelWorld::trace_cells(eye, dir, range, |p| t.door_cells.contains_key(&p) || space.blocked(p));
        let mut limit = hit.map_or(f32::INFINITY, |h| h.distance);
        let mut target = hit.filter(|h| h.distance <= REACH).and_then(|h| t.door_cells.get(&h.cell)).map(|&(id, _, locked)| {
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
            let delta = pos + Vec3::Y * FACE - eye;
            let dist = delta.length();
            if dist > REACH || delta.dot(dir) <= 0.0 { continue; }
            let height = if c.is_incapacitated() || c.recuperating_on_ground || matches!(c.anim_state,
                AnimState::Sleep | AnimState::SleepFlat | AnimState::LieDown) { 1.3 } else { 2.9 };
            let Some(d) = ray_box_hit(eye, dir, pos - Vec3::new(0.62, 0.0, 0.62), pos + Vec3::new(0.62, height, 0.62))
                else { continue };
            if d >= limit || VoxelWorld::trace_cells(eye, delta, dist, |p| space.blocked(p)).is_some() { continue; }
            target = Some(Target::Citizen { id: c.id, close: dist <= TOUCH });
            limit = d;
        }
        target = target.or_else(|| self.walker.nearby_ladder(world, &space, camera.flat_forward()).map(Target::Ladder));
        if let Some(m) = self.riding.pose {
            let to = m.pos + Vec3::Y * 2.0 - eye;
            let close = m.pos.distance_squared(self.walker.feet) <= 8.0 * 8.0
                && VoxelWorld::trace_cells(eye, to, to.length(), |p| space.blocked(p)).is_none();
            if mount.is_some_and(|d| d < limit) { return Some(Target::Mount { close }); }
            //在鞍边允许准星略偏，居民、门和梯子仍优先响应。
            if target.is_none() && close && to.dot(dir) > 0.65 * to.length() {
                target = Some(Target::Mount { close });
            }
        }
        target
    }

    //离开互动范围、视线受阻或遇险时提前结束回应，让居民继续原任务。
    pub(super) fn interact(&mut self, world: &GameWorld, camera: &OrbitCamera, motion: &RenderMotion,
                           doors: &mut Doors, audio: &mut AudioEngine, dt: f32) {
        if let Some(mut r) = self.reaction {
            r.age += dt;
            let eye = self.walker.eye();
            let active = world.citizens.iter().find(|c| c.id == r.citizen).is_some_and(|c| {
                let to = motion.sample(c.id, Pose::citizen(c)).pos + Vec3::Y * FACE - eye;
                let pat = r.action == AnimState::TalkDelighted;
                let space = Space { terrain: &world.terrain, doors, plants: &self.plants.cells };
                c.can_respond_to_walk() && !world.campaigns.titan.snared(c.id) && to.length_squared() <= r.reach().powi(2)
                    && (!pat || to.dot(camera.target - eye) > 0.7 * to.length())
                    && VoxelWorld::trace_cells(eye, to, to.length(), |p| space.blocked(p)).is_none()
            });
            self.reaction = (active && r.age < RESPONSE_SECS).then_some(r);
        }
        let Some(action) = self.action.take() else { return };
        match self.target {
            Some(Target::Ladder(ladder)) if action == Action::Use => {
                self.reaction = None;
                self.walker.ladder = Some(ladder);
            }
            Some(Target::Release) if action == Action::Use => self.walker.ladder = None,
            Some(Target::Door { id, action: DoorAction::Open | DoorAction::Close }) if action == Action::Use => {
                doors.toggle(id, world, audio);
            }
            Some(Target::Citizen { id, close }) if action != Action::Pat || close => {
                let Some(c) = world.citizens.iter().find(|c| c.id == id && c.can_respond_to_walk()) else { return };
                let (clip, text) = answer(world, c, action);
                self.reply = text;
                self.reaction = Some(Reaction { citizen: id, action: clip, age: 0.0 });
                audio.play_ui(SfxKind::UiConfirm);
            }
            _ => audio.play_ui(SfxKind::UiCancel),
        }
    }
}
